//! The console (phase 4): the static export of `apps/console`, served under `/console/` on the
//! API's origin.
//!
//! A release build embeds the export when `FORGE_CONSOLE_EMBED` names its directory at build time
//! (`make build` does). `FORGE_CONSOLE_DIR` serves a directory instead, for development and tests.
//! Each HTML page gets a Content-Security-Policy that allows its own inline scripts by hash and
//! nothing else, so the console runs no script that was not in the build.

use base64::Engine;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/console_files.rs"));
}

/// Where the console is served.
pub const BASE: &str = "/console";

/// One file of the export.
#[derive(Debug, Clone)]
pub struct Asset {
    pub body: Cow<'static, [u8]>,
    pub content_type: &'static str,
    /// The policy for an HTML page.
    pub csp: Option<String>,
    /// Whether the file name carries a content hash (`_next/static/`), so it can be cached.
    pub immutable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Console {
    files: BTreeMap<String, Asset>,
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("txt") => "text/plain; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        _ => "application/octet-stream",
    }
}

/// The text of every inline `<script>` (one without `src`) in an HTML page.
pub fn inline_scripts(html: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<script") {
        let after = &rest[i + 7..];
        let Some(close) = after.find('>') else { break };
        let attrs = &after[..close];
        let body_start = &after[close + 1..];
        let Some(end) = body_start.find("</script>") else { break };
        let has_src = attrs
            .split(|c: char| c.is_whitespace())
            .any(|a| a.to_ascii_lowercase().starts_with("src="));
        if !has_src && !body_start[..end].is_empty() {
            out.push(&body_start[..end]);
        }
        rest = &body_start[end + 9..];
    }
    out
}

/// The Content-Security-Policy for one page: its own inline scripts by hash, same-origin
/// everything else, no framing, and forms only to this origin.
pub fn policy(html: &str) -> String {
    let mut hashes: Vec<String> = inline_scripts(html)
        .into_iter()
        .map(|s| {
            format!(
                "'sha256-{}'",
                base64::engine::general_purpose::STANDARD.encode(Sha256::digest(s.as_bytes()))
            )
        })
        .collect();
    hashes.sort();
    hashes.dedup();
    let mut script = String::from("'self'");
    for h in hashes {
        script.push(' ');
        script.push_str(&h);
    }
    format!(
        "default-src 'none'; script-src {script}; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; connect-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
    )
}

impl Console {
    fn insert(&mut self, path: &str, body: Cow<'static, [u8]>) {
        let content_type = content_type(path);
        let csp = path.ends_with(".html").then(|| policy(&String::from_utf8_lossy(&body)));
        self.files.insert(
            path.to_string(),
            Asset {
                body,
                content_type,
                csp,
                immutable: path.starts_with("_next/static/"),
            },
        );
    }

    /// The export built into this binary, if any.
    pub fn embedded() -> Console {
        let mut c = Console::default();
        for (path, body) in embedded::FILES {
            c.insert(path, Cow::Borrowed(body));
        }
        c
    }

    /// The export in `dir` (`apps/console/out`). Symlinks are not followed.
    pub fn from_dir(dir: &Path) -> std::io::Result<Console> {
        let mut c = Console::default();
        let mut stack = vec![String::new()];
        while let Some(rel) = stack.pop() {
            for e in std::fs::read_dir(dir.join(&rel))? {
                let e = e?;
                let name = e.file_name().to_string_lossy().into_owned();
                let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
                let ft = e.file_type()?;
                if ft.is_dir() {
                    stack.push(path);
                } else if ft.is_file() {
                    c.insert(&path, Cow::Owned(std::fs::read(e.path())?));
                }
            }
        }
        if !c.files.contains_key("index.html") {
            return Err(std::io::Error::other(format!(
                "{} has no index.html; build the console with `make console`",
                dir.display()
            )));
        }
        Ok(c)
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The file for a request path below `/console/`: `x/` is `x/index.html`, and `x` may also be
    /// `x.html` or `x/index.html`. A path under `f/` is the app's `index.html`.
    pub fn lookup(&self, path: &str) -> Option<&Asset> {
        let path = path.trim_start_matches('/');
        if path.split('/').any(|s| s == ".." || s == ".") {
            return None;
        }
        if path.is_empty() || path.ends_with('/') {
            return self.files.get(&format!("{path}index.html"));
        }
        self.files
            .get(path)
            .or_else(|| self.files.get(&format!("{path}.html")))
            .or_else(|| self.files.get(&format!("{path}/index.html")))
            // `f/{factory}/...` is a link into one factory; the app moves it into the hash.
            .or_else(|| path.starts_with("f/").then(|| self.files.get("index.html")).flatten())
    }

    /// The export's own not-found page.
    pub fn not_found(&self) -> Option<&Asset> {
        self.files.get("404.html")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_scripts_are_hashed() {
        let html = r#"<html><script src="/console/_next/a.js" async=""></script><script>self.x=1</script><script id="d" type="application/json">{"a":1}</script></html>"#;
        assert_eq!(inline_scripts(html), vec!["self.x=1", "{\"a\":1}"]);
        let p = policy(html);
        let want = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(b"self.x=1"));
        assert!(p.contains(&format!("'sha256-{want}'")), "{p}");
        assert!(p.contains("frame-ancestors 'none'"));
        assert!(!p.contains("unsafe-eval"));
    }

    #[test]
    fn lookup_maps_paths() {
        let mut c = Console::default();
        c.insert("index.html", Cow::Borrowed(b"<html></html>"));
        c.insert("runs/index.html", Cow::Borrowed(b"<html></html>"));
        c.insert("_next/static/a.js", Cow::Borrowed(b"x"));
        assert!(c.lookup("").is_some());
        assert!(c.lookup("/runs/").is_some());
        assert!(c.lookup("runs").is_some());
        assert!(c.lookup("_next/static/a.js").unwrap().immutable);
        assert!(c.lookup("../index.html").is_none());
        assert!(c.lookup("missing").is_none());
        assert!(c.lookup("f/payments/runs").is_some());
        assert!(c.lookup("f/../index.html").is_none());
    }
}
