use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::audit::AuditDepth;
use crate::{AssessmentBundle, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckpointRecord {
    pub schema_version: String,
    pub checkpoint_id: String,
    pub recorded_at: String,
    pub revision: String,
    pub depth: AuditDepth,
    pub finding_count: usize,
    pub spec_count: usize,
    pub coverage_mode: String,
    #[serde(default)]
    pub assessment_digest: Option<String>,
}

pub fn write_checkpoint_bundle(bundle: &AssessmentBundle) -> Result<()> {
    let adv_dir = bundle.discovery.root.join(".advisor");
    let gov_dir = adv_dir.join("governance");
    fs::create_dir_all(&gov_dir)?;

    atomic_write_json(&adv_dir.join("project.json"), &bundle.discovery)?;
    atomic_write_json(&adv_dir.join("checkpoint.json"), &bundle.checkpoint)?;
    atomic_write_json(&adv_dir.join("findings.json"), &bundle.findings)?;
    atomic_write_json(&gov_dir.join("specification-index.json"), &bundle.spec_index)?;
    atomic_write_json(&gov_dir.join("project-intent.json"), &bundle.pim)?;
    atomic_write_json(&gov_dir.join("roadmap-state.json"), &bundle.roadmap)?;

    Ok(())
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let json = serde_json::to_string_pretty(value)?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, json.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}
