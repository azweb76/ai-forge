//! Generates the API client from `openapi/forge.openapi.yaml`.
//!
//! progenitor reads OpenAPI 3.0 only, so the build first emits a 3.0 copy of the 3.2.1 document
//! (see `forge_openapi::downgrade_to_3_0`). The copy is written to `OUT_DIR` for inspection.

use std::{env, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest.join("../../openapi/forge.openapi.yaml");
    println!("cargo:rerun-if-changed={}", src.display());

    let text = fs::read_to_string(&src).expect("read openapi/forge.openapi.yaml");
    let doc = forge_openapi::load_yaml(&text).expect("parse the OpenAPI document");
    forge_openapi::operations(&doc).unwrap_or_else(|e| panic!("operationId check failed:\n{e}"));
    let v30 =
        forge_openapi::downgrade_to_3_0(&doc).unwrap_or_else(|e| panic!("cannot emit the OpenAPI 3.0 copy:\n{e}"));

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let v30_text = serde_json::to_string_pretty(&v30).unwrap();
    fs::write(out.join("forge.openapi.3.0.json"), &v30_text).unwrap();

    let spec: openapiv3::OpenAPI =
        serde_json::from_str(&v30_text).expect("the 3.0 copy is a valid OpenAPI 3.0 document");
    let generator = progenitor::Generator::build(&progenitor::GenerationSettings::default(), &spec)
        .unwrap_or_else(|e| panic!("progenitor rejected the document: {e}"));
    let tokens = generator.generate_sdk().into_stream();
    let ast = syn::parse2(tokens).expect("generated client parses");
    fs::write(out.join("client.rs"), prettyplease::unparse(&ast)).unwrap();
}
