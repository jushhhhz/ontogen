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
