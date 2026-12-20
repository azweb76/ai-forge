//! Read a small, immutable view of a GitHub repository. Only inspect selected
//! blobs, never clone, follow repository links, or execute project code.
use crate::codehost::{Access, Api};
use crate::hosts::RepoId;
use crate::readiness::{MAX_DOCUMENTS, wanted_paths};
use base64::Engine;
use serde::Deserialize;
use std::collections::BTreeMap;

const MAX_DOCUMENT: u64 = 128 * 1024;
const MAX_TOTAL: u64 = 1024 * 1024;
const MAX_TREE: usize = 12 * 1024 * 1024;

pub struct View {
    pub revision: String,
    pub paths: BTreeMap<String, u64>,
    pub files: BTreeMap<String, String>,
    pub gaps: Vec<String>,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
    commit: CommitData,
}
#[derive(Deserialize)]
struct CommitData {
    tree: Object,
}
#[derive(Deserialize)]
struct Object {
    sha: String,
}
#[derive(Deserialize)]
struct Tree {
    tree: Vec<Entry>,
    truncated: bool,
}
#[derive(Deserialize)]
struct Entry {
    path: String,
    mode: String,
    sha: String,
    size: Option<u64>,
}
#[derive(Deserialize)]
struct Blob {
    content: String,
    encoding: String,
    sha: String,
}

fn oid(sha: &str) -> Result<&str, String> {
    if matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(sha)
    } else {
        Err("GitHub returned an invalid object ID".into())
    }
}

/// Bound actual bytes even when the server does not supply Content-Length.
/// Error bodies can contain private repository content and are never forwarded.
async fn read<T: serde::de::DeserializeOwned>(request: reqwest::RequestBuilder, max: usize) -> Result<T, String> {
    let mut response = request
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|_| "Could not reach the GitHub API")?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub returned {}. Check the revision and read access.",
            response.status()
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Incomplete GitHub response")? {
        if chunk.len() > max - bytes.len() {
            return Err("GitHub response exceeds the assessment limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Unexpected GitHub response".into())
}

pub async fn inspect(
    api: &Api<'_>,
    id: &RepoId,
    reference: &str,
    harness: &str,
    directory: &str,
    login: Option<String>,
) -> Result<View, String> {
    let token = api
        .session_token(id, Access::Read)
        .await
        .map_err(|_| "Could not obtain a read credential for this repository")?
        .map(|t| t.token)
        .or(login);
    let base = format!("{}/repos/{}", api.host.api_url(), id.full_name());
    let get = |path: &str| {
        let request = api.http.get(format!("{base}/{path}"));
        match &token {
            None => request,
            Some(t) => request.bearer_auth(t),
        }
    };
    let mut request = get("commits").query(&[("per_page", "1")]);
    if !reference.is_empty() {
        request = request.query(&[("sha", reference)]);
    }
    let commits: Vec<Commit> = read(request, 512 * 1024).await?;
    let commit = commits.first().ok_or("No commits found at that revision")?;
    let tree_id = oid(&commit.commit.tree.sha)?;
    let tree: Tree = read(get(&format!("git/trees/{tree_id}?recursive=1")), MAX_TREE).await?;
    let mut view = View {
        revision: oid(&commit.sha)?.to_string(),
        paths: BTreeMap::new(),
        files: BTreeMap::new(),
        gaps: vec![],
    };
    if tree.truncated {
        view.gaps.push("GitHub returned only part of the tree.".into());
    }
    let mut objects = BTreeMap::new();
    for entry in tree.tree {
        if !matches!(entry.mode.as_str(), "100644" | "100755" | "120000") {
            continue;
        }
        let path = entry.path;
        if path.split('/').any(|p| matches!(p, "" | "." | "..")) || path.contains(['\0', '\\']) {
            continue;
        }
        view.paths.insert(path.clone(), entry.size.unwrap_or(u64::MAX));
        if entry.mode != "120000" {
            objects.insert(path, entry.sha);
        }
    }
    let selected = wanted_paths(harness, directory, &view.paths);
    // A symlink may be named like an instruction file, but its target could
    // escape the checkout. Never treat it as a verified source or reference.
    view.paths.retain(|p, _| objects.contains_key(p));
    let mut total = 0;
    for (index, path) in selected.iter().enumerate() {
        if index >= MAX_DOCUMENTS {
            view.gaps.push(format!(
                "Only the first {MAX_DOCUMENTS} instruction and skill files were checked."
            ));
            break;
        }
        let Some(size) = view.paths.get(path).copied() else {
            view.gaps.push(format!("Cannot read {path} as a regular file."));
            continue;
        };
        if size > MAX_DOCUMENT || total + size > MAX_TOTAL {
            view.gaps
                .push(format!("{path} exceeds the per-file or total read limit."));
            continue;
        }
        total += size;
        let sha = oid(&objects[path])?;
        let blob: Result<Blob, _> = read(get(&format!("git/blobs/{sha}")), 2 * MAX_DOCUMENT as usize).await;
        let text = blob
            .ok()
            .filter(|b| b.encoding == "base64" && b.sha == sha)
            .and_then(|b| {
                let data: Vec<u8> = b.content.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
                base64::engine::general_purpose::STANDARD.decode(data).ok()
            })
            .filter(|bytes| bytes.len() as u64 == size)
            .and_then(|bytes| String::from_utf8(bytes).ok());
        if let Some(text) = text {
            view.files.insert(path.clone(), text);
        } else {
            view.gaps.push(format!("Could not verify the complete text of {path}."));
        }
    }
    Ok(view)
}
