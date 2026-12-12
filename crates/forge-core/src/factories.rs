//! Factories (phase 4b): one forge hosts several factory trees, each with a short id.

use std::path::{Component, Path, PathBuf};

/// A factory id: lower-case letters, digits and `-`, 1 to 40 characters, starting with a letter
/// or digit.
pub fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `path` as an absolute path: canonical when it exists, otherwise joined to the working
/// directory with `.` and `..` folded.
pub fn absolute(path: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(path) {
        return p;
    }
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The `name` in a factory's `factory.yaml`, when it has one.
pub fn display_name(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("factory.yaml")).ok()?;
    let doc = crate::yaml::parse_document(&text).ok()?;
    let name = doc.value.get("name")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.chars().take(200).collect())
}

/// Whether two factory directories overlap: the same directory, or one inside the other.
pub fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        for ok in ["default", "payments", "a", "docs-2", "x0"] {
            assert!(id_ok(ok), "{ok}");
        }
        for bad in ["", "Payments", "-a", "a_b", "a/b", "a.b", &"a".repeat(41)] {
            assert!(!id_ok(bad), "{bad}");
        }
    }

    #[test]
    fn overlap() {
        assert!(overlaps(Path::new("/f/a"), Path::new("/f/a")));
        assert!(overlaps(Path::new("/f/a/b"), Path::new("/f/a")));
        assert!(overlaps(Path::new("/f"), Path::new("/f/a")));
        assert!(!overlaps(Path::new("/f/a"), Path::new("/f/ab")));
    }
}
