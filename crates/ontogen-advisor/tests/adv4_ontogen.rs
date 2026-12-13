use std::fs;

use ontogen_advisor::ontogen_bridge::{
    get_active_recipes, propose_qualified_experience, run_ontogen_verification,
};
use ontogen_core::db::open_ro_registry;
use ontogen_core::mechanical::cmd_init;
use ontogen_core::recipe::active_recipe_info;
use tempfile::TempDir;

#[test]
fn test_advisor_verify_failure_exit_code() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    cmd_init(root, "appsec-cwe", true).unwrap();
    fs::create_dir(root.join("logs")).unwrap();
    fs::write(root.join("logs/audit.jsonl"), "SUPER_SECRET").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_ontogen-advisor"))
        .args(["verify", "--workspace"]).arg(root)
        .args(["--workflow", "security-verification"])
        .output().unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["decision"], "failed");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn test_adv4_graceful_degradation_without_ontogen() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    let receipt = run_ontogen_verification(root, "code-change", None, true);
    assert!(!receipt.available);
    assert_eq!(receipt.decision, "unavailable");
    assert!(!receipt.receipt_recorded);
    assert!(!root.join(".ontogen").exists());

    let active = get_active_recipes(root, "code-change");
    assert_eq!(active["available"], false);
}

#[test]
fn test_adv4_verification_receipt_and_qualified_proposal_without_auto_approval() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();

    cmd_init(root, "rust-workspace", true).unwrap();

    let receipt = run_ontogen_verification(root, "code-change", None, true);
    assert!(receipt.available);
    assert!(receipt.receipt_recorded);

    let db = open_ro_registry(root).unwrap();
    let before_active = active_recipe_info(&db, root, "code-change").unwrap().active_id;
    drop(db);

    let recipe_path = root.join("candidate_recipe.md");
    fs::write(
        &recipe_path,
        "# Candidate Recipe\n- Run `cargo test --workspace` with 0 warnings.\n- Verify ADR-003 boundary.\n",
    )
    .unwrap();

    let res = propose_qualified_experience(
        root,
        "code-change",
        "Recurring warning in workspace build",
        "Enforce 0-warning cargo test check",
        &recipe_path,
        &["crates/**".to_string()],
        Some("adv4-test-op"),
    )
    .unwrap();

    assert_eq!(res["auto_approved"], false);
    assert_eq!(res["approval_required_by"], "user");
    assert!(res["candidate"]["id"].as_str().is_some());

    // ADR-003: active recipe must NOT change without explicit user approval
    let db2 = open_ro_registry(root).unwrap();
    let after_active = active_recipe_info(&db2, root, "code-change").unwrap().active_id;
    assert_eq!(before_active, after_active);
}
