use rusqlite::Connection;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ontogen"))
        .current_dir(root)
        .arg("--workspace")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}

fn ok(root: &Path, args: &[&str]) -> Value {
    let out = cli(root, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut state = BTreeMap::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            state.insert(path.clone(), vec![]);
            state.extend(files(&path));
        } else {
            state.insert(path.clone(), fs::read(path).unwrap());
        }
    }
    state
}

fn doctor(root: &Path, valid: bool) -> Value {
    let before = files(root);
    let out = cli(root, &["memory", "doctor"]);
    assert_eq!(before, files(root), "doctor changed workspace");
    assert_eq!(
        out.status.code(),
        Some(if valid { 0 } else { 2 }),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!String::from_utf8_lossy(&out.stdout).contains("PRIVATE"));
    if !valid {
        assert!(out.stdout.is_empty());
        return Value::Null;
    }
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["eligibility_enforced"], false);
    assert_eq!(report["repairs"], 0);
    report
}

#[test]
fn empty_and_legacy_origins_without_migration() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    assert_eq!(doctor(root, true)["stored"], 0);
    let dir = root.join(".ontogen");
    fs::create_dir(&dir).unwrap();
    Connection::open(dir.join("standalone.sqlite3")).unwrap().execute_batch(
        r#"PRAGMA user_version=1;
        CREATE TABLE memories(id TEXT PRIMARY KEY,workflow TEXT,source_correction_id TEXT,status TEXT,scope_globs_json TEXT);
        INSERT INTO memories VALUES
        ('m1','a','f1','active','["PRIVATE/*"]'),
        ('m2','a','f2','retired','["*"]'),
        ('m3','a','f3','active','["*"]'),
        ('m4','a','f4','active','["*"]'),
        ('m5','a','f5','active','["*"]'),
        ('m6','a','f1','active','invalid');"#).unwrap();
    assert_eq!(doctor(root, true)["origins"]["registry_missing"], 6);
    Connection::open(dir.join("registry.sqlite3"))
        .unwrap()
        .execute_batch(
            r#"PRAGMA user_version=1;
        CREATE TABLE events(id TEXT UNIQUE,kind TEXT,data TEXT);
        INSERT INTO events VALUES
        ('f1','feedback','{"workflow":"a","summary":"PRIVATE"}'),
        ('f2','feedback','{"workflow":"a"}'),
        ('f3','feedback','{"workflow":"b"}'),
        ('f4','candidate','{}'),
        ('f5','feedback','bad');"#,
        )
        .unwrap();
    let r = doctor(root, true);
    assert_eq!(r["standalone_schema"], 1);
    assert_eq!(r["registry_schema"], 1);
    assert_eq!(r["stored_active"], 5);
    assert_eq!(r["stored_retired"], 1);
    assert_eq!(r["memories"][0]["assessment"], "provenance_unverified");
    assert_eq!(r["memories"][1]["assessment"], "retired");
    for k in ["workflow_mismatch", "wrong_event_kind", "invalid_feedback"] {
        assert_eq!(r["origins"][k], 1);
    }
    assert_eq!(r["memories"][5]["issues"][0], "invalid_scope");
    assert_eq!(r["flagged"], 4);
    assert_eq!(r["assessments"]["would_withhold"], 4);
    assert_eq!(r["assessments"]["provenance_unverified"], 1);
}

#[test]
fn restored_registry_leaves_orphan_observable_without_repair() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let backup = root.join("t0.sqlite3");
    let path = backup.to_str().unwrap();
    ok(root, &["feedback", "--summary", "before"]);
    ok(root, &["backup", "--to", path]);
    let event = ok(root, &["feedback", "--summary", "PRIVATE"]);
    let memory = ok(
        root,
        &[
            "remember",
            event["id"].as_str().unwrap(),
            "--instruction",
            "PRIVATE",
        ],
    );
    assert_eq!(doctor(root, true)["origins"]["matching_legacy_origin"], 1);
    ok(root, &["restore", "--from", path]);
    let r = doctor(root, true);
    assert_eq!(r["origins"]["orphan_origin"], 1);
    assert_eq!(r["memories"][0]["assessment"], "would_withhold");
    assert_eq!(r["memories"][0]["memory_id"], memory["id"]);
    assert_eq!(
        ok(root, &["memory", "list"])["memories"][0]["status"],
        "active"
    );
}

#[test]
fn existing_conflict_and_retry_behavior_is_unchanged() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let event = ok(root, &["feedback", "--summary", "PRIVATE"]);
    let id = event["id"].as_str().unwrap();
    let remember = |scope: &str, fmt: &str, op: &str| {
        ok(
            root,
            &[
                "remember",
                id,
                "--instruction",
                "PRIVATE",
                "--decision-key",
                "export-format",
                "--decision-value",
                fmt,
                "--operation-id",
                op,
                "--applies-to",
                scope,
            ],
        )
    };
    let first = remember("team/*", "csv", "one");
    let second = remember("team/*", "json", "two");
    let stored = ok(root, &["memory", "list"]);
    assert_eq!(stored["count"], 2);
    assert_eq!(doctor(root, true)["stored_active"], 2);
    assert_eq!(stored, ok(root, &["memory", "list"]));
    // Capture the current stale replay. Replace this assertion when H.2C rejects it.
    let retry = remember("other/*", "csv", "one");
    assert_eq!(retry["id"], first["id"]);
    assert_eq!(retry["applies_to"], first["applies_to"]);
    assert_eq!(doctor(root, true)["stored"], 2);
    ok(
        root,
        &[
            "memory",
            "retire",
            second["id"].as_str().unwrap(),
            "--reason",
            "PRIVATE",
        ],
    );
    assert_eq!(doctor(root, true)["stored_retired"], 1);
}

#[test]
fn duplicate_legacy_operations_and_unreadable_stores() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let dir = root.join(".ontogen");
    fs::create_dir(&dir).unwrap();
    let db = dir.join("standalone.sqlite3");
    Connection::open(&db).unwrap().execute_batch(
        r#"CREATE TABLE memories(id TEXT,workflow TEXT,source_correction_id TEXT,status TEXT,scope_globs_json TEXT,operation_id TEXT);
        INSERT INTO memories VALUES ('m1','a','f1','active','["*"]','op'),('m2','a','f2','retired','["*"]','op');"#).unwrap();
    for row in doctor(root, true)["memories"].as_array().unwrap() {
        assert!(
            row["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == "duplicate_operation_id")
        );
    }
    Connection::open(&db)
        .unwrap()
        .execute_batch("PRAGMA user_version=99;")
        .unwrap();
    doctor(root, false);
    fs::write(&db, b"broken").unwrap();
    doctor(root, false);
}

#[test]
fn wal_and_sidecars_refused_without_creation_or_cleanup() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    ok(root, &["feedback", "--summary", "fixture"]);
    let path = root.join(".ontogen/registry.sqlite3");
    let db = Connection::open(path).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE sample(x);")
        .unwrap();
    doctor(root, false);
    drop(db);
    doctor(root, false);
}
