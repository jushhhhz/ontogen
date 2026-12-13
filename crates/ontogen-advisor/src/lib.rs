pub mod audit;
pub mod changelog;
pub mod checkpoint;
pub mod discovery;
pub mod eval;
pub mod findings;
pub mod governance;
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
use crate::discovery::{ProjectDiscovery, discover_project_with_config};
use crate::findings::{EvidenceState, Finding, FindingStatus, Priority, evaluate_adv1_findings};
use crate::governance::{
    SpecConflict, apply_exceptions, detect_spec_conflicts, load_advisor_config, load_exceptions,
};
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
    pub spec_conflicts: Vec<SpecConflict>,
    pub suppressed_by_exceptions: usize,
}

/// Run a read-only assessment of `workspace_root`, optionally persisting `.advisor/` state.
pub fn assess_workspace(workspace_root: &Path, options: &AssessOptions) -> Result<AssessmentBundle> {
    let config = load_advisor_config(workspace_root)?;
    let discovery = discover_project_with_config(workspace_root, &config.external_spec_roots)?;
    let spec_index = index_specifications(&discovery.root, &discovery.spec_candidates)?;
    let pim = build_pim(&discovery, &spec_index)?;
    let roadmap = extract_roadmap_state(&discovery.root, &spec_index)?;
    let ontogen = inspect_ontogen(&discovery.root);
    let mut raw_findings = evaluate_adv1_findings(&discovery, &spec_index, &roadmap, &ontogen);

    let spec_conflicts = detect_spec_conflicts(&spec_index);
    for c in &spec_conflicts {
        raw_findings.push(Finding {
            finding_id: c.conflict_id.clone(),
            category: "specifications".to_string(),
            title: format!("Conflicting approved {} specifications", c.kind),
            description: c.summary.clone(),
            priority: Priority::P1,
            evidence_state: EvidenceState::SupportedObservation,
            status: FindingStatus::Open,
            affected_locations: vec![c.doc_a.clone(), c.doc_b.clone()],
            recommended_approach: "Mark the older document as `superseded` or consolidate into one authoritative spec.".to_string(),
        });
    }

    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let exceptions = load_exceptions(&discovery.root)?;
    let (mut findings, suppressed_by_exceptions, expired_ids) =
        apply_exceptions(raw_findings, &exceptions, now_secs);

    for exp_id in expired_ids {
        findings.push(Finding {
            finding_id: format!("fnd-exp-{exp_id}"),
            category: "governance".to_string(),
            title: format!("Expired or invalid exception `{exp_id}`"),
            description: format!("Controlled exception `{exp_id}` is expired or targets an immutable invariant."),
            priority: Priority::P2,
            evidence_state: EvidenceState::SupportedObservation,
            status: FindingStatus::Open,
            affected_locations: vec![".advisor/governance/approved-exceptions.json".to_string()],
            recommended_approach: "Renew, close, or remove the exception in approved-exceptions.json.".to_string(),
        });
    }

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
        spec_conflicts,
        suppressed_by_exceptions,
    };

    if options.write_checkpoint {
        write_checkpoint_bundle(&bundle)?;
    }

    Ok(bundle)
}
