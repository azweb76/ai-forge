//! Bounded local Markdown reference checks. Never follow remote links.
use super::{Check, MAX_LINKS_PER_LINE, MAX_REFERENCE_LINE, MAX_REFERENCES_PER_FILE, parent};
use std::collections::BTreeMap;

fn escaped(line: &str, index: usize) -> bool {
    line.as_bytes()[..index]
        .iter()
        .rev()
        .take_while(|&&byte| byte == b'\\')
        .count()
        % 2
        != 0
}

/// Extracts inline destinations and reference definitions from a Markdown line.
/// Code spans and escaped link openers are skipped.
fn markdown_targets(line: &str) -> (Vec<&str>, bool) {
    let mut targets = Vec::new();
    if let Some(definition) = line.trim_start().strip_prefix('[')
        && let Some((_, destination)) = definition.split_once("]:")
    {
        if let Some(destination) = link_target(destination, false) {
            targets.push(destination);
        }
        return (targets, true);
    }
    let mut offset = 0;
    let mut code = 0;
    let mut label = false;
    let mut links = 0;
    while let Some(index) = line[offset..].find(['`', '[', ']']) {
        let index = offset + index;
        offset = index + 1;
        if escaped(line, index) {
            continue;
        }
        match line.as_bytes()[index] {
            b'`' => {
                let count = line[index..].bytes().take_while(|&byte| byte == b'`').count();
                offset = index + count;
                if code == 0 {
                    code = count;
                } else if code == count {
                    code = 0;
                }
            }
            b'[' if code == 0 => label = true,
            b']' if code == 0 && label => {
                label = false;
                if let Some(destination) = line[offset..].strip_prefix('(') {
                    if links >= MAX_LINKS_PER_LINE {
                        return (targets, false);
                    }
                    links += 1;
                    if let Some(destination) = link_target(destination, true) {
                        targets.push(destination);
                    }
                }
            }
            _ => {}
        }
    }
    (targets, true)
}

fn link_target(destination: &str, inline: bool) -> Option<&str> {
    let destination = destination.trim_start();
    if let Some(destination) = destination.strip_prefix('<') {
        return destination.split_once('>').map(|(target, _)| target);
    }
    let mut depth = 0;
    let mut escape_next = false;
    for (i, ch) in destination.char_indices() {
        if std::mem::take(&mut escape_next) {
            continue;
        }
        match ch {
            '\\' => escape_next = true,
            '(' => depth += 1,
            ')' if depth == 0 && inline => return Some(&destination[..i]),
            ')' if depth > 0 => depth -= 1,
            ch if ch.is_whitespace() && depth == 0 => return Some(&destination[..i]),
            _ => {}
        }
    }
    (!inline).then_some(destination)
}

fn decode_target(target: &str) -> Option<String> {
    let mut output = Vec::with_capacity(target.len());
    let mut bytes = target.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'%' => {
                let hi = char::from(bytes.next()?).to_digit(16)?;
                let lo = char::from(bytes.next()?).to_digit(16)?;
                output.push((hi * 16 + lo) as u8);
            }
            b'\\' => output.push(bytes.next()?),
            _ => output.push(byte),
        }
    }
    String::from_utf8(output).ok()
}

fn relative_target(source: &str, target: &str) -> Option<String> {
    let target = target.split(['#', '?']).next()?;
    if target.is_empty() || target.starts_with(['~', '/']) || target.contains(':') {
        return None;
    }
    let decoded = decode_target(target)?;
    let mut components: Vec<&str> = parent(source).split('/').filter(|part| !part.is_empty()).collect();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                // A reference outside the repository cannot be checked at this commit.
                components.pop()?;
            }
            part => components.push(part),
        }
    }
    Some(components.join("/"))
}

fn path_exists(paths: &BTreeMap<String, u64>, target: &str) -> bool {
    if target.is_empty() || paths.contains_key(target) {
        return true;
    }
    let prefix = format!("{target}/");
    paths
        .range(prefix.clone()..)
        .next()
        .is_some_and(|(path, _)| path.starts_with(&prefix))
}

pub(super) fn assess_references(
    paths: &BTreeMap<String, u64>,
    complete: bool,
    path: &str,
    body: &str,
    imports: bool,
    check: &mut Check,
) {
    let mut fence: Option<(u8, usize)> = None;
    let mut inspected = 0;
    for (index, line) in body.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(&byte @ (b'`' | b'~')) = trimmed.as_bytes().first() {
            let count = trimmed.bytes().take_while(|&item| item == byte).count();
            if count >= 3 && fence.is_none() {
                fence = Some((byte, count));
                continue;
            }
            if fence.is_some_and(|(marker, open)| marker == byte && count >= open) && trimmed[count..].trim().is_empty()
            {
                fence = None;
                continue;
            }
        }
        if fence.is_some() || line.starts_with("    ") || line.starts_with('\t') {
            continue;
        }
        if line.len() > MAX_REFERENCE_LINE {
            if line.contains(['[', '@']) {
                check.unknown(format!(
                    "{path} has a line that exceeds the reference inspection limit."
                ));
            }
            continue;
        }
        let (targets, all_links) = markdown_targets(line);
        if !all_links {
            check.unknown(format!("{path} exceeds the per-line link inspection limit."));
        }
        let mut targets: Vec<(&str, bool)> = targets.into_iter().map(|target| (target, false)).collect();
        if imports
            && let Some(target) = trimmed
                .strip_prefix('@')
                .and_then(|rest| rest.split_whitespace().next())
            && (target.contains('/') || target.contains('.'))
        {
            targets.push((target, true));
        }
        for (target, import) in targets {
            if inspected >= MAX_REFERENCES_PER_FILE {
                check.unknown(format!("{path} exceeds the reference inspection limit."));
                return;
            }
            inspected += 1;
            let Some(target) = relative_target(path, target) else {
                if import {
                    check.unknown(format!(
                        "{path} has an import outside the assessed tree at line {}.",
                        index + 1
                    ));
                }
                continue;
            };
            if !path_exists(paths, &target) {
                let message = format!("{path} has an unresolved local reference on line {}.", index + 1);
                if complete {
                    check.fail(message);
                } else {
                    check.unknown(message);
                }
            } else if import {
                check.unknown(format!(
                    "{path} has a Claude Code import whose startup expansion was not verified at line {}.",
                    index + 1
                ));
            }
        }
    }
}
