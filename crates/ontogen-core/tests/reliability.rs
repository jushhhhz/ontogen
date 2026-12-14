use ontogen_core::{db, mechanical::*};
use serde_json::json;
use std::fs;
use tempfile::tempdir;

#[test]
fn empty_is_unverified() {
    let d = tempdir().unwrap();
    let r = cmd_verify_mechanical(d.path(), "code-verification", None, true).unwrap();
    assert_eq!(r["all_mechanical_passed"], false);
    assert_eq!(r["decision"], "unverified");
    let db = db::open_ro_registry(d.path()).unwrap();
    let raw: String = db
        .query_row("SELECT data FROM events WHERE kind='receipt'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["decision"], "unverified");
    assert_eq!(v["caught_defect"], false);
}

#[test]
fn unreadable_and_missing_inputs() {
    let d = tempdir().unwrap();
    let q = json!({"forbid_regex":{"glob":"*.txt","pattern":"word","require_files":true}});
    assert_eq!(
        run_mechanical_check(d.path(), &q)["decision"],
        "inconclusive"
    );
    fs::write(d.path().join("a.txt"), b"word\xff").unwrap();
    let r = run_mechanical_check(d.path(), &q);
    assert_eq!(r["passed"], false);
    assert_eq!(r["checked"], 0);
    fs::write(d.path().join("b.txt"), "word").unwrap();
    assert_eq!(run_mechanical_check(d.path(), &q)["decision"], "failed");
}

#[test]
fn verbose_child() {
    let d = tempdir().unwrap();
    let q = json!({"command":["python","-c","import sys;print('a'*1048576);print('b'*1048576,file=sys.stderr)"],"timeout_secs":4});
    assert_eq!(run_mechanical_check(d.path(), &q)["passed"], true);
}

#[test]
fn migration_retry_preserves_both_generations() {
    let d = tempdir().unwrap();
    let path = d.path().join("registry.sqlite3");
    let old = d.path().join("registry.sqlite3.pre-v2.bak");
    fs::write(&old, b"older attempt").unwrap();
    let db = db::open_rw(&path).unwrap();
    db.execute_batch("CREATE TABLE events(sequence INTEGER PRIMARY KEY,id TEXT UNIQUE,kind TEXT,recorded_at TEXT,data TEXT); INSERT INTO events VALUES(1,'latest','feedback','today','{}'); PRAGMA user_version=1;").unwrap();
    drop(db);
    let result = db::migrate_if_needed(&path).unwrap().unwrap();
    let copy = db::open_ro(std::path::Path::new(
        result["backup_path"].as_str().unwrap(),
    ))
    .unwrap();
    assert_eq!(
        copy.query_row("SELECT id FROM events", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "latest"
    );
    assert_eq!(fs::read(old).unwrap(), b"older attempt");
    assert_eq!(db::check_schema_version_ro(&copy).unwrap(), 1);
}

#[test]
fn run_eval_drains_verbose_child_without_deadlock() {
    let d = tempdir().unwrap();
    let ws = d.path();
    let conn = db::open_rw_registry(ws).unwrap();
    let suite_path = ws.join("suite.json");
    fs::write(
        &suite_path,
        json!({
            "name": "verbose-suite",
            "cases": [
                {"id": "v1", "criterion": "verbose pass", "command": ["python", "-c", "import sys;print('a'*1048576);print('b'*1048576,file=sys.stderr)"]},
                {"id": "v2", "criterion": "verbose pass 2", "command": ["python", "-c", "print('ok')"]},
                {"id": "v3", "criterion": "verbose pass 3", "command": ["python", "-c", "print('ok')"]}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let cand_file = ws.join("cand.md");
    fs::write(&cand_file, "1. Keep verbose runners clean").unwrap();
    conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let fb = ontogen_core::commands::cmd_feedback(&conn, "code-verification", "antigravity", "verbose", None).unwrap();
    let cand = ontogen_core::commands::cmd_propose(
        &conn,
        ws,
        "code-verification",
        "baseline-v1",
        fb["id"].as_str().unwrap(),
        "diag",
        &cand_file,
        &["*".into()],
        false,
        None,
    )
    .unwrap();
    let suite = ontogen_core::commands::cmd_suite_register(&conn, "code-verification", &suite_path, None).unwrap();
    let res = ontogen_core::commands::cmd_run_eval(
        &conn,
        cand["id"].as_str().unwrap(),
        suite["id"].as_str().unwrap(),
        ws,
        ws,
        "antigravity",
        4,
        "verbose test",
        None,
    )
    .unwrap();
    conn.execute_batch("COMMIT").unwrap();
    assert_eq!(res["candidate_failures"], 0);
    assert_eq!(res["inconclusive_cases"], 0);
}

#[test]
fn active_json_roundtrip_preserves_checks_and_blocks_untrusted_commands() {
    let d_a = tempdir().unwrap();
    let d_b = tempdir().unwrap();
    let ws_a = d_a.path();
    let ws_b = d_b.path();

    cmd_init(ws_a, "appsec-cwe", true).unwrap();
    fs::create_dir_all(ws_a.join("logs")).unwrap();
    fs::write(ws_a.join("logs").join("audit.jsonl"), "token=SUPER_SECRET\n").unwrap();
    let res_a = cmd_verify_mechanical(ws_a, "security-verification", None, false).unwrap();
    assert_eq!(res_a["decision"], "failed");

    // Import ws_a's active.json into fresh ws_b
    let active_src = ws_a.join(".ontogen").join("active.json");
    {
        let db_b = db::open_rw_registry(ws_b).unwrap();
        db_b.execute_batch("BEGIN IMMEDIATE").unwrap();
        ontogen_core::commands::cmd_import_active(&db_b, ws_b, Some(&active_src), None).unwrap();
        db_b.execute_batch("COMMIT").unwrap();
    }
    fs::create_dir_all(ws_b.join("logs")).unwrap();
    fs::write(ws_b.join("logs").join("audit.jsonl"), "token=SUPER_SECRET\n").unwrap();
    let res_b = cmd_verify_mechanical(ws_b, "security-verification", None, false).unwrap();
    assert_eq!(res_b["decision"], "failed");

    // Untrusted imported command_ref must return inconclusive (never execute, never pass)
    let untrusted = json!({"id": "evil-cmd", "description": "untrusted", "kind": "command_ref", "sha256": "deadbeef"});
    let u_res = run_mechanical_check(ws_b, &untrusted);
    assert_eq!(u_res["decision"], "inconclusive");
    assert_eq!(u_res["passed"], false);
}

#[test]
fn python_preset_roundtrip_runs_once_and_never_retries_test_failure() {
    let source = tempdir().unwrap();
    let target = tempdir().unwrap();
    cmd_init(source.path(), "python-persistence", true).unwrap();
    let ws = target.path();
    let file = source.path().join(".ontogen/active.json");
    {
        let conn = db::open_rw_registry(ws).unwrap();
        ontogen_core::commands::cmd_import_active(&conn, ws, Some(&file), None).unwrap();
    }
    fs::create_dir(ws.join("tests")).unwrap();
    let test = ws.join("tests/test_launch.py");
    fs::write(&test, "import unittest\nclass T(unittest.TestCase):\n def test_success(self): pass\n").unwrap();
    let good = cmd_verify_mechanical(ws, "code-verification", None, false).unwrap();
    assert_eq!(good["decision"], "passed", "{good}");
    fs::write(&test, "import unittest\nclass T(unittest.TestCase):\n def test_failure(self):\n  with open('runs','a') as f: f.write('x')\n  self.fail()\n").unwrap();
    let bad = cmd_verify_mechanical(ws, "code-verification", None, false).unwrap();
    assert_eq!(bad["decision"], "failed", "{bad}");
    assert_eq!(fs::read_to_string(ws.join("runs")).unwrap(), "x");
}
