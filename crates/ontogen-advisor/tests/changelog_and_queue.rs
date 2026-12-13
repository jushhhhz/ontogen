use std::fs;
use std::process::Command;

use ontogen_advisor::audit::{
    AuditDepth, AuditExecutionState, AuditQueueEntry, AuditRequest, AuditSchedulingPolicy,
    AuditTrigger, AuditUrgencyFactors, AuditUrgencyWeights,
};
use ontogen_advisor::changelog::{
    ChangeCategory, ChangeEvent, ChangeSignificance, append_journal_event, compute_change_id,
    read_journal_events, reconcile_changelog, sanitize_affected_files,
};
use ontogen_advisor::queue::{
    dispatch_next_audit, enqueue_audit, is_paused, read_audit_history, read_queue, run_hook_stop,
    set_paused,
};
use tempfile::TempDir;

#[test]
fn test_journal_append_idempotency_and_secret_exclusion() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    let sanitized = sanitize_affected_files(&[
        "src/lib.rs".to_string(),
        ".env".to_string(),
        "CHANGELOG.md".to_string(),
        ".advisor/checkpoint.json".to_string(),
        "secrets/key.pem".to_string(),
    ]);
    assert_eq!(sanitized, vec!["src/lib.rs"]);

    let ev = ChangeEvent {
        schema_version: "1.0".to_string(),
        change_id: compute_change_id("abc123", &sanitized, "Add lib"),
        timestamp: "2026-12-13T00:00:00Z".to_string(),
        checkpoint_id: "chk-1".to_string(),
        source_revision: "abc123".to_string(),
        affected_files: sanitized,
        category: ChangeCategory::Added,
        significance: ChangeSignificance::Minor,
        summary: "Add lib".to_string(),
        reverted: false,
        verification_status: "passed".to_string(),
    };

    assert!(append_journal_event(root, ev.clone()).unwrap());
    assert!(!append_journal_event(root, ev).unwrap());
    assert_eq!(read_journal_events(root).unwrap().len(), 1);
}

#[test]
fn test_changelog_reconcile_preserves_manual_edits_and_is_idempotent() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    fs::write(
        root.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n### Fixed\n- Manual entry preserved\n\n## [0.1.0] - 2026-12-11\n- Released item\n",
    )
    .unwrap();

    let ev_active = ChangeEvent {
        schema_version: "1.0".to_string(),
        change_id: "chg-active1".to_string(),
        timestamp: "2026-12-13T00:00:00Z".to_string(),
        checkpoint_id: "chk-1".to_string(),
        source_revision: "abc123".to_string(),
        affected_files: vec!["src/main.rs".to_string()],
        category: ChangeCategory::Added,
        significance: ChangeSignificance::Minor,
        summary: "Active feature".to_string(),
        reverted: false,
        verification_status: "passed".to_string(),
    };
    let ev_reverted = ChangeEvent {
        schema_version: "1.0".to_string(),
        change_id: "chg-rev1".to_string(),
        timestamp: "2026-12-13T00:01:00Z".to_string(),
        checkpoint_id: "chk-2".to_string(),
        source_revision: "abc124".to_string(),
        affected_files: vec!["src/old.rs".to_string()],
        category: ChangeCategory::Added,
        significance: ChangeSignificance::Minor,
        summary: "Reverted feature".to_string(),
        reverted: true,
        verification_status: "skipped".to_string(),
    };

    append_journal_event(root, ev_active).unwrap();
    append_journal_event(root, ev_reverted).unwrap();

    let r1 = reconcile_changelog(root).unwrap();
    assert!(r1.changed);
    assert_eq!(r1.active_events, 1);
    assert_eq!(r1.reverted_events, 1);

    let text = fs::read_to_string(root.join("CHANGELOG.md")).unwrap();
    assert!(text.contains("- Manual entry preserved"));
    assert!(text.contains("- Released item"));
    assert!(text.contains("Active feature (`chg-active1`)"));
    assert!(!text.contains("Reverted feature"));

    let r2 = reconcile_changelog(root).unwrap();
    assert!(!r2.changed);
}

#[test]
fn test_audit_queue_dedup_stale_invalidation_and_pause_resume() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    assert!(!is_paused(root).unwrap());
    set_paused(root, true).unwrap();
    assert!(is_paused(root).unwrap());
    set_paused(root, false).unwrap();
    assert!(!is_paused(root).unwrap());

    let urgency = AuditUrgencyFactors::default()
        .compute_urgency(&AuditUrgencyWeights::default(), false, false);
    let e1 = AuditQueueEntry {
        audit_id: "aud-1".to_string(),
        state: AuditExecutionState::Queued,
        request: AuditRequest {
            trigger: AuditTrigger::ChangeTriggered,
            depth: AuditDepth::Level1MicroAudit,
            bypass_delay: false,
            rationale: "Change".to_string(),
            scope: vec!["src".to_string()],
        },
        urgency: urgency.clone(),
        source_revision: "rev1".to_string(),
    };
    assert!(enqueue_audit(root, e1.clone()).unwrap());
    assert!(!enqueue_audit(root, e1).unwrap());

    let e2 = AuditQueueEntry {
        audit_id: "aud-2".to_string(),
        state: AuditExecutionState::Queued,
        request: AuditRequest {
            trigger: AuditTrigger::ChangeTriggered,
            depth: AuditDepth::Level1MicroAudit,
            bypass_delay: false,
            rationale: "New rev".to_string(),
            scope: vec!["src".to_string()],
        },
        urgency,
        source_revision: "rev2".to_string(),
    };
    assert!(enqueue_audit(root, e2).unwrap());

    let q = read_queue(root).unwrap();
    assert_eq!(q.len(), 2);
    assert_eq!(q[0].state, AuditExecutionState::Superseded);
    assert_eq!(q[1].state, AuditExecutionState::Queued);
}

#[test]
fn test_hook_stop_non_recursive_and_records_meaningful_change() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    Command::new("git").arg("init").current_dir(root).output().unwrap();
    fs::write(root.join("CHANGELOG.md"), "# Changelog\n").unwrap();

    // Only CHANGELOG.md changed -> ignored
    let res1 = run_hook_stop(root).unwrap();
    assert_eq!(res1["journal_recorded"], false);
    assert_eq!(res1["audit_enqueued"], false);

    // Meaningful source file changed -> recorded & audit enqueued
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    let res2 = run_hook_stop(root).unwrap();
    assert_eq!(res2["journal_recorded"], true);
    assert_eq!(res2["audit_enqueued"], true);
}

#[test]
fn test_dispatch_debounce_bypass_stale_invalidation_and_history() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let policy = AuditSchedulingPolicy::default();
    let urgency = AuditUrgencyFactors::default()
        .compute_urgency(&AuditUrgencyWeights::default(), false, false);

    let e1 = AuditQueueEntry {
        audit_id: "aud-d1".to_string(),
        state: AuditExecutionState::Queued,
        request: AuditRequest {
            trigger: AuditTrigger::ChangeTriggered,
            depth: AuditDepth::Level1MicroAudit,
            bypass_delay: false,
            rationale: "First".to_string(),
            scope: vec!["src".to_string()],
        },
        urgency: urgency.clone(),
        source_revision: "rev1".to_string(),
    };
    enqueue_audit(root, e1).unwrap();

    // Dispatches at t=100
    let r1 = dispatch_next_audit(root, "rev1", 100, &policy).unwrap();
    assert!(r1.is_some());

    // Enqueue second at rev1; blocked within 30s debounce at t=110
    let e2 = AuditQueueEntry {
        audit_id: "aud-d2".to_string(),
        state: AuditExecutionState::Queued,
        request: AuditRequest {
            trigger: AuditTrigger::TimeBased,
            depth: AuditDepth::Level1MicroAudit,
            bypass_delay: false,
            rationale: "Second".to_string(),
            scope: vec!["src2".to_string()],
        },
        urgency: urgency.clone(),
        source_revision: "rev1".to_string(),
    };
    enqueue_audit(root, e2).unwrap();
    assert!(dispatch_next_audit(root, "rev1", 110, &policy).unwrap().is_none());

    // Critical bypass dispatches immediately at t=115
    let e_crit = AuditQueueEntry {
        audit_id: "aud-crit".to_string(),
        state: AuditExecutionState::Queued,
        request: AuditRequest {
            trigger: AuditTrigger::RiskTriggered,
            depth: AuditDepth::Level2TargetedAudit,
            bypass_delay: true,
            rationale: "Critical".to_string(),
            scope: vec!["auth".to_string()],
        },
        urgency,
        source_revision: "rev1".to_string(),
    };
    enqueue_audit(root, e_crit).unwrap();
    let r_crit = dispatch_next_audit(root, "rev1", 115, &policy).unwrap().unwrap();
    assert!(r_crit.bypassed_delay);
    assert_eq!(r_crit.audit_id, "aud-crit");

    // Remaining rev1 entry is marked Superseded when dispatched at rev2
    assert!(dispatch_next_audit(root, "rev2", 200, &policy).unwrap().is_none());
    let q = read_queue(root).unwrap();
    assert_eq!(q[1].state, AuditExecutionState::Superseded);
    assert_eq!(read_audit_history(root).unwrap().len(), 2);
}
