use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::findings::Finding;
use crate::specs::{SpecAuthority, SpecificationIndex};
use crate::{ADVISOR_SCHEMA_VERSION, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvisorConfig {
    pub schema_version: String,
    #[serde(default)]
    pub external_spec_roots: Vec<PathBuf>,
    #[serde(default = "default_true")]
    pub read_only_source_review: bool,
    #[serde(default)]
    pub allow_external_network: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AdvisorConfig {
    fn default() -> Self {
        Self {
            schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
            external_spec_roots: Vec::new(),
            read_only_source_review: true,
            allow_external_network: false,
        }
    }
}

pub fn load_advisor_config(workspace_root: &Path) -> Result<AdvisorConfig> {
    let path = workspace_root.join(".advisor").join("config.json");
    if !path.exists() {
        return Ok(AdvisorConfig::default());
    }
    let content = fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&content)?)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExceptionRecord {
    pub exception_id: String,
    pub requirement_id: String,
    pub category: String,
    pub rationale: String,
    pub approved_by: String,
    pub expires_at_epoch_secs: u64,
    pub mitigation: String,
}

pub fn load_exceptions(workspace_root: &Path) -> Result<Vec<ExceptionRecord>> {
    let path = workspace_root
        .join(".advisor")
        .join("governance")
        .join("approved-exceptions.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&content)?)
}

/// Ontogen approval invariants (`ADR-003`, `ONT-SEC-001`, `ADV-LEARN-001`) can never be waived by exceptions.
pub fn is_exception_valid(rec: &ExceptionRecord, now_epoch_secs: u64) -> bool {
    let req_upper = rec.requirement_id.to_ascii_uppercase();
    if req_upper == "ADR-003" || req_upper == "ONT-SEC-001" || req_upper == "ADV-LEARN-001" {
        return false;
    }
    now_epoch_secs < rec.expires_at_epoch_secs
}

/// Filter findings suppressed by valid exceptions; returns `(remaining, suppressed_count, expired_ids)`.
pub fn apply_exceptions(
    findings: Vec<Finding>,
    exceptions: &[ExceptionRecord],
    now_epoch_secs: u64,
) -> (Vec<Finding>, usize, Vec<String>) {
    let mut expired_ids = Vec::new();
    let mut active_categories = Vec::new();

    for exc in exceptions {
        if is_exception_valid(exc, now_epoch_secs) {
            active_categories.push(exc.category.to_ascii_lowercase());
        } else {
            expired_ids.push(exc.exception_id.clone());
        }
    }

    let mut remaining = Vec::new();
    let mut suppressed = 0usize;
    for f in findings {
        if active_categories.contains(&f.category.to_ascii_lowercase()) {
            suppressed += 1;
        } else {
            remaining.push(f);
        }
    }

    (remaining, suppressed, expired_ids)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpecConflict {
    pub conflict_id: String,
    pub kind: String,
    pub doc_a: String,
    pub doc_b: String,
    pub summary: String,
}

/// Detect multiple distinct `Approved` specifications of the same authoritative kind (`prd`, `trd`, `sdd`, `roadmap`).
pub fn detect_spec_conflicts(spec_index: &SpecificationIndex) -> Vec<SpecConflict> {
    let mut by_kind: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in &spec_index.entries {
        if entry.authority != SpecAuthority::Approved {
            continue;
        }
        if matches!(entry.kind.as_str(), "prd" | "trd" | "sdd" | "roadmap") {
            by_kind
                .entry(entry.kind.clone())
                .or_default()
                .push(entry.path.clone());
        }
    }

    let mut conflicts = Vec::new();
    for (kind, paths) in by_kind {
        if paths.len() > 1 {
            let doc_a = paths[0].clone();
            let doc_b = paths[1].clone();
            let mut h = Sha256::new();
            h.update(kind.as_bytes());
            h.update(doc_a.as_bytes());
            h.update(doc_b.as_bytes());
            let hex = format!("{:x}", h.finalize());
            conflicts.push(SpecConflict {
                conflict_id: format!("conf-{}", &hex[..10]),
                kind: kind.clone(),
                doc_a: doc_a.clone(),
                doc_b: doc_b.clone(),
                summary: format!(
                    "Multiple approved `{kind}` documents detected without supersession: `{doc_a}` and `{doc_b}`."
                ),
            });
        }
    }
    conflicts
}
