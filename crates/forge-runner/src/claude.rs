//! Claude Code tool approval for the result file Forge requires.

use std::path::Path;

/// Grant the Forge result path to a directly invoked, non-interactive Claude Code.
/// Claude Code uses Edit rules for its Write tool as well.
fn claude_result_rule(executor: &str, argv: &[String], workspace: &Path) -> Option<String> {
    let program = Path::new(argv.first()?).file_name()?.to_str()?;
    if executor != "claude-code"
        || !matches!(program, "claude" | "claude.exe")
        || !argv
            .iter()
            .skip(1)
            .take_while(|a| *a != "--")
            .any(|a| matches!(a.as_str(), "-p" | "--print"))
    {
        return None;
    }
    let workspace = workspace.to_str()?;
    // Claude rules use gitignore patterns. Only put literal paths in an allow rule.
    if !workspace.starts_with('/') || workspace.chars().any(|c| "*?[]!\\()".contains(c) || c.is_control()) {
        return None;
    }
    Some(format!("Edit(/{workspace}/.forge/result.json)"))
}

pub(crate) fn executor_args(executor: &str, argv: &[String], workspace: &Path) -> Vec<String> {
    let mut args = argv[1..].to_vec();
    if let Some(rule) = claude_result_rule(executor, argv, workspace) {
        let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
        if let Some(allowed) = args[..end]
            .iter()
            .position(|a| matches!(a.as_str(), "--allowedTools" | "--allowed-tools"))
        {
            if !args[allowed + 1..end]
                .iter()
                .take_while(|a| !a.starts_with('-'))
                .any(|a| a == &rule)
            {
                args.insert(allowed + 1, rule);
            }
        } else if let Some(allowed) = args[..end]
            .iter_mut()
            .find(|a| a.starts_with("--allowedTools=") || a.starts_with("--allowed-tools="))
        {
            allowed.push(',');
            allowed.push_str(&rule);
        } else {
            args.splice(end..end, ["--allowedTools".into(), rule]);
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_permission_is_scoped_to_the_absolute_forge_result() {
        let args = [
            "claude",
            "-p",
            "--model",
            "sonnet",
            "--allowed-tools",
            "Read",
            "--disallowedTools",
            "Bash",
        ]
        .map(str::to_owned);
        assert_eq!(
            executor_args("claude-code", &args, Path::new("/work/session with spaces")),
            [
                "-p",
                "--model",
                "sonnet",
                "--allowed-tools",
                "Edit(//work/session with spaces/.forge/result.json)",
                "Read",
                "--disallowedTools",
                "Bash"
            ]
        );
        for (executor, program, mode, dir) in [
            ("claude-code", "wrapper", "-p", "/work/session"),
            ("default", "claude", "-p", "/work/session"),
            ("claude-code", "claude", "--help", "/work/session"),
            ("claude-code", "claude", "-p", "/work/*"),
        ] {
            let argv = [program, mode].map(str::to_owned);
            assert_eq!(executor_args(executor, &argv, Path::new(dir)), [mode]);
        }
    }
}
