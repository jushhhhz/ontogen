use std::fs;

use ontogen_advisor::audit::{
    AuditDepth, AuditExecutionState, AuditSchedulingPolicy, AuditTrigger, AuditUrgencyFactors,
    AuditUrgencyWeights,
};
use ontogen_advisor::specs::SpecAuthority;
use ontogen_advisor::{AssessOptions, assess_workspace};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

#[test]
fn test_root_spec_discovery_and_classification() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    for name in ["SPEC.md", "Api-Spec.MD", "spectator.md", "SPEC.rs"] {
        fs::write(root.join(name), "# Requirements").unwrap();
    }
    let bundle = assess_workspace(root, &AssessOptions {
        depth: AuditDepth::Level2TargetedAudit,
        write_checkpoint: false,
        quick: false,
    }).unwrap();
    let specs = bundle.spec_index.entries;
    assert_eq!(specs.len(), 2);
    for name in ["SPEC.md", "Api-Spec.MD"] {
        assert!(specs.iter().any(|s| s.path == name && s.kind == "contract_or_spec"));
    }
}

#[test]
fn test_adv1_non_git_discovery_specs_pim_roadmap_and_readonly_guarantee() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    fs::write(root.join("PRD.md"), "# Product Requirements\nstatus: approved\n").unwrap();
    fs::write(root.join("SDD.md"), "# System Design\nstatus: draft\n").unwrap();
    fs::write(root.join("ROADMAP.md"), "- [ ] ADV-1 In Progress\n").unwrap();
    fs::write(root.join(".env"), "SECRET_KEY=do_not_read\n").unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    let src_file = root.join("src/main.rs");
    fs::write(&src_file, "fn main() {}\n").unwrap();
    let before_hash = Sha256::digest(fs::read(&src_file).unwrap());

    let bundle = assess_workspace(
        root,
        &AssessOptions {
            depth: AuditDepth::Level2TargetedAudit,
            write_checkpoint: true,
            quick: false,
        },
    )
    .unwrap();

    // Source files remain untouched
    let after_hash = Sha256::digest(fs::read(&src_file).unwrap());
    assert_eq!(before_hash, after_hash);

    // Discovery & exclusions
    assert!(!bundle.discovery.is_git);
    assert!(bundle.discovery.languages.contains(&"Rust".to_string()));
    assert_eq!(bundle.discovery.excluded_sensitive_hits, vec![".env"]);

    // Specs & PIM
    assert!(bundle.pim.has_prd);
    assert!(bundle.pim.has_sdd);
    assert!(bundle.pim.has_roadmap);
    assert!(!bundle.pim.authoritative);
    assert!(bundle.spec_index.entries.iter().any(|e| e.authority == SpecAuthority::Draft));

    // Roadmap & checkpoint persistence
    assert_eq!(bundle.roadmap.milestones.len(), 1);
    assert!(root.join(".advisor/checkpoint.json").exists());
    assert!(root.join(".advisor/governance/project-intent.json").exists());
    assert!(!bundle.ontogen.available);
}

#[test]
fn test_adv1_adaptive_audit_contracts_and_policy_invariants() {
    let policy = AuditSchedulingPolicy::default();
    assert!(policy.resource_bounded);
    assert!(policy.foreground_priority);
    assert!(policy.critical_violation_bypass);
    assert!(!policy.suppress_mandatory_validators);
    assert!(!policy.require_continuous_llm);

    let depths = [
        AuditDepth::Level0PassiveObservation,
        AuditDepth::Level1MicroAudit,
        AuditDepth::Level2TargetedAudit,
        AuditDepth::Level3MilestoneAudit,
        AuditDepth::Level4ComprehensiveAudit,
    ];
    assert_eq!(depths.len(), 5);

    let triggers = [
        AuditTrigger::TimeBased,
        AuditTrigger::ChangeTriggered,
        AuditTrigger::RiskTriggered,
        AuditTrigger::MilestoneProgress,
        AuditTrigger::SpecificationChange,
        AuditTrigger::ArchitecturalDrift,
        AuditTrigger::RegressionTriggered,
        AuditTrigger::DependencyChange,
        AuditTrigger::StagnationBased,
        AuditTrigger::ReleaseReadiness,
        AuditTrigger::CoverageBased,
        AuditTrigger::BoundedRandomSampling,
        AuditTrigger::ExperienceDriven,
        AuditTrigger::Manual,
    ];
    assert_eq!(triggers.len(), 14);

    let states = [
        AuditExecutionState::Detected,
        AuditExecutionState::Scheduled,
        AuditExecutionState::Queued,
        AuditExecutionState::Running,
        AuditExecutionState::Verification,
        AuditExecutionState::Completed,
        AuditExecutionState::Deferred,
        AuditExecutionState::Cancelled,
        AuditExecutionState::Failed,
        AuditExecutionState::Inconclusive,
        AuditExecutionState::Superseded,
        AuditExecutionState::AwaitingReasoningBackend,
        AuditExecutionState::AwaitingAuthorization,
    ];
    assert_eq!(states.len(), 13);

    // Deterministic urgency calculation & missing factor safety
    let weights = AuditUrgencyWeights::default();
    let unknown = AuditUrgencyFactors::default().compute_urgency(&weights, false, false);
    assert!(unknown.has_unknown_factors);
    assert_eq!(unknown.score, 50.0);
    assert_eq!(unknown.selected_depth, AuditDepth::Level2TargetedAudit);

    // Critical violation bypasses low urgency score
    let low_factors = AuditUrgencyFactors {
        change_magnitude: Some(5.0),
        component_risk: Some(5.0),
        project_drift: Some(0.0),
        milestone_importance: Some(0.0),
        elapsed_active_time: Some(0.0),
    };
    let normal = low_factors.compute_urgency(&weights, false, false);
    assert_eq!(normal.selected_depth, AuditDepth::Level0PassiveObservation);
    let bypass = low_factors.compute_urgency(&weights, true, false);
    assert_eq!(bypass.selected_depth, AuditDepth::Level2TargetedAudit);
}
