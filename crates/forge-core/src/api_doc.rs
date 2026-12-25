//! The embedded OpenAPI document and the operations it declares.

use serde_json::Value;
use std::sync::OnceLock;

/// `openapi/forge.openapi.yaml` as JSON, checked at build time.
pub const JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/forge.openapi.json"));

/// The latest phase this server implements.
pub const SERVER_PHASE: i64 = 13;

/// The phases this server implements. Phases are not built in order: phase 11 (the fleet
/// console) and phase 10 (contributions) landed before phase 9 (Kubernetes).
pub const BUILT_PHASES: &[i64] = &[1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13];

/// Whether `phase` is built.
pub fn built(phase: i64) -> bool {
    BUILT_PHASES.contains(&phase)
}

#[derive(Debug, Clone)]
pub struct Operation {
    pub id: String,
    /// Upper-case HTTP method.
    pub method: String,
    /// OpenAPI path template, such as `/runs/{runId}`.
    pub path: String,
    pub phase: i64,
    /// Security requirements: any one entry is enough; an empty list means no credential.
    pub security: Vec<Vec<String>>,
}

impl Operation {
    pub fn needs_credential(&self) -> bool {
        !self.security.is_empty() && !self.security.iter().any(Vec::is_empty)
    }

    pub fn accepts(&self, scheme: &str) -> bool {
        self.security.iter().any(|req| req.iter().any(|s| s == scheme))
    }
}

pub fn document() -> &'static Value {
    static DOC: OnceLock<Value> = OnceLock::new();
    DOC.get_or_init(|| serde_json::from_str(JSON).expect("embedded OpenAPI document is JSON"))
}

pub fn operations() -> &'static [Operation] {
    static OPS: OnceLock<Vec<Operation>> = OnceLock::new();
    OPS.get_or_init(|| {
        let doc = document();
        let global = security(doc.get("security")).unwrap_or_default();
        let mut ops = Vec::new();
        for (path, item) in doc["paths"].as_object().into_iter().flatten() {
            for (method, op) in item.as_object().into_iter().flatten() {
                let Some(id) = op.get("operationId").and_then(Value::as_str) else {
                    continue;
                };
                ops.push(Operation {
                    id: id.to_string(),
                    method: method.to_ascii_uppercase(),
                    path: path.clone(),
                    phase: op.get("x-forge-phase").and_then(Value::as_i64).unwrap_or(SERVER_PHASE),
                    security: security(op.get("security")).unwrap_or_else(|| global.clone()),
                });
            }
        }
        ops
    })
}

pub fn operation(id: &str) -> Option<&'static Operation> {
    operations().iter().find(|o| o.id == id)
}

fn security(v: Option<&Value>) -> Option<Vec<Vec<String>>> {
    Some(
        v?.as_array()?
            .iter()
            .map(|req| req.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default())
            .collect(),
    )
}
