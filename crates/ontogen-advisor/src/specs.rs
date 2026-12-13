use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{ADVISOR_SCHEMA_VERSION, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecAuthority {
    Unknown,
    Approved,
    Draft,
    Historical,
    Superseded,
    Experimental,
    ReleaseSpecific,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecEntry {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub authority: SpecAuthority,
    pub content_hash: String,
    pub line_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecificationIndex {
    pub schema_version: String,
    pub entries: Vec<SpecEntry>,
}

pub fn index_specifications(root: &Path, candidates: &[PathBuf]) -> Result<SpecificationIndex> {
    let mut entries = Vec::new();
    for path in candidates {
        let bytes = fs::read(path)?;
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let text = String::from_utf8_lossy(&bytes);
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");

        entries.push(SpecEntry {
            id: format!("spec-{}", &hash[..12]),
            kind: classify_kind(&rel),
            authority: classify_authority(&rel, &text),
            path: rel,
            content_hash: hash,
            line_count: text.lines().count(),
        });
    }

    Ok(SpecificationIndex {
        schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
        entries,
    })
}

fn classify_kind(rel: &str) -> String {
    let fname = std::path::Path::new(rel)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(rel)
        .to_ascii_uppercase();
    let tokens: Vec<&str> = fname
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.contains(&"PRD") {
        "prd".to_string()
    } else if tokens.contains(&"TRD") {
        "trd".to_string()
    } else if tokens.contains(&"SDD") {
        "sdd".to_string()
    } else if tokens.contains(&"ROADMAP") {
        "roadmap".to_string()
    } else if tokens.contains(&"ADR") {
        "adr".to_string()
    } else if tokens.contains(&"AGENTS") {
        "agents".to_string()
    } else {
        let upper = rel.to_ascii_uppercase().replace('\\', "/");
        if tokens.contains(&"SPEC") || upper.contains("SPECS/") || upper.contains("CONTRACTS/") {
            "contract_or_spec".to_string()
        } else {
            "documentation".to_string()
        }
    }
}

fn classify_authority(rel: &str, text: &str) -> SpecAuthority {
    let lower_path = rel.to_ascii_lowercase();
    let header: String = text.lines().take(20).collect::<Vec<_>>().join("\n").to_ascii_lowercase();

    if lower_path.contains("superseded") || header.contains("status: superseded") {
        SpecAuthority::Superseded
    } else if lower_path.contains("draft") || header.contains("status: draft") || header.contains("status: proposed") {
        SpecAuthority::Draft
    } else if lower_path.contains("history") || lower_path.contains("archive") || header.contains("status: historical") {
        SpecAuthority::Historical
    } else if lower_path.contains("experiment") || header.contains("status: experimental") {
        SpecAuthority::Experimental
    } else if header.lines().any(|line| line.trim() == "status: approved") {
        SpecAuthority::Approved
    } else {
        SpecAuthority::Unknown
    }
}
