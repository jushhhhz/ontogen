use std::fs;
use std::process::Command;

use ontogen_core::commands::{
    cmd_approve, cmd_doctor, cmd_evaluate, cmd_feedback, cmd_history,
    cmd_propose, cmd_rollback, cmd_status,
};
use ontogen_core::db::{
    backup_registry, check_schema_version_ro, migrate_if_needed, open_ro_registry,
    open_rw, open_rw_registry, restore_registry,
};
use ontogen_core::mechanical::{
    cmd_hook_stop, cmd_init, cmd_record_run, cmd_telemetry, cmd_verify_behavioral,
    cmd_verify_mechanical,
};
use ontogen_mcp::handle_rpc_line;
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

fn ontogen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ontogen")
}

#[test]
fn test_schema_v2_fresh_init_and_operation_id_idempotency() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let db = open_rw_registry(ws).unwrap();
    assert_eq!(check_schema_version_ro(&db).unwrap(), 2);

    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let r1 = cmd_feedback(&db, "code-verification", "antigravity", "Check null guards", Some("op-1")).unwrap();
    let r2 = cmd_feedback(&db, "code-verification", "antigravity", "Check null guards", Some("op-1")).unwrap();
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(r1["id"], r2["id"]);
    assert_eq!(r2["idempotent_replay"], json!(true));

    // Conflicting operation_id reuse for different kind must fail
    let cand_file1 = tmp.path().join("cand1.md");
    fs::write(&cand_file1, "1. Check null guards").unwrap();
    let err = cmd_propose(
        &db,
        ws,
        "code-verification",
        "baseline-v1",
        r1["id"].as_str().unwrap(),
        "diag",
        &cand_file1,
        &["*".into()],
        false,
        Some("op-1"),
    )
    .unwrap_err();
    assert!(err.to_string().contains("already used"));
}

#[test]
fn test_legacy_v1_to_v2_migration_backup_and_preservation() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let db_dir = ws.join(".ontogen");
    fs::create_dir_all(&db_dir).unwrap();
    let db_path = db_dir.join("registry.sqlite3");

    // Create a legacy 5-column v0/v1 database (user_version = 0)
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE events (
                sequence INTEGER PRIMARY KEY,
                id TEXT NOT NULL UNIQUE,
                kind TEXT NOT NULL,
                recorded_at TEXT NOT NULL,
                data TEXT NOT NULL
            );
            INSERT INTO events (id, kind, recorded_at, data) VALUES
                ('feedback-legacy1', 'feedback', '2026-12-10T00:00:00Z', '{\"workflow\":\"code-verification\",\"summary\":\"legacy\"}'),
                ('candidate-legacy1', 'candidate', '2026-12-10T00:01:00Z', '{\"workflow\":\"code-verification\",\"recipe\":\"1. Legacy rule\",\"applies_to\":[\"*\"]}'),
                ('evaluation-legacy1', 'evaluation', '2026-12-10T00:02:00Z', '{\"candidate\":\"candidate-legacy1\",\"passed\":true,\"candidate_failures\":0}'),
                ('approval-legacy1', 'approval', '2026-12-10T00:03:00Z', '{\"workflow\":\"code-verification\",\"to\":\"candidate-legacy1\"}');",
        )
        .unwrap();
    }

    let mig = migrate_if_needed(&db_path).unwrap().unwrap();
    assert_eq!(mig["migrated_to"], json!(2));
    assert!(db_dir.join("registry.sqlite3.pre-v2.bak").exists());

    // Repeated migration is a no-op
    assert!(migrate_if_needed(&db_path).unwrap().is_none());

    // Preserved events and active recipe
    let ro = open_ro_registry(ws).unwrap();
    assert_eq!(check_schema_version_ro(&ro).unwrap(), 2);
    let st = cmd_status(&ro, ws, "code-verification", false, None).unwrap();
    assert_eq!(st["active"], json!("candidate-legacy1"));
}

#[test]
fn test_reject_unsupported_future_schema_version() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let db_dir = ws.join(".ontogen");
    fs::create_dir_all(&db_dir).unwrap();
    let db_path = db_dir.join("registry.sqlite3");
    {
        let conn = open_rw(&db_path).unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
    }
    assert!(open_ro_registry(ws).is_err());
    assert!(open_rw_registry(ws).is_err());
}

#[test]
fn test_backup_restore_and_failure_taint_and_rollback() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    let db = open_rw_registry(ws).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let fb = cmd_feedback(&db, "code-verification", "antigravity", "Add tests", None).unwrap();
    let cand_file = tmp.path().join("cand.md");
    fs::write(&cand_file, "1. Add unit test").unwrap();
    let cand = cmd_propose(
        &db,
        ws,
        "code-verification",
        "baseline-v1",
        fb["id"].as_str().unwrap(),
        "Missing test",
        &cand_file,
        &["*".into()],
        false,
        None,
    )
    .unwrap();
    let rep = tmp.path().join("eval.json");
    fs::write(
        &rep,
        json!({
            "candidate": cand["id"],
            "baseline": "baseline-v1",
            "host": "antigravity",
            "setup": "test",
            "passed": true,
            "cases": [
                {"id": "c1", "criterion": "test passes", "evidence": "observed", "baseline_pass": false, "candidate_pass": true},
                {"id": "c2", "criterion": "test passes", "evidence": "observed", "baseline_pass": true, "candidate_pass": true},
                {"id": "c3", "criterion": "test passes", "evidence": "observed", "baseline_pass": false, "candidate_pass": true}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let eval = cmd_evaluate(&db, cand["id"].as_str().unwrap(), &rep, None).unwrap();
    let app = cmd_approve(&db, ws, cand["id"].as_str().unwrap(), eval["id"].as_str().unwrap(), true, None).unwrap();
    cmd_rollback(&db, ws, "code-verification", app["id"].as_str().unwrap(), "baseline-v1", "revert", true, None).unwrap();
    db.execute_batch("COMMIT").unwrap();
    drop(db);

    let bak = tmp.path().join("reg.bak");
    let bres = backup_registry(ws, &bak, true).unwrap();
    let sha = bres["sha256"].as_str().unwrap();
    let refusal = restore_registry(ws, &bak, Some(sha), false).unwrap_err();
    let receipt: serde_json::Value = serde_json::from_str(&refusal.to_string()).unwrap();
    assert_eq!(receipt["reason"], "registry_restore_disabled");
    assert_eq!(ontogen_core::db::file_sha256(&bak).unwrap(), sha);

    let ro = open_ro_registry(ws).unwrap();
    let hist = cmd_history(&ro, Some("code-verification"), 20).unwrap();
    assert!(hist.as_array().unwrap().len() >= 5);
    let doc = cmd_doctor(ws, "explicit", "antigravity").unwrap();
    assert_eq!(doc["schema_version"], json!(2));
}

#[test]
fn test_plugin_v040_mcp_app_and_telemetry_and_hook() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    cmd_init(ws, "rust-workspace", true).unwrap();

    // MCP stdio RPC roundtrip
    let init = handle_rpc_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], json!("ontogen-core"));

    let res_read = handle_rpc_line(r#"{"jsonrpc":"2.0","id":2,"method":"resources/read","params":{"uri":"ui://ontogen/review.html"}}"#).unwrap();
    assert!(res_read["result"]["contents"][0]["text"].as_str().unwrap().contains("html"));

    // Verify approve/rollback are NOT exposed as agent-callable tools without app-only visibility
    let tools = handle_rpc_line(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#).unwrap();
    let arr = tools["result"]["tools"].as_array().unwrap();
    for t in arr {
        let name = t["name"].as_str().unwrap();
        assert_ne!(name, "ontogen_approve");
        assert_ne!(name, "ontogen_rollback");
        if name == "ontogen_app_approve" || name == "ontogen_app_rollback" {
            assert_eq!(t["_meta"]["ui"]["visibility"], json!(["app"]));
        }
    }

    cmd_record_run(ws, "code-verification", None, &["src/lib.rs".into()], true, true, 42, "test").unwrap();
    let tel = cmd_telemetry(ws, Some("code-verification")).unwrap();
    assert_eq!(tel["recipes"][0]["total_runs"], json!(1));

    // Hook stop fail-open when enforce_verify_on_stop is unset
    let hook_out = cmd_hook_stop(&json!({"workspacePaths": [ws.display().to_string()]}).to_string());
    assert_eq!(hook_out, json!({}));
}

#[test]
fn test_unified_verify_dispatcher_contract() {
    let tmp = TempDir::new().unwrap();
    let ws = tmp.path();
    cmd_init(ws, "appsec-cwe", true).unwrap();

    // Default `ontogen verify` (Plugin v0.4.0 behavior)
    let out = Command::new(ontogen_bin())
        .args(["--workspace", ws.to_str().unwrap(), "verify", "--workflow", "security-verification"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["all_mechanical_passed"], json!(true));

    // Behavioral subcommand
    let beh = cmd_verify_behavioral(ws, "security-verification", None).unwrap();
    assert_eq!(beh["applicable"], json!(true));

    // Local subcommand must fail explicitly when model/sidecar missing (no silent fallback)
    let local_out = Command::new(ontogen_bin())
        .args(["--workspace", ws.to_str().unwrap(), "verify", "local", "--task", "check"])
        .output()
        .unwrap();
    assert!(!local_out.status.success());

    // Hybrid with mechanical failure (create forbidden secret in logs/audit.jsonl)
    fs::create_dir_all(ws.join("logs")).unwrap();
    fs::write(ws.join("logs").join("audit.jsonl"), "token=SUPER_SECRET\n").unwrap();
    let mech_fail = cmd_verify_mechanical(ws, "security-verification", None, false).unwrap();
    assert_eq!(mech_fail["all_mechanical_passed"], json!(false));

    let hyb_out = Command::new(ontogen_bin())
        .args(["--workspace", ws.to_str().unwrap(), "verify", "hybrid", "--workflow", "security-verification"])
        .output()
        .unwrap();
    assert_eq!(hyb_out.status.code(), Some(1));
    for mode in [None, Some("mechanical")] {
        let out = Command::new(ontogen_bin())
            .arg("--workspace").arg(ws).arg("verify").args(mode)
            .args(["--workflow", "security-verification"])
            .output().unwrap();
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["decision"], "failed");
        assert_eq!(out.status.code(), Some(1));
    }
    let hv: Value = serde_json::from_slice(&hyb_out.stdout).unwrap();
    assert_eq!(hv["overall_passed"], json!(false));
}
