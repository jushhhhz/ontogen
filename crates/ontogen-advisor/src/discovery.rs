use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{AdvisorError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDiscovery {
    pub root: PathBuf,
    pub is_git: bool,
    pub git_head: Option<String>,
    pub languages: Vec<String>,
    pub has_tests: bool,
    pub has_ontogen: bool,
    pub has_advisor_state: bool,
    pub spec_candidates: Vec<PathBuf>,
    pub excluded_sensitive_hits: Vec<String>,
    pub file_count: usize,
    pub fingerprint: String,
    #[serde(default)]
    pub unavailable_external_roots: Vec<String>,
}

const EXCLUDED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".advisor",
    ".ontogen",
    ".venv",
    "__pycache__",
    "dist",
    "build",
];

pub fn discover_project(workspace_root: &Path) -> Result<ProjectDiscovery> {
    discover_project_with_config(workspace_root, &[])
}

pub fn discover_project_with_config(
    workspace_root: &Path,
    external_spec_roots: &[PathBuf],
) -> Result<ProjectDiscovery> {
    if !workspace_root.exists() {
        return Err(AdvisorError::MissingWorkspace(
            workspace_root.display().to_string(),
        ));
    }
    let root = workspace_root.canonicalize()?;
    let is_git = root.join(".git").exists();
    let git_head = if is_git { read_git_head(&root) } else { None };

    let mut languages = BTreeSet::new();
    let mut spec_candidates = Vec::new();
    let mut excluded_sensitive_hits = Vec::new();
    let mut has_tests = false;
    let mut file_count = 0usize;
    let mut fp_hasher = Sha256::new();

    walk_dir(
        &root,
        &root,
        &mut languages,
        &mut spec_candidates,
        &mut excluded_sensitive_hits,
        &mut has_tests,
        &mut file_count,
        &mut fp_hasher,
    )?;

    let mut unavailable_external_roots = Vec::new();
    for ext_root in external_spec_roots {
        if !ext_root.exists() || !ext_root.is_dir() {
            unavailable_external_roots.push(ext_root.display().to_string());
            continue;
        }
        match ext_root.canonicalize() {
            Ok(canon) => {
                if walk_external_specs(&canon, &mut spec_candidates, &mut excluded_sensitive_hits).is_err() {
                    unavailable_external_roots.push(ext_root.display().to_string());
                }
            }
            Err(_) => {
                unavailable_external_roots.push(ext_root.display().to_string());
            }
        }
    }

    spec_candidates.sort();
    spec_candidates.dedup();
    excluded_sensitive_hits.sort();

    Ok(ProjectDiscovery {
        has_ontogen: root.join(".ontogen").exists(),
        has_advisor_state: root.join(".advisor").exists(),
        root,
        is_git,
        git_head,
        languages: languages.into_iter().collect(),
        has_tests,
        spec_candidates,
        excluded_sensitive_hits,
        file_count,
        fingerprint: format!("{:x}", fp_hasher.finalize()),
        unavailable_external_roots,
    })
}

fn walk_external_specs(
    dir: &Path,
    spec_candidates: &mut Vec<PathBuf>,
    excluded_sensitive_hits: &mut Vec<String>,
) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if path.is_dir() {
            if EXCLUDED_DIRS.contains(&name) {
                continue;
            }
            walk_external_specs(&path, spec_candidates, excluded_sensitive_hits)?;
        } else if path.is_file() {
            if is_sensitive_or_runtime(name) {
                excluded_sensitive_hits.push(path.display().to_string());
                continue;
            }
            if is_spec_candidate(&path, name) {
                spec_candidates.push(path);
            }
        }
    }
    Ok(())
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    languages: &mut BTreeSet<String>,
    spec_candidates: &mut Vec<PathBuf>,
    excluded_sensitive_hits: &mut Vec<String>,
    has_tests: &mut bool,
    file_count: &mut usize,
    fp_hasher: &mut Sha256,
) -> Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .collect();
    entries.sort();

    for path in entries {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();

        if path.is_symlink() { continue; }
        if path.is_dir() {
            if EXCLUDED_DIRS.contains(&name) {
                continue;
            }
            if name.eq_ignore_ascii_case("tests") || name.eq_ignore_ascii_case("test") {
                *has_tests = true;
            }
            walk_dir(
                root,
                &path,
                languages,
                spec_candidates,
                excluded_sensitive_hits,
                has_tests,
                file_count,
                fp_hasher,
            )?;
            continue;
        }

        if is_sensitive_or_runtime(name) {
            if let Ok(rel) = path.strip_prefix(root) {
                excluded_sensitive_hits.push(rel.to_string_lossy().replace('\\', "/"));
            }
            continue;
        }

        *file_count += 1;
        if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if !path.is_file() { continue; }
            fp_hasher.update((rel_str.len() as u64).to_le_bytes());
            fp_hasher.update(rel_str.as_bytes());
            let mut content = Sha256::new();
            std::io::copy(&mut fs::File::open(&path)?, &mut content)?;
            fp_hasher.update(content.finalize());
            if rel_str.contains("test") {
                *has_tests = true;
            }
        }

        detect_language(name, languages);
        if is_spec_candidate(&path, name) {
            spec_candidates.push(path);
        }
    }
    Ok(())
}

fn is_sensitive_or_runtime(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == ".env"
        || lower.starts_with(".env.")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower.ends_with(".sqlite3")
        || lower.ends_with(".db")
        || lower.ends_with(".gguf")
}

fn detect_language(name: &str, languages: &mut BTreeSet<String>) {
    if name == "Cargo.toml" || name.ends_with(".rs") {
        languages.insert("Rust".to_string());
    } else if name == "package.json" || name.ends_with(".ts") || name.ends_with(".js") {
        languages.insert("TypeScript/JavaScript".to_string());
    } else if name == "pyproject.toml" || name.ends_with(".py") {
        languages.insert("Python".to_string());
    } else if name == "go.mod" || name.ends_with(".go") {
        languages.insert("Go".to_string());
    }
}

fn is_spec_candidate(path: &Path, name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let in_specs_dir = path
        .components()
        .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("specs")
            || c.as_os_str().to_string_lossy().eq_ignore_ascii_case("contracts")
            || c.as_os_str().to_string_lossy().eq_ignore_ascii_case("adr"));

    if in_specs_dir && (upper.ends_with(".MD") || upper.ends_with(".YAML") || upper.ends_with(".YML")) {
        return true;
    }

    if !upper.ends_with(".MD") {
        return false;
    }

    const TOKENS: &[&str] = &[
        "VISION", "PRINCIPLES", "PRD", "TRD", "SDD", "SRS", "SPEC", "ARCHITECTURE",
        "ROADMAP", "TASKS", "AGENTS", "HANDOFF", "CHANGELOG", "README", "ADR",
    ];
    upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| TOKENS.contains(&tok))
}

fn read_git_head(root: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}
