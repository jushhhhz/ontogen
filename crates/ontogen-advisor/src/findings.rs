use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::discovery::ProjectDiscovery;
use crate::ontogen_bridge::OntogenStatusSummary;
use crate::roadmap::RoadmapState;
use crate::specs::SpecificationIndex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Priority {
    P0,
    P1,
    P2,
    P3,
    P4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceState {
    VerifiedDefect,
    SupportedObservation,
    SuspectedRisk,
    UnverifiedHypothesis,
    OptionalImprovement,
    Inconclusive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingStatus {
    Open,
    Acknowledged,
    Planned,
    InProgress,
    Resolved,
    VerifiedResolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub finding_id: String,
    pub category: String,
    pub title: String,
    pub description: String,
    pub priority: Priority,
    pub evidence_state: EvidenceState,
    pub status: FindingStatus,
    pub affected_locations: Vec<String>,
    pub recommended_approach: String,
}

pub fn evaluate_adv1_findings(
    discovery: &ProjectDiscovery,
    spec_index: &SpecificationIndex,
    roadmap: &RoadmapState,
    ontogen: &OntogenStatusSummary,
) -> Vec<Finding> {
    let evidence = ontogen_core::review::inspect(&discovery.root);
    with_evidence(discovery, spec_index, roadmap, ontogen, &evidence)
}

pub(crate) fn with_evidence(
    discovery: &ProjectDiscovery,
    spec_index: &SpecificationIndex,
    roadmap: &RoadmapState,
    ontogen: &OntogenStatusSummary,
    evidence: &serde_json::Value,
) -> Vec<Finding> {
    let mut out = Vec::new();

    if !discovery.excluded_sensitive_hits.is_empty() {
        out.push(make_finding(
            "security",
            "Sensitive or runtime files detected in workspace",
            format!(
                "Excluded {} sensitive/runtime file(s) from analysis; verify they are gitignored.",
                discovery.excluded_sensitive_hits.len()
            ),
            Priority::P1,
            EvidenceState::SupportedObservation,
            discovery.excluded_sensitive_hits.clone(),
            "Confirm .gitignore excludes .env, keys, certificates, and runtime .sqlite3 files.",
        ));
    }

    if spec_index.entries.is_empty() {
        out.push(make_finding(
            "specifications",
            "No formal specifications discovered",
            "No PRD, TRD, SDD, ROADMAP, or specs/ files were found; intent alignment is limited."
                .to_string(),
            Priority::P2,
            EvidenceState::SupportedObservation,
            vec![discovery.root.display().to_string()],
            "Add a README, ROADMAP, or PRD/SDD, or label inferred intent explicitly.",
        ));
    }

    if !discovery.has_tests {
        out.push(make_finding(
            "testing",
            "No automated test directory or test files detected",
            "Discovery did not observe a tests/ directory or test-named files.".to_string(),
            Priority::P2,
            EvidenceState::SuspectedRisk,
            vec![discovery.root.display().to_string()],
            "Add automated tests before claiming milestone verification.",
        ));
    }

    if !roadmap.milestones.is_empty() && !ontogen.available {
        out.push(make_finding(
            "roadmap",
            "Roadmap milestones present without Ontogen verification receipts",
            "Ontogen (.ontogen/) is not initialized in this workspace; milestone completion cannot be backed by Ontogen receipts.".to_string(),
            Priority::P3,
            EvidenceState::SupportedObservation,
            roadmap.milestones.iter().take(3).map(|m| m.source_path.clone()).collect(),
            "Run `ontogen init` or attach independent test evidence to milestone claims.",
        ));
    }

    if evidence["status"] == "smoke_only" {
        out.push(make_finding(
            "testing", "Only smoke checks observed",
            "Test inspection found no meaningful behavioral assertion. Add a regression that fails against the starter and checks the exact returned value.".to_string(),
            Priority::P2, EvidenceState::SuspectedRisk,
            evidence["test_sources"].as_array().into_iter().flatten().filter_map(|p|p.as_str().map(String::from)).collect(), "Confirm discovery and run the regression on both versions.",
        ));
    }
    for (category, title) in [
        (
            "implementation",
            "Declared integer differs from Python assignment",
        ),
        ("layer", "Declared import boundary violated"),
        ("cycle", "Python import cycle detected"),
    ] {
        let field = if category == "cycle" {
            "cycle_edges"
        } else {
            category
        };
        if let Some(items) = evidence[field].as_array().filter(|v| !v.is_empty()) {
            out.push(make_finding(
                category,
                title,
                format!("Static Python evidence ({category}): {}", evidence[field]),
                Priority::P2,
                EvidenceState::SuspectedRisk,
                items
                    .iter()
                    .filter_map(|v| {
                        let edge = if category == "cycle" { &v[0] } else { v };
                        Some(format!("{}:{}", edge[0].as_str()?, edge[1].as_u64()?))
                    })
                    .collect(),
                if category == "implementation" {
                    "Check assignment, scope and runtime overrides against the cited specification."
                } else {
                    "Review dependency direction and separate shared contracts."
                },
            ));
        }
    }
    out
}

fn make_finding(
    category: &str,
    title: &str,
    description: String,
    priority: Priority,
    evidence_state: EvidenceState,
    affected_locations: Vec<String>,
    recommended_approach: &str,
) -> Finding {
    let mut h = Sha256::new();
    h.update(category.as_bytes());
    h.update(title.as_bytes());
    let digest = format!("{:x}", h.finalize());

    Finding {
        finding_id: format!("fnd-{}", &digest[..12]),
        category: category.to_string(),
        title: title.to_string(),
        description,
        priority,
        evidence_state,
        status: FindingStatus::Open,
        affected_locations,
        recommended_approach: recommended_approach.to_string(),
    }
}
