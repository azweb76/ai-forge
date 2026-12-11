//! Checks `openapi/forge.openapi.yaml` and embeds it as JSON.
//!
//! The build fails when an operation has no `operationId`, when two operations share one, or when
//! an id is not camelCase. `forge serve` publishes the embedded copy at `GET /openapi.json` and
//! registers its handlers against these ids.
//!
//! When `FORGE_CONSOLE_EMBED` names a directory at build time (the console's static export,
//! `apps/console/out`), its files are embedded too; otherwise the binary carries no console and
//! `forge serve` serves one only from `FORGE_CONSOLE_DIR`.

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
    embed_console(&out);
}

fn embed_console(out: &std::path::Path) {
    println!("cargo:rerun-if-env-changed=FORGE_CONSOLE_EMBED");
    let mut files = Vec::new();
    if let Some(dir) = env::var_os("FORGE_CONSOLE_EMBED").filter(|d| !d.is_empty()) {
        let dir = PathBuf::from(dir);
        let dir = dir
            .canonicalize()
            .unwrap_or_else(|e| panic!("FORGE_CONSOLE_EMBED={}: {e}", dir.display()));
        assert!(
            dir.join("index.html").is_file(),
            "FORGE_CONSOLE_EMBED={} has no index.html; run `make console` first",
            dir.display()
        );
        collect(&dir, &dir, &mut files);
        files.sort();
    }
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, abs) in &files {
        println!("cargo:rerun-if-changed={}", abs.display());
        code.push_str(&format!(
            "    ({rel:?}, include_bytes!({:?})),\n",
            abs.display().to_string()
        ));
    }
    code.push_str("];\n");
    fs::write(out.join("console_files.rs"), code).unwrap();
}

fn collect(root: &std::path::Path, dir: &std::path::Path, files: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        let ft = e.file_type().unwrap();
        let path = e.path();
        if ft.is_dir() {
            collect(root, &path, files);
        } else if ft.is_file() {
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            files.push((rel, path));
        }
    }
}
