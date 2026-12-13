use std::fs;

use ontogen_advisor::audit::AuditDepth;
use ontogen_advisor::findings::{EvidenceState, Finding, FindingStatus, Priority};
use ontogen_advisor::governance::{
    AdvisorConfig, ExceptionRecord, apply_exceptions, detect_spec_conflicts, is_exception_valid,
};
use ontogen_advisor::specs::{SpecAuthority, SpecEntry, SpecificationIndex};
use ontogen_advisor::{AssessOptions, assess_workspace};
use tempfile::TempDir;

#[test]
fn test_adv5_external_vault_spec_discovery() {
    let ws = TempDir::new().unwrap();
    let vault = TempDir::new().unwrap();

    fs::write(vault.path().join("PRD.md"), "# PRD\nstatus: approved\n").unwrap();
    fs::write(vault.path().join("TRD.md"), "# TRD\nstatus: approved\n").unwrap();
    fs::write(vault.path().join("SDD.md"), "# SDD\nstatus: approved\n").unwrap();
    fs::write(vault.path().join("ROADMAP.md"), "- [ ] ADV-5 In Progress\n").unwrap();

    fs::create_dir_all(ws.path().join(".advisor")).unwrap();
    let cfg = AdvisorConfig {
        external_spec_roots: vec![vault.path().to_path_buf()],
        ..AdvisorConfig::default()
    };
    fs::write(
        ws.path().join(".advisor/config.json"),
        serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .unwrap();

    let bundle = assess_workspace(
        ws.path(),
        &AssessOptions {
            depth: AuditDepth::Level2TargetedAudit,
            write_checkpoint: false,
            quick: false,
        },
    )
    .unwrap();

    assert!(bundle.pim.has_prd);
    assert!(bundle.pim.has_trd);
    assert!(bundle.pim.has_sdd);
    assert!(bundle.pim.has_roadmap);
    assert!(bundle.spec_conflicts.is_empty());
}

#[test]
fn test_adv5_prefixed_obsidian_spec_filenames_discovered() {
    let ws = TempDir::new().unwrap();
    let vault = TempDir::new().unwrap();

    fs::write(vault.path().join("Advisor PRD.md"), "# PRD\nstatus: approved\n").unwrap();
    fs::write(vault.path().join("Advisor TRD.md"), "# TRD\nstatus: approved\n").unwrap();
    fs::write(vault.path().join("Advisor SDD.md"), "# SDD\nstatus: approved\n").unwrap();
    fs::write(vault.path().join("Advisor Implementation Roadmap.md"), "- [x] ADV-0\n").unwrap();

    fs::create_dir_all(ws.path().join(".advisor")).unwrap();
    let cfg = AdvisorConfig {
        external_spec_roots: vec![vault.path().to_path_buf()],
        ..AdvisorConfig::default()
    };
    fs::write(
        ws.path().join(".advisor/config.json"),
        serde_json::to_string_pretty(&cfg).unwrap(),
    )
    .unwrap();

    let bundle = assess_workspace(
        ws.path(),
        &AssessOptions {
            depth: AuditDepth::Level2TargetedAudit,
            write_checkpoint: false,
            quick: false,
        },
    )
    .unwrap();

    assert!(bundle.pim.has_prd);
    assert!(bundle.pim.has_trd);
    assert!(bundle.pim.has_sdd);
    assert!(bundle.pim.has_roadmap);
}

#[test]
fn test_adv5_spec_conflict_detection_ignores_superseded_and_flags_duplicate_approved() {
    let idx = SpecificationIndex {
        schema_version: "1.0".to_string(),
        entries: vec![
            SpecEntry {
                id: "s1".to_string(),
                path: "docs/PRD-v1.md".to_string(),
                kind: "prd".to_string(),
                authority: SpecAuthority::Approved,
                content_hash: "h1".to_string(),
                line_count: 10,
            },
            SpecEntry {
                id: "s2".to_string(),
                path: "docs/PRD-v2.md".to_string(),
                kind: "prd".to_string(),
                authority: SpecAuthority::Approved,
                content_hash: "h2".to_string(),
                line_count: 12,
            },
            SpecEntry {
                id: "s3".to_string(),
                path: "docs/PRD-old.md".to_string(),
                kind: "prd".to_string(),
                authority: SpecAuthority::Superseded,
                content_hash: "h3".to_string(),
                line_count: 8,
            },
        ],
    };

    let conflicts = detect_spec_conflicts(&idx);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].kind, "prd");
}

#[test]
fn test_adv5_controlled_exceptions_active_expired_and_adr003_protection() {
    let active = ExceptionRecord {
        exception_id: "exc-1".to_string(),
        requirement_id: "ADV-VG-009".to_string(),
        category: "testing".to_string(),
        rationale: "Temporary prototype".to_string(),
        approved_by: "user".to_string(),
        expires_at_epoch_secs: 2000,
        mitigation: "Add tests in ADV-6".to_string(),
    };
    let expired = ExceptionRecord {
        exception_id: "exc-2".to_string(),
        requirement_id: "ADV-VG-005".to_string(),
        category: "architecture".to_string(),
        rationale: "Old".to_string(),
        approved_by: "user".to_string(),
        expires_at_epoch_secs: 500,
        mitigation: "None".to_string(),
    };
    let adr003_waiver = ExceptionRecord {
        exception_id: "exc-3".to_string(),
        requirement_id: "ADR-003".to_string(),
        category: "security".to_string(),
        rationale: "Attempted bypass".to_string(),
        approved_by: "agent".to_string(),
        expires_at_epoch_secs: 99999,
        mitigation: "None".to_string(),
    };

    assert!(is_exception_valid(&active, 1000));
    assert!(!is_exception_valid(&expired, 1000));
    assert!(!is_exception_valid(&adr003_waiver, 1000));

    let findings = vec![Finding {
        finding_id: "f1".to_string(),
        category: "testing".to_string(),
        title: "Missing tests".to_string(),
        description: "No tests".to_string(),
        priority: Priority::P2,
        evidence_state: EvidenceState::SupportedObservation,
        status: FindingStatus::Open,
        affected_locations: vec![],
        recommended_approach: "Add tests".to_string(),
    }];

    let (remaining, suppressed, expired_ids) =
        apply_exceptions(findings, &[active, expired, adr003_waiver], 1000);
    assert_eq!(remaining.len(), 0);
    assert_eq!(suppressed, 1);
    assert_eq!(expired_ids, vec!["exc-2", "exc-3"]);
}
