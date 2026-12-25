//! Streamable HTTP tools backed by Forge's OpenAPI operations and normal dispatch.

use crate::api_doc::{self, Operation};
use crate::server::{self, AppState, Caller};
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::{Arc, OnceLock};

const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const VERSIONS: &[&str] = &[MODERN, LEGACY, "2025-06-18", "2025-03-26"];
const META_VERSION: &str = "/params/_meta/io.modelcontextprotocol~1protocolVersion";
const META_CAPABILITIES: &str = "/params/_meta/io.modelcontextprotocol~1clientCapabilities";

struct Tool {
    op: &'static Operation,
    parameters: BTreeMap<String, String>,
    definition: Value,
    validator: jsonschema::Validator,
}

impl Tool {
    fn new(op: &'static Operation) -> Option<Self> {
        let path = &api_doc::document()["paths"][&op.path];
        let operation = &path[op.method.to_ascii_lowercase()];
        let mut parameters = BTreeMap::new();
        let mut properties = Map::new();
        let mut required = BTreeSet::new();
        for parameter in [&path["parameters"], &operation["parameters"]]
            .into_iter()
            .flat_map(|list| list.as_array().into_iter().flatten())
        {
            let parameter = resolve(parameter);
            let name = parameter["name"].as_str()?;
            let location = parameter["in"].as_str()?;
            match location {
                "path" | "query" => {}
                "header" if matches!(name, "If-Match" | "If-None-Match") => {}
                _ => return None,
            }
            let mut schema = parameter.get("schema")?.clone();
            if let Some(description) = parameter.get("description") {
                schema["description"] = description.clone();
            }
            if parameter["required"] == true || location == "path" {
                required.insert(name.to_owned());
            }
            parameters.insert(name.to_owned(), location.to_owned());
            properties.insert(name.to_owned(), schema);
        }
        if let Some(body) = operation.get("requestBody") {
            let body = resolve(body);
            properties.insert(
                "body".into(),
                body.pointer("/content/application~1json/schema")?.clone(),
            );
            if body["required"] == true {
                required.insert("body".to_owned());
            }
        }
        let mut input = json!({
            "type": "object", "properties": properties, "required": required, "additionalProperties": false,
        });
        let mut definitions = Map::new();
        local_refs(&mut input, &mut definitions)?;
        if !definitions.is_empty() {
            input["$defs"] = json!(definitions);
        }
        let validator = jsonschema::validator_for(&input)
            .unwrap_or_else(|err| panic!("invalid MCP input schema for {}: {err}", op.id));
        let summary = operation["summary"].as_str().unwrap_or(&op.id);
        let description = operation["description"].as_str().map_or_else(
            || summary.to_string(),
            |description| format!("{summary}\n\n{}", description.trim()),
        );
        let read_only = op.method == "GET" || op.id == "validateFactory";
        Some(Self {
            op,
            parameters,
            validator,
            definition: json!({
                "name": op.id, "description": description, "inputSchema": input,
                "annotations": { "readOnlyHint": read_only, "destructiveHint": !read_only },
            }),
        })
    }

    fn visible(&self, state: &AppState, caller: &Caller) -> bool {
        (self.op.accepts("operatorToken") || caller.is_admin())
            && !(state.predefined_factory_defaults && server::retired_factory_operation(&self.op.id))
    }

    fn request(&self, authorization: &axum::http::HeaderValue, arguments: &Value) -> Result<Request, String> {
        self.validator
            .validate(arguments)
            .map_err(|err| format!("Invalid arguments at {}: {err}", err.instance_path()))?;
        let mut path = self.op.path.clone();
        let mut query = String::new();
        let mut builder = Request::builder()
            .method(self.op.method.as_str())
            .header(header::AUTHORIZATION, authorization);
        for (name, location) in &self.parameters {
            let Some(value) = arguments.get(name) else { continue };
            let value = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            match location.as_str() {
                "path" => path = path.replace(&format!("{{{name}}}"), &segment(&value)),
                "query" => {
                    query.push(if query.is_empty() { '?' } else { '&' });
                    let _ = write!(query, "{name}={}", segment(&value));
                }
                "header" => builder = builder.header(name, value),
                _ => unreachable!("only supported parameters are listed"),
            }
        }
        let body = if let Some(body) = arguments.get("body") {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        } else {
            Body::empty()
        };
        builder
            .uri(path + &query)
            .body(body)
            .map_err(|err| format!("Invalid arguments: {err}"))
    }
}

fn segment(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn resolve(value: &Value) -> &Value {
    if let Some(pointer) = value["$ref"].as_str().and_then(|reference| reference.strip_prefix('#')) {
        return api_doc::document().pointer(pointer).unwrap_or(&Value::Null);
    }
    value
}

/// Make each tool schema self-contained, including any transitive OpenAPI schema references.
fn local_refs(value: &mut Value, definitions: &mut Map<String, Value>) -> Option<()> {
    match value {
        Value::Object(object) => {
            if let Some(reference) = object.get_mut("$ref") {
                let original = reference.as_str()?;
                let name = original.strip_prefix("#/components/schemas/")?.to_owned();
                let mut definition = resolve(&json!({ "$ref": original })).clone();
                if definition.is_null() {
                    return None;
                }
                *reference = json!(format!("#/$defs/{name}"));
                if !definitions.contains_key(&name) {
                    definitions.insert(name.clone(), Value::Null);
                    local_refs(&mut definition, definitions)?;
                    definitions.insert(name, definition);
                }
            }
            for (key, value) in object {
                if key != "$ref" {
                    local_refs(value, definitions)?;
                }
            }
        }
        Value::Array(items) => {
            for value in items {
                local_refs(value, definitions)?;
            }
        }
        _ => {}
    }
    Some(())
}

fn tools() -> &'static BTreeMap<&'static str, Tool> {
    static TOOLS: OnceLock<BTreeMap<&'static str, Tool>> = OnceLock::new();
    TOOLS.get_or_init(|| {
        let handlers = server::handlers();
        api_doc::operations()
            .iter()
            .filter(|op| {
                handlers.contains_key(op.id.as_str()) && (op.accepts("operatorToken") || op.accepts("adminToken"))
            })
            .filter_map(|op| Tool::new(op).map(|tool| (op.id.as_str(), tool)))
            .collect()
    })
}

fn rpc_error(status: StatusCode, id: &Value, code: i32, message: &str, data: Option<Value>) -> Response {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    (
        status,
        axum::Json(json!({ "jsonrpc": "2.0", "id": id, "error": error })),
    )
        .into_response()
}

fn rpc_result(id: &Value, mut result: Value, modern: bool) -> Response {
    if modern {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ "io.modelcontextprotocol/serverInfo": identity() });
    }
    axum::Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

fn identity() -> Value {
    json!({ "name": "forge", "version": env!("CARGO_PKG_VERSION") })
}

fn header_text<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    headers.get(key)?.to_str().ok()
}

pub(crate) async fn post(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let headers = req.headers().clone();
    let Some(caller) = server::bearer(&headers).and_then(|token| state.operator_token_ok(token)) else {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer realm=\"Forge\"")],
        )
            .into_response();
    };
    let bytes = match crate::api_runs::body_bytes(req).await {
        Ok(bytes) => bytes,
        Err(response) => return response,
    };
    let message: Value = match serde_json::from_slice(&bytes) {
        Ok(message) => message,
        Err(_) => return rpc_error(StatusCode::BAD_REQUEST, &Value::Null, -32700, "Parse error", None),
    };
    let id = &message["id"];
    let method = message["method"].as_str();
    if message["jsonrpc"] != "2.0"
        || method.is_none()
        || (message.get("id").is_some() && !id.is_string() && !id.is_i64() && !id.is_u64())
        || message.get("params").is_some_and(|params| !params.is_object())
    {
        return rpc_error(StatusCode::BAD_REQUEST, &Value::Null, -32600, "Invalid request", None);
    }
    let method = method.expect("validated");
    let protocol = header_text(&headers, "mcp-protocol-version");
    let body_version = message.pointer(META_VERSION).and_then(Value::as_str);
    let modern = protocol == Some(MODERN) || body_version.is_some() || method == "server/discover";
    if let Some(version) = protocol.or(body_version)
        && !VERSIONS.contains(&version)
    {
        return rpc_error(
            StatusCode::BAD_REQUEST,
            id,
            -32022,
            "Unsupported protocol version",
            Some(json!({ "supportedVersions": VERSIONS })),
        );
    }
    if modern {
        let name = message["params"]["name"].as_str();
        if protocol != body_version
            || protocol != Some(MODERN)
            || header_text(&headers, "mcp-method") != Some(method)
            || (method == "tools/call" && (name.is_none() || header_text(&headers, "mcp-name") != name))
        {
            return rpc_error(
                StatusCode::BAD_REQUEST,
                id,
                -32020,
                "MCP request headers do not match the message",
                None,
            );
        }
        if !message.pointer(META_CAPABILITIES).is_some_and(Value::is_object) {
            return rpc_error(StatusCode::BAD_REQUEST, id, -32602, "Missing clientCapabilities", None);
        }
    }
    if message.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let result = match method {
        "initialize" if !modern => {
            let Some(protocol) = message["params"]["protocolVersion"].as_str() else {
                return rpc_error(StatusCode::OK, id, -32602, "Expected protocolVersion", None);
            };
            json!({
                "protocolVersion": if VERSIONS[1..].contains(&protocol) { protocol } else { LEGACY },
                "serverInfo": identity(), "capabilities": { "tools": {} },
            })
        }
        "server/discover" => json!({
            "supportedVersions": VERSIONS, "capabilities": { "tools": {} }, "ttlMs": 0, "cacheScope": "private",
        }),
        "ping" => json!({}),
        "tools/list" => {
            if message["params"].get("cursor").is_some() {
                return rpc_error(StatusCode::OK, id, -32602, "Invalid tools cursor", None);
            }
            let visible: Vec<_> = tools()
                .values()
                .filter(|t| t.visible(&state, &caller))
                .map(|t| &t.definition)
                .collect();
            let mut result = json!({ "tools": visible });
            if modern {
                result["ttlMs"] = json!(0);
                result["cacheScope"] = json!("private");
            }
            result
        }
        "tools/call" => {
            let params = &message["params"];
            let tool = params["name"]
                .as_str()
                .and_then(|name| tools().get(name))
                .filter(|tool| tool.visible(&state, &caller));
            let Some(tool) = tool else {
                return rpc_error(StatusCode::OK, id, -32602, "Unknown tool", None);
            };
            let empty = json!({});
            let req = match tool.request(
                &headers[header::AUTHORIZATION],
                params.get("arguments").unwrap_or(&empty),
            ) {
                Ok(request) => request,
                Err(detail) => return rpc_result(id, tool_error(detail), modern),
            };
            let response = server::dispatch(state, tool.op, req).await;
            tool_result(response).await
        }
        _ => {
            return rpc_error(
                if modern { StatusCode::NOT_FOUND } else { StatusCode::OK },
                id,
                -32601,
                "Method not found",
                None,
            );
        }
    };
    rpc_result(id, result, modern)
}

fn tool_error(text: String) -> Value {
    json!({ "isError": true, "content": [{ "type": "text", "text": text }] })
}

async fn tool_result(response: Response) -> Value {
    let status = response.status();
    let mut result = json!({ "status": status.as_u16() });
    for key in [header::ETAG, header::LOCATION] {
        if let Some(value) = response.headers().get(&key).and_then(|v| v.to_str().ok()) {
            result[key.as_str()] = json!(value);
        }
    }
    let Ok(bytes) = to_bytes(response.into_body(), 16 * 1024 * 1024).await else {
        return tool_error(format!(
            "Forge returned HTTP {status}; its response exceeded the MCP limit or could not be read"
        ));
    };
    if !bytes.is_empty() {
        result["body"] = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
    }
    json!({
        "isError": status.is_client_error() || status.is_server_error(),
        "content": [{ "type": "text", "text": result.to_string() }],
        "structuredContent": result,
    })
}
