//! Diagnostics returned by `validateFactory`.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

/// One finding. `file` is relative to the factory root. `pointer` is a JSON pointer into the
/// file's YAML mapping (the frontmatter, for Markdown files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub rule: String,
    pub file: String,
    pub pointer: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
}

/// The result of validating a factory tree.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub valid: bool,
    pub errors: usize,
    pub warnings: usize,
    pub notes: usize,
    pub diagnostics: Vec<Diagnostic>,
}

impl Report {
    pub fn from_diagnostics(mut diagnostics: Vec<Diagnostic>) -> Self {
        diagnostics.sort_by(|a, b| {
            (a.severity, &a.file, a.line, a.column, &a.pointer, &a.rule)
                .cmp(&(b.severity, &b.file, b.line, b.column, &b.pointer, &b.rule))
        });
        diagnostics.dedup();
        let count = |s| diagnostics.iter().filter(|d| d.severity == s).count();
        let errors = count(Severity::Error);
        Report {
            valid: errors == 0,
            errors,
            warnings: count(Severity::Warning),
            notes: count(Severity::Note),
            diagnostics,
        }
    }

    pub fn has(&self, severity: Severity, rule: &str) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == severity && d.rule == rule)
    }
}

/// Collects diagnostics while a tree is checked.
#[derive(Debug, Default)]
pub struct Sink {
    pub items: Vec<Diagnostic>,
}

impl Sink {
    pub fn push(
        &mut self,
        severity: Severity,
        rule: &str,
        file: &str,
        pointer: &str,
        pos: Option<crate::yaml::Pos>,
        message: impl Into<String>,
    ) {
        self.items.push(Diagnostic {
            severity,
            rule: rule.to_string(),
            file: file.to_string(),
            pointer: pointer.to_string(),
            message: message.into(),
            line: pos.map(|p| p.line),
            column: pos.map(|p| p.col),
        });
    }
}
