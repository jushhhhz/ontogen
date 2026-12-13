use ontogen_advisor::eval::{AuditArm, default_adv6_fixture_manifest, run_adv6_evaluation};

#[test]
fn test_adv6_dataset_isolation_and_arm_a_to_d_comparison() {
    let manifest = default_adv6_fixture_manifest();
    assert!(manifest.isolated_from_ontogen_48_30);
    assert_eq!(manifest.cases.len(), 8);

    let report = run_adv6_evaluation(&manifest);
    assert!(report.isolated_from_ontogen_48_30);
    assert_eq!(report.arms.len(), 4);

    let arm_a = report.arms.iter().find(|a| a.arm == AuditArm::ArmAManualOnly).unwrap();
    let arm_c = report.arms.iter().find(|a| a.arm == AuditArm::ArmCAdaptive).unwrap();
    let arm_d = report.arms.iter().find(|a| a.arm == AuditArm::ArmDAdaptiveWithRecipes).unwrap();

    assert_eq!(arm_a.total_audits_dispatched, 0);
    assert!(arm_c.recall > arm_a.recall);
    assert!(arm_c.critical_bypass_hits >= 1);
    assert!(arm_d.recall >= arm_c.recall);
    assert_eq!(arm_d.coverage_mode, "deterministic_harness_only");
}

#[test]
fn test_adv6_reproducible_determinism() {
    let manifest = default_adv6_fixture_manifest();
    let r1 = serde_json::to_string(&run_adv6_evaluation(&manifest)).unwrap();
    let r2 = serde_json::to_string(&run_adv6_evaluation(&manifest)).unwrap();
    assert_eq!(r1, r2);
}
