use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{OntogenError, Result};

pub fn normalize_path(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    p.to_path_buf()
}

pub fn resolve_workspace(explicit: Option<&Path>) -> Result<(PathBuf, &'static str)> {
    if let Some(exp) = explicit {
        let ws = std::fs::canonicalize(exp).map_err(|e| OntogenError::new(e.to_string()))?;
        let ws = normalize_path(&ws);
        if !ws.is_dir() {
            return Err(OntogenError::new("The workspace must be an existing directory."));
        }
        return Ok((ws, "explicit"));
    }
    let cwd = normalize_path(&std::fs::canonicalize(std::env::current_dir()?)?);
    for parent in cwd.ancestors() {
        if parent.join(".ontogen").is_dir() {
            return Ok((parent.to_path_buf(), "discovered_ontogen"));
        }
        if parent.join(".git").exists() {
            return Ok((parent.to_path_buf(), "discovered_git"));
        }
    }
    Ok((cwd, "cwd_fallback"))
}

pub fn validate_workflow(name: &str) -> Result<&str> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return Err(OntogenError::new(
            "Workflow name must be 1-64 lowercase alphanumeric, '-' or '_' characters.",
        ));
    }
    let first = bytes[0];
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(OntogenError::new(
            "Workflow name must be 1-64 lowercase alphanumeric, '-' or '_' characters.",
        ));
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(OntogenError::new(
            "Workflow name must be 1-64 lowercase alphanumeric, '-' or '_' characters.",
        ));
    }
    Ok(name)
}

pub fn validate_operation_id(op_id: Option<&str>) -> Result<Option<&str>> {
    let Some(id) = op_id else {
        return Ok(None);
    };
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 128 {
        return Err(OntogenError::new(
            "operation_id must be 1-128 characters starting with alphanumeric and containing only [A-Za-z0-9._:-].",
        ));
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(OntogenError::new(
            "operation_id must be 1-128 characters starting with alphanumeric and containing only [A-Za-z0-9._:-].",
        ));
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
    {
        return Err(OntogenError::new(
            "operation_id must be 1-128 characters starting with alphanumeric and containing only [A-Za-z0-9._:-].",
        ));
    }
    Ok(Some(id))
}

pub fn required_text(value: &str, label: &str, limit: usize) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || value.chars().count() > limit {
        return Err(OntogenError::new(format!(
            "{label} must be nonempty text of at most {limit} characters."
        )));
    }
    Ok(trimmed.to_string())
}

pub fn read_file_limited(path: &Path, max_bytes: usize) -> Result<String> {
    let mut file = File::open(path)?;
    let mut buf = Vec::new();
    file.by_ref().take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(OntogenError::new(format!(
            "{} exceeds {max_bytes} bytes.",
            path.display()
        )));
    }
    let text = String::from_utf8(buf)
        .map_err(|e| OntogenError::new(format!("Invalid UTF-8 in {}: {e}", path.display())))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

pub fn glob_matches(rel_path: &str, pattern: &str) -> bool {
    let norm_path = rel_path.replace('\\', "/");
    let norm_path = norm_path.trim_matches('/');
    let norm_pat = pattern.replace('\\', "/");
    let norm_pat = norm_pat.trim_matches('/');
    if norm_pat == "*" || norm_pat == "**" {
        return true;
    }
    glob_match_bytes(norm_pat.as_bytes(), norm_path.as_bytes())
}

fn glob_match_bytes(pat: &[u8], path: &[u8]) -> bool {
    if pat.is_empty() {
        return path.is_empty();
    }
    if pat.starts_with(b"**/") {
        let rest_pat = &pat[3..];
        if glob_match_bytes(rest_pat, path) {
            return true;
        }
        for (i, &b) in path.iter().enumerate() {
            if b == b'/' && glob_match_bytes(rest_pat, &path[i + 1..]) {
                return true;
            }
        }
        return false;
    }
    if pat == b"/**" {
        return path.starts_with(b"/");
    }
    if pat.starts_with(b"**") {
        let rest_pat = &pat[2..];
        for i in 0..=path.len() {
            if glob_match_bytes(rest_pat, &path[i..]) {
                return true;
            }
        }
        return false;
    }
    if pat[0] == b'*' {
        let rest_pat = &pat[1..];
        if glob_match_bytes(rest_pat, path) {
            return true;
        }
        for (i, &b) in path.iter().enumerate() {
            if b == b'/' {
                break;
            }
            if glob_match_bytes(rest_pat, &path[i + 1..]) {
                return true;
            }
        }
        return false;
    }
    if pat[0] == b'?' {
        return !path.is_empty() && path[0] != b'/' && glob_match_bytes(&pat[1..], &path[1..]);
    }
    !path.is_empty() && pat[0] == path[0] && glob_match_bytes(&pat[1..], &path[1..])
}

pub fn path_matches_any(changed_paths: &[String], patterns: &[String]) -> bool {
    if patterns.is_empty() || patterns.iter().any(|p| p == "*" || p == "**") {
        return true;
    }
    changed_paths
        .iter()
        .any(|p| patterns.iter().any(|pat| glob_matches(p, pat)))
}
