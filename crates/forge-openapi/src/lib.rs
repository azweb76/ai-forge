//! Helpers for `openapi/forge.openapi.yaml`.
//!
//! The document is the HTTP contract. Build scripts use this crate to turn it into JSON, to check
//! that every operation has a unique camelCase `operationId`, and to produce an OpenAPI 3.0 copy
//! for client generators that cannot read 3.2 yet.

use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::fmt;
use yaml_rust2::{Yaml, YamlLoader};

/// HTTP methods that can carry an operation in a path item.
pub const METHODS: [&str; 9] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace", "query",
];

#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn err<T>(msg: impl Into<String>) -> Result<T, Error> {
    Err(Error(msg.into()))
}

/// Parses the YAML document into JSON. Mapping order is kept.
pub fn load_yaml(text: &str) -> Result<Value, Error> {
    let docs = YamlLoader::load_from_str(text).map_err(|e| Error(e.to_string()))?;
    if docs.len() != 1 {
        return err(format!("expected one YAML document, found {}", docs.len()));
    }
    yaml_to_json(&docs[0])
}

fn yaml_to_json(y: &Yaml) -> Result<Value, Error> {
    Ok(match y {
        Yaml::Null => Value::Null,
        Yaml::Boolean(b) => Value::Bool(*b),
        Yaml::Integer(i) => Value::from(*i),
        Yaml::Real(s) => {
            let f: f64 = s.parse().map_err(|_| Error(format!("bad number {s}")))?;
            serde_json::Number::from_f64(f)
                .map(Value::Number)
                .unwrap_or(Value::Null)
        }
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Array(a) => Value::Array(a.iter().map(yaml_to_json).collect::<Result<_, _>>()?),
        Yaml::Hash(h) => {
            let mut m = Map::new();
            for (k, v) in h {
                let key = match k {
                    Yaml::String(s) => s.clone(),
                    Yaml::Integer(i) => i.to_string(),
                    Yaml::Boolean(b) => b.to_string(),
                    other => return err(format!("unsupported mapping key {other:?}")),
                };
                m.insert(key, yaml_to_json(v)?);
            }
            Value::Object(m)
        }
        _ => return err("unsupported YAML node"),
    })
}

/// One operation in the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub operation_id: String,
    pub method: String,
    pub path: String,
}

/// Lists every operation and fails when an `operationId` is missing, duplicated, or not camelCase.
pub fn operations(doc: &Value) -> Result<Vec<Operation>, Error> {
    let paths = doc
        .get("paths")
        .and_then(Value::as_object)
        .ok_or_else(|| Error("document has no paths".into()))?;
    let mut seen = BTreeSet::new();
    let mut ops = Vec::new();
    let mut problems = Vec::new();
    for (path, item) in paths {
        let Some(item) = item.as_object() else {
            problems.push(format!("{path}: path item is not an object"));
            continue;
        };
        for method in METHODS {
            let Some(op) = item.get(method) else { continue };
            match op.get("operationId").and_then(Value::as_str) {
                None => problems.push(format!("{} {path}: missing operationId", method.to_uppercase())),
                Some(id) => {
                    if !is_camel_case(id) {
                        problems.push(format!("{id}: operationId is not camelCase"));
                    }
                    if !seen.insert(id.to_string()) {
                        problems.push(format!("{id}: operationId is used more than once"));
                    }
                    ops.push(Operation {
                        operation_id: id.to_string(),
                        method: method.to_string(),
                        path: path.clone(),
                    });
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(ops)
    } else {
        err(problems.join("\n"))
    }
}

/// A lower-case ASCII letter first, then ASCII letters and digits only.
pub fn is_camel_case(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase()) && chars.all(|c| c.is_ascii_alphanumeric())
}

/// Produces an OpenAPI 3.0.3 copy for generators that read only 3.0 (for example progenitor).
///
/// The Forge document keeps to features that 3.0 can express, so the conversion is mechanical:
/// `openapi` becomes `3.0.3`, 3.1+ fields are dropped, `const` becomes a one-value `enum`, and a
/// `type` list with `null` becomes `nullable: true`. A schema keyword that 3.0 cannot express is an
/// error, so the 3.2 document cannot drift into features that the copy would silently lose.
pub fn downgrade_to_3_0(doc: &Value) -> Result<Value, Error> {
    let mut out = doc.clone();
    let root = out
        .as_object_mut()
        .ok_or_else(|| Error("document is not an object".into()))?;
    root.insert("openapi".into(), Value::String("3.0.3".into()));
    for k in ["jsonSchemaDialect", "webhooks", "$self"] {
        root.remove(k);
    }
    if let Some(Value::Object(info)) = root.get_mut("info") {
        info.remove("summary");
        if let Some(Value::Object(lic)) = info.get_mut("license") {
            lic.remove("identifier");
        }
    }
    if let Some(Value::Array(tags)) = root.get_mut("tags") {
        for t in tags.iter_mut().filter_map(Value::as_object_mut) {
            for k in ["summary", "parent", "kind"] {
                t.remove(k);
            }
        }
    }
    if let Some(Value::Object(paths)) = root.get_mut("paths") {
        for (path, item) in paths.iter() {
            if let Some(obj) = item.as_object()
                && (obj.contains_key("query") || obj.contains_key("additionalOperations"))
            {
                return err(format!("{path}: QUERY and additionalOperations need OpenAPI 3.2"));
            }
        }
    }
    let mut problems = Vec::new();
    convert_tree(&mut out, "#", &mut problems);
    if problems.is_empty() {
        Ok(out)
    } else {
        err(problems.join("\n"))
    }
}

/// Walks the document and rewrites every schema object. Schema objects are found by position:
/// under `schema`, `schemas`, `properties`, `items`, `additionalProperties`, `not`, and the
/// combinators.
fn convert_tree(v: &mut Value, at: &str, problems: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                let here = format!("{at}/{k}");
                match k.as_str() {
                    "schema" | "items" | "not" | "additionalProperties" => convert_schema(child, &here, problems),
                    "schemas" | "properties" => {
                        if let Value::Object(m) = child {
                            for (name, s) in m.iter_mut() {
                                convert_schema(s, &format!("{here}/{name}"), problems);
                            }
                        }
                    }
                    "allOf" | "anyOf" | "oneOf" => {
                        if let Value::Array(a) = child {
                            for (i, s) in a.iter_mut().enumerate() {
                                convert_schema(s, &format!("{here}/{i}"), problems);
                            }
                        }
                    }
                    // Examples are data, not schemas.
                    "example" | "examples" => {}
                    _ => convert_tree(child, &here, problems),
                }
            }
        }
        Value::Array(a) => {
            for (i, child) in a.iter_mut().enumerate() {
                convert_tree(child, &format!("{at}/{i}"), problems);
            }
        }
        _ => {}
    }
}

fn convert_schema(v: &mut Value, at: &str, problems: &mut Vec<String>) {
    let Value::Object(map) = v else { return };
    if let Some(c) = map.remove("const") {
        map.insert("enum".into(), Value::Array(vec![c]));
    }
    if let Some(Value::Array(types)) = map.get("type").cloned() {
        let had_null = types.iter().any(|t| t == "null");
        let rest: Vec<Value> = types.into_iter().filter(|t| t != "null").collect();
        if rest.len() != 1 {
            problems.push(format!(
                "{at}: a type list must be one type, optionally with null, for OpenAPI 3.0"
            ));
        } else {
            map.insert("type".into(), rest[0].clone());
            if had_null {
                map.insert("nullable".into(), Value::Bool(true));
            }
        }
    }
    for unsupported in [
        "$defs",
        "prefixItems",
        "unevaluatedProperties",
        "unevaluatedItems",
        "dependentSchemas",
        "dependentRequired",
        "if",
        "then",
        "else",
        "contentEncoding",
        "contentMediaType",
        "patternProperties",
        "propertyNames",
        "$dynamicRef",
        "$anchor",
    ] {
        if map.contains_key(unsupported) {
            problems.push(format!("{at}: `{unsupported}` has no OpenAPI 3.0 equivalent"));
        }
    }
    if let Some(Value::Array(ex)) = map.remove("examples")
        && let Some(first) = ex.into_iter().next()
    {
        map.insert("example".into(), first);
    }
    // 3.0 tools ignore the siblings of `$ref`. Keep only the reference.
    if map.contains_key("$ref") && map.len() > 1 {
        map.retain(|k, _| k == "$ref");
    }
    convert_tree(v, at, problems);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn camel_case() {
        assert!(is_camel_case("validateFactory"));
        assert!(is_camel_case("getFactory2"));
        assert!(!is_camel_case("ValidateFactory"));
        assert!(!is_camel_case("validate_factory"));
        assert!(!is_camel_case(""));
    }

    #[test]
    fn duplicate_and_missing_ids_fail() {
        let doc = json!({"paths": {
            "/a": {"get": {"operationId": "getA"}, "post": {}},
            "/b": {"get": {"operationId": "getA"}}
        }});
        let e = operations(&doc).unwrap_err().0;
        assert!(e.contains("POST /a: missing operationId"), "{e}");
        assert!(e.contains("getA: operationId is used more than once"), "{e}");
    }

    #[test]
    fn downgrade_rewrites_const_and_null_types() {
        let doc = json!({
            "openapi": "3.2.1",
            "info": {"title": "t", "version": "1", "summary": "s"},
            "paths": {},
            "components": {"schemas": {"A": {
                "type": "object",
                "properties": {
                    "v": {"const": "0.1"},
                    "n": {"type": ["string", "null"]},
                    "r": {"$ref": "#/components/schemas/B", "description": "x"},
                    "l": {"type": "array", "items": {"const": 1}}
                }
            }}}
        });
        let out = downgrade_to_3_0(&doc).unwrap();
        assert_eq!(out["openapi"], "3.0.3");
        assert!(out["info"].get("summary").is_none());
        let props = &out["components"]["schemas"]["A"]["properties"];
        assert_eq!(props["v"], json!({"enum": ["0.1"]}));
        assert_eq!(props["n"], json!({"type": "string", "nullable": true}));
        assert_eq!(props["r"], json!({"$ref": "#/components/schemas/B"}));
        assert_eq!(props["l"]["items"], json!({"enum": [1]}));
    }

    #[test]
    fn downgrade_refuses_32_only_features() {
        let doc = json!({"openapi": "3.2.1", "paths": {"/x": {"query": {"operationId": "q"}}}});
        assert!(downgrade_to_3_0(&doc).is_err());
        let doc = json!({"openapi": "3.2.1", "paths": {},
            "components": {"schemas": {"A": {"if": {}, "then": {}}}}});
        assert!(downgrade_to_3_0(&doc).is_err());
    }

    #[test]
    fn yaml_keeps_order() {
        let v = load_yaml("b: 1\na: 2\n").unwrap();
        let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["b", "a"]);
    }
}
