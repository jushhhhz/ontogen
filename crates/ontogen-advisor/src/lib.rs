pub mod audit;
pub mod changelog;
pub mod checkpoint;
pub mod discovery;
pub mod findings;
pub mod ontogen_bridge;
pub mod pim;
pub mod queue;
pub mod report;
pub mod roadmap;
pub mod specs;

use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::audit::{AuditDepth, AuditSchedulingPolicy};
use crate::checkpoint::{CheckpointRecord, write_checkpoint_bundle};
use crate::discovery::{ProjectDiscovery, discover_project};
use crate::findings::{Finding, evaluate_adv1_findings};
use crate::ontogen_bridge::{OntogenStatusSummary, inspect_ontogen};
use crate::pim::{ProjectIntentModel, build_pim};
use crate::roadmap::{RoadmapState, extract_roadmap_state};
use crate::specs::{SpecificationIndex, index_specifications};

pub const ADVISOR_SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Error)]
pub enum AdvisorError {
    #[error("workspace path does not exist: {0}")]
    MissingWorkspace(String),
    #[error("path escapes authorized workspace root: {0}")]
    PathEscape(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, AdvisorError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssessOptions {
    pub depth: AuditDepth,
    pub write_checkpoint: bool,
    pub quick: bool,
}

impl Default for AssessOptions {
    fn default() -> Self {
        Self {
            depth: AuditDepth::Level2TargetedAudit,
            write_checkpoint: false,
            quick: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssessmentBundle {
    pub schema_version: String,
    pub generated_at: String,
    pub discovery: ProjectDiscovery,
    pub spec_index: SpecificationIndex,
    pub pim: ProjectIntentModel,
    pub roadmap: RoadmapState,
    pub findings: Vec<Finding>,
    pub ontogen: OntogenStatusSummary,
    pub scheduling_policy: AuditSchedulingPolicy,
    pub checkpoint: CheckpointRecord,
}

/// Run a read-only ADV-1 assessment of `workspace_root`, optionally persisting `.advisor/` state.
pub fn assess_workspace(workspace_root: &Path, options: &AssessOptions) -> Result<AssessmentBundle> {
    let discovery = discover_project(workspace_root)?;
    let spec_index = index_specifications(&discovery.root, &discovery.spec_candidates)?;
    let pim = build_pim(&discovery, &spec_index)?;
    let roadmap = extract_roadmap_state(&discovery.root, &spec_index)?;
    let ontogen = inspect_ontogen(&discovery.root);
    let findings = evaluate_adv1_findings(&discovery, &spec_index, &roadmap, &ontogen);
    let scheduling_policy = AuditSchedulingPolicy::default();

    let checkpoint = CheckpointRecord {
        schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
        checkpoint_id: format!("chk-{}", Utc::now().format("%Y%m%dT%H%M%SZ")),
        recorded_at: Utc::now().to_rfc3339(),
        revision: discovery.git_head.as_ref().map(|head| format!("{head}:{}", discovery.fingerprint)).unwrap_or_else(|| discovery.fingerprint.clone()),
        depth: options.depth,
        finding_count: findings.len(),
        spec_count: spec_index.entries.len(),
        coverage_mode: "structural_only".to_string(),
    };

    let bundle = AssessmentBundle {
        schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
        generated_at: Utc::now().to_rfc3339(),
        discovery,
        spec_index,
        pim,
        roadmap,
        findings,
        ontogen,
        scheduling_policy,
        checkpoint,
    };

    if options.write_checkpoint {
        write_checkpoint_bundle(&bundle)?;
    }

    Ok(bundle)
}
