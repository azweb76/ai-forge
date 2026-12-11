//! Checks `openapi/forge.openapi.yaml` and embeds it as JSON.
//!
//! The build fails when an operation has no `operationId`, when two operations share one, or when
//! an id is not camelCase. `forge serve` publishes the embedded copy at `GET /openapi.json` and
//! registers its handlers against these ids.

use std::{env, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest.join("../../openapi/forge.openapi.yaml");
    println!("cargo:rerun-if-changed={}", src.display());
    let text = fs::read_to_string(&src).expect("read openapi/forge.openapi.yaml");
    let doc = forge_openapi::load_yaml(&text).expect("parse the OpenAPI document");
    forge_openapi::operations(&doc).unwrap_or_else(|e| panic!("operationId check failed:\n{e}"));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out.join("forge.openapi.json"), serde_json::to_string(&doc).unwrap()).unwrap();
}
