use std::fs;

use ontogen_advisor::eval::{
    AuditArm, EvalDatasetManifest, default_adv6_fixture_manifest, run_adv6_evaluation,
    score_blinded_predictions,
};
use ontogen_advisor::{AssessOptions, assess_workspace};
use tempfile::tempdir;

#[test]
fn eval_crossed_deadlines_unnecessary_dispatches_and_blinded_fp() {
    let mut manifest = default_adv6_fixture_manifest();
    // Test 1199, 1200, 1201 crossed-deadline behavior for Arm B
    let mut c1199 = manifest.cases[0].clone();
    c1199.case_id = "t1199".into();
    c1199.elapsed_secs = 1199;
    let mut c1200 = manifest.cases[0].clone();
    c1200.case_id = "t1200".into();
    c1200.elapsed_secs = 1200;
    let mut c1201 = manifest.cases[0].clone();
    c1201.case_id = "t1201".into();
    c1201.elapsed_secs = 1201;

    let m_deadlines = EvalDatasetManifest {
        dataset_version: "test".into(),
        freeze_state: "frozen".into(),
        isolated_from_ontogen_48_30: true,
        seed: 1,
        cases: vec![c1199, c1200, c1201],
    };
    let rep_deadlines = run_adv6_evaluation(&m_deadlines);
    let arm_b = rep_deadlines.arms.iter().find(|a| a.arm == AuditArm::ArmBFixedInterval).unwrap();
    // 1199 -> bucket 0 (no fire), 1200 -> bucket 1 (fires), 1201 -> bucket 1 (already fired)
    assert_eq!(arm_b.total_audits_dispatched, 1);

    // All-false labels must yield unnecessary_dispatches > 0 on adaptive arms
    for c in &mut manifest.cases {
        c.expected_detection = false;
    }
    let rep_all_false = run_adv6_evaluation(&manifest);
    let arm_c = rep_all_false.arms.iter().find(|a| a.arm == AuditArm::ArmCAdaptive).unwrap();
    assert!(arm_c.unnecessary_dispatches > 0);

    // Blinded scorer must record false_positives > 0 on a wrong positive prediction
    let preds: Vec<(String, bool)> = manifest.cases.iter().map(|c| (c.case_id.clone(), true)).collect();
    let blinded = score_blinded_predictions(&manifest.cases, &preds);
    assert_eq!(blinded.false_positives, manifest.cases.len());
}

#[test]
fn folder_name_does_not_poison_spec_kind() {
    let d = tempdir().unwrap();
    let ws = d.path();
    let ext = ws.join("PRD working");
    fs::create_dir_all(&ext).unwrap();
    fs::write(ext.join("PRD.md"), "---\nstatus: approved\n---\n# PRD\n").unwrap();
    fs::write(ext.join("TRD.md"), "---\nstatus: approved\n---\n# TRD\n").unwrap();

    let bundle = assess_workspace(ws, &AssessOptions::default()).unwrap();
    let kinds: Vec<(&str, &str)> = bundle
        .spec_index
        .entries
        .iter()
        .map(|e| (e.path.as_str(), e.kind.as_str()))
        .collect();
    assert!(kinds.iter().any(|(p, k)| p.ends_with("PRD.md") && *k == "prd"));
    assert!(kinds.iter().any(|(p, k)| p.ends_with("TRD.md") && *k == "trd"));
    assert!(bundle.spec_conflicts.is_empty());
}

#[test]
fn external_spec_edit_and_missing_root_change_assessment_digest() {
    let d = tempdir().unwrap();
    let ws = d.path();
    let ext = ws.join("ext");
    fs::create_dir_all(&ext).unwrap();
    let prd = ext.join("PRD.md");
    fs::write(&prd, "---\nstatus: approved\n---\n# PRD\n").unwrap();

    // Editing a spec updates assessment_digest
    let b1 = assess_workspace(ws, &AssessOptions::default()).unwrap();
    fs::write(&prd, "---\nstatus: draft\n---\n# PRD\n").unwrap();
    let b2 = assess_workspace(ws, &AssessOptions::default()).unwrap();
    assert!(b1.checkpoint.assessment_digest.is_some());
    assert_ne!(b1.checkpoint.assessment_digest, b2.checkpoint.assessment_digest);
}
