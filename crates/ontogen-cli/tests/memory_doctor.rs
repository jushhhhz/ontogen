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

fn assert_restore_refused(root: &Path, from: &Path, digest: Option<&str>, skip: bool) {
    let expected = serde_json::json!({
        "version":1,"product":"registry_only","status":"refused",
        "reason":"registry_restore_disabled","effect":"none","memory_recovered":false,
        "exclusions":["standalone","memories","runs","artifacts","recipes","models"]
    });
    let mut args = vec!["restore", "--from", from.to_str().unwrap()];
    if let Some(pin) = digest {
        args.extend(["--sha256", pin]);
    }
    if skip {
        args.push("--no-safety-backup");
    }
    let before = files(root);
    let out = cli(root, &args);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        expected
    );
    assert!(before == files(root), "CLI changed destination");
    let err = ontogen_core::db::restore_registry(root, from, digest, skip).unwrap_err();
    assert_eq!(
        serde_json::from_str::<Value>(&err.to_string()).unwrap(),
        expected
    );
    assert!(before == files(root), "core changed destination");
}

#[test]
fn mem016_preserves_feedback_memory_and_selection() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let backup_dir = TempDir::new().unwrap();
    let backup = backup_dir.path().join("PRIVATE.sqlite3");
    ok(root, &["feedback", "--summary", "before"]);
    let receipt = ok(root, &["backup", "--to", backup.to_str().unwrap()]);
    let digest = receipt["sha256"].as_str().unwrap();
    assert_eq!(ontogen_core::db::file_sha256(&backup).unwrap(), digest);
    let source = files(backup_dir.path());
    let id = seed(root, "PRIVATE", "*", Some("csv"));
    let args = ["--output-target", "alpha/file"];
    let before = shadow(root, &args);
    assert_eq!(before["current"]["delivered"][0]["memory_id"], id);
    for pin in [None, Some(digest), Some("PRIVATE-invalid")] {
        for skip in [false, true] {
            assert_restore_refused(root, &backup, pin, skip);
        }
    }
    assert_eq!(shadow(root, &args), before);
    assert_eq!(doctor(root, true)["origins"]["matching_legacy_origin"], 1);
    assert_eq!(
        ok(root, &["memory", "list"])["memories"][0]["status"],
        "active"
    );
    ok(root, &["memory", "retire", &id]);
    assert_restore_refused(root, &backup, Some(digest), true);
    assert_eq!(doctor(root, true)["stored_active"], 0);
    assert!(source == files(backup_dir.path()));
}

#[test]
fn mem016_refuses_empty_unknown_and_standalone_destinations() {
    let src = TempDir::new().unwrap();
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    seed(src.path(), "PRIVATE", "*", Some("csv"));
    let backup = src.path().join("PRIVATE.sqlite3");
    let receipt = ok(src.path(), &["backup", "--to", backup.to_str().unwrap()]);
    let digest = receipt["sha256"].as_str().unwrap();
    let before = files(src.path());
    assert_restore_refused(root, &backup, Some(digest), false);
    assert_restore_refused(root, &backup, Some(digest), true);
    let dir = root.join(".ontogen");
    fs::create_dir(&dir).unwrap();
    assert_restore_refused(root, &backup, None, false);
    fs::copy(
        src.path().join(".ontogen/standalone.sqlite3"),
        dir.join("standalone.sqlite3"),
    )
    .unwrap();
    assert_restore_refused(root, &backup, Some(digest), true);
    fs::write(dir.join("registry.sqlite3-wal"), b"PRIVATE").unwrap();
    fs::write(dir.join("unknown"), b"PRIVATE").unwrap();
    assert_restore_refused(root, &root.join("missing"), None, true);
    assert!(before == files(src.path()));
}

#[test]
fn mem016_refuses_before_workspace_resolution() {
    let tmp = TempDir::new().unwrap();
    let missing = tmp.path().join("PRIVATE");
    let out = Command::new(env!("CARGO_BIN_EXE_ontogen"))
        .current_dir(tmp.path())
        .arg("--workspace")
        .arg(&missing)
        .args(["restore", "--from", "PRIVATE"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stderr.is_empty());
    let r: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r["reason"], "registry_restore_disabled");
    assert!(!missing.exists());
    let nested = tmp.path().join("nested");
    fs::create_dir(&nested).unwrap();
    ok(tmp.path(), &["feedback", "--summary", "PRIVATE"]);
    let before = files(tmp.path());
    let implicit = Command::new(env!("CARGO_BIN_EXE_ontogen"))
        .current_dir(nested)
        .args(["restore", "--from", "PRIVATE"])
        .output()
        .unwrap();
    assert_eq!(implicit.status.code(), Some(2));
    assert_eq!(implicit.stdout, out.stdout);
    assert!(implicit.stderr.is_empty());
    assert!(before == files(tmp.path()));
}

#[test]
fn legacy_orphan_remains_observable_without_repair() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let id = seed(root, "PRIVATE", "*", Some("csv"));
    orphan(root, &id);
    let r = doctor(root, true);
    assert_eq!(r["origins"]["orphan_origin"], 1);
    assert_eq!(r["memories"][0]["assessment"], "would_withhold");
    assert_eq!(r["memories"][0]["memory_id"], id);
    assert_eq!(
        ok(root, &["memory", "list"])["memories"][0]["status"],
        "active"
    );
    let s = shadow(root, &["--output-target", "alpha/file"]);
    assert_eq!(s["current"]["delivered"][0]["memory_id"], id);
    assert_eq!(s["strict"]["delivered"], serde_json::json!([]));
}

#[test]
fn existing_conflict_survives_changed_retry() {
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
    assert_eq!(remember("team/*", "csv", "one")["id"], first["id"]);
    reject(
        root,
        &[
            "remember",
            id,
            "--instruction",
            "PRIVATE",
            "--decision-key",
            "export-format",
            "--decision-value",
            "csv",
            "--operation-id",
            "one",
            "--applies-to",
            "other/*",
        ],
        "operation_mismatch",
    );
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

fn reject(root: &Path, args: &[&str], reason: &str) {
    let before = files(root);
    let out = cli(root, args);
    assert_eq!(before, files(root), "rejected write changed workspace");
    assert_eq!(out.status.code(), Some(2));
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains(reason), "{error}");
}

#[test]
fn rejection_never_initializes_or_upgrades() {
    let t = TempDir::new().unwrap();
    let r = t.path();
    reject(r, &["memory", "retire", "missing"], "Unknown memory");
    let e = ok(r, &["feedback", "--summary", "fixture"]);
    let id = e["id"].as_str().unwrap();
    reject(
        r,
        &["remember", "missing", "--instruction", "abc"],
        "Unknown feedback",
    );
    reject(
        r,
        &[
            "remember",
            id,
            "--instruction",
            "abc",
            "--workflow",
            "other",
        ],
        "workflow_mismatch",
    );
    reject(
        r,
        &[
            "remember",
            id,
            "--instruction",
            "abc",
            "--applies-to",
            "../bad",
        ],
        "invalid_scope",
    );
    let path = r.join(".ontogen/standalone.sqlite3");
    assert!(!path.exists());
    let mem = ok(
        r,
        &[
            "remember",
            id,
            "--instruction",
            "abc",
            "--operation-id",
            "legacy",
        ],
    );
    Connection::open(path)
        .unwrap()
        .execute_batch("DROP TABLE memory_decisions; PRAGMA user_version=1;")
        .unwrap();
    reject(
        r,
        &[
            "remember",
            id,
            "--instruction",
            "abc",
            "--operation-id",
            "legacy",
            "--decision-key",
            "export-format",
            "--decision-value",
            "csv",
        ],
        "replay_unverifiable",
    );
    reject(
        r,
        &["remember", id, "--instruction", "new"],
        "migration_required",
    );
    reject(
        r,
        &["memory", "retire", mem["id"].as_str().unwrap()],
        "migration_required",
    );
    assert_eq!(doctor(r, true)["standalone_schema"], 1);
}

#[test]
fn compare_full_request_and_preserve_retirement() {
    let t = TempDir::new().unwrap();
    let r = t.path();
    let e = ok(r, &["feedback", "--summary", "fixture"]);
    let other = ok(r, &["feedback", "--summary", "another"]);
    let args = [
        "remember",
        e["id"].as_str().unwrap(),
        "--instruction",
        "abc",
        "--family",
        "fam",
        "--operation-id",
        "identity",
        "--decision-key",
        "export-format",
        "--decision-value",
        "csv",
        "--applies-to",
        "a/*",
        "b/*",
    ];
    let first = ok(r, &args);
    let id = first["id"].as_str().unwrap();
    for (i, text) in [
        (1, other["id"].as_str().unwrap()),
        (3, "ABC"),
        (5, "different"),
        (11, "json"),
        (14, "B/*"),
    ] {
        let mut changed = args;
        changed[i] = text;
        reject(r, &changed, "operation_mismatch");
    }
    let mut plain = args.to_vec();
    plain.drain(8..12);
    reject(r, &plain, "operation_mismatch");
    let mut equivalent = args.to_vec();
    equivalent[13] = "b/*";
    equivalent[14] = r"a\*";
    equivalent.push("a/*");
    let before = files(r);
    assert_eq!(ok(r, &equivalent)["id"], id);
    assert_eq!(before, files(r));
    reject(
        r,
        &["memory", "retire", id, "--operation-id", "unused"],
        "replay_unverifiable",
    );
    ok(r, &["memory", "retire", id]);
    reject(r, &["memory", "retire", id], "already retired");
    let before = files(r);
    let replay = ok(r, &args);
    assert_eq!(replay["status"], "active");
    assert_eq!(replay["current_status"], "retired");
    assert_eq!(before, files(r));
    assert_eq!(doctor(r, true)["stored_active"], 0);
}

#[test]
fn simultaneous_first_writers_share_one_effect() {
    let t = TempDir::new().unwrap();
    let r = t.path();
    let e = ok(r, &["feedback", "--summary", "fixture"]);
    let args = [
        "remember",
        e["id"].as_str().unwrap(),
        "--instruction",
        "abc",
        "--operation-id",
        "race",
    ];
    let barrier = std::sync::Barrier::new(4);
    let results = std::thread::scope(|s| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    barrier.wait();
                    ok(r, &args)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(results.iter().all(|row| row["id"] == results[0]["id"]));
    assert_eq!(
        results
            .iter()
            .filter(|row| row["idempotent_replay"] != true)
            .count(),
        1
    );
    assert_eq!(doctor(r, true)["stored"], 1);
}

#[test]
fn rejected_writes_preserve_populated_store_even_after_partial_insert() {
    let t = TempDir::new().unwrap();
    let root = t.path();
    let source = ok(root, &["feedback", "--summary", "first"]);
    let id = source["id"].as_str().unwrap();
    let args = [
        "remember",
        id,
        "--instruction",
        "original",
        "--operation-id",
        "same",
    ];
    ok(root, &args);
    let mut changed = args;
    changed[3] = "original ";
    reject(root, &changed, "operation_mismatch");
    let mut changed = args.to_vec();
    changed.extend(["--workflow", "unrelated"]);
    reject(root, &changed, "workflow_mismatch");
    reject(root, &["memory", "retire", "missing"], "Unknown memory");
    let path = root.join(".ontogen/standalone.sqlite3");
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_second BEFORE INSERT ON memory_decisions
         BEGIN SELECT RAISE(ABORT, 'fixture interruption'); END;",
        )
        .unwrap();
    reject(
        root,
        &[
            "remember",
            id,
            "--instruction",
            "new",
            "--operation-id",
            "second",
            "--decision-key",
            "export-format",
            "--decision-value",
            "json",
        ],
        "fixture interruption",
    );
    assert_eq!(doctor(root, true)["stored"], 1);
    Connection::open(path)
        .unwrap()
        .execute_batch(
            "DROP TRIGGER reject_second; UPDATE memories SET scope_globs_json='invalid';",
        )
        .unwrap();
    reject(root, &args, "replay_unverifiable");
}

#[test]
fn wrong_kind_and_stray_journal_cannot_create_store() {
    let t = TempDir::new().unwrap();
    let root = t.path();
    let source = ok(root, &["feedback", "--summary", "correct"]);
    let id = source["id"].as_str().unwrap();
    let dir = root.join(".ontogen");
    Connection::open(dir.join("registry.sqlite3")).unwrap().execute(
        "INSERT INTO events(id,kind,recorded_at,data) VALUES('wrong','candidate','fixture','{}')",[]).unwrap();
    reject(
        root,
        &["remember", "wrong", "--instruction", "wrong"],
        "Unknown feedback",
    );
    fs::write(dir.join("standalone.sqlite3-journal"), b"fixture").unwrap();
    reject(root, &["remember", id, "--instruction", "new"], "sidecar");
}

fn shadow(root: &Path, extra: &[&str]) -> Value {
    let before = files(root);
    let mut args = vec!["memory", "doctor", "--compare-eligibility"];
    args.extend_from_slice(extra);
    let report = ok(root, &args);
    assert_eq!(before, files(root));
    assert!(!report.to_string().contains("PRIVATE"));
    assert_eq!(report["eligibility_enforced"], false);
    let c = report["comparison"].clone();
    assert_eq!(c["enforced"], false);
    c
}

fn seed(root: &Path, text: &str, scope: &str, decision: Option<&str>) -> String {
    let source = ok(root, &["feedback", "--summary", "PRIVATE"]);
    let mut args = vec![
        "remember",
        source["id"].as_str().unwrap(),
        "--instruction",
        text,
        "--applies-to",
        scope,
    ];
    if let Some(value) = decision {
        args.extend(["--decision-key", "export-format", "--decision-value", value]);
    }
    ok(root, &args)["id"].as_str().unwrap().to_string()
}

fn orphan(root: &Path, id: &str) {
    Connection::open(root.join(".ontogen/standalone.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE memories SET source_correction_id='absent' WHERE id=?1",
            [id],
        )
        .unwrap();
}

#[test]
fn shadow_compares_conflicts_per_target_and_blocks_invalid_overrides() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    let broad = seed(r, "PRIVATE", "*", Some("csv"));
    let narrow = seed(r, "PRIVATE", "PRIVATE/*", Some("json"));
    let spare = seed(r, "PRIVATE", "PRIVATE/*", Some("json"));
    let a = "PRIVATE/file.txt";
    let args = [
        "--output-target",
        a,
        "--output-target",
        "other/file.txt",
        "--changed",
        "input.txt",
    ];
    orphan(r, &spare);
    let c = shadow(r, &args);
    check_gate(&c, "REVIEW_REQUIRED", "conflicts_changed");
    assert_eq!(
        c["compatibility"]["impact"]["conflicts_changed"],
        serde_json::json!([1])
    );
    orphan(r, &narrow);
    let c = shadow(r, &args);
    assert_eq!(c["target_count"], 2);
    assert_eq!(c["current"]["delivered"][0]["target"], 2);
    assert_eq!(c["current"]["conflicts"][0]["target"], 1);
    check_gate(&c, "REVIEW_REQUIRED", "conflicts_removed");
    assert_eq!(
        c["compatibility"]["impact"]["conflicts_removed"],
        serde_json::json!([1])
    );
    assert_eq!(
        c["compatibility"]["impact"]["newly_delivered"],
        serde_json::json!([{"memory_id":broad,"target":1}])
    );
    assert_eq!(c["strict"]["impact"]["no_longer_delivered"][0]["target"], 2);
    assert_eq!(c["inventory"]["class_by_id"][&narrow], "orphan_origin");
    assert_eq!(c["inventory"]["class_by_id"][&broad], "legacy_review");
    let mut choice = args.to_vec();
    choice.extend(["--memory-override", &narrow, "--memory-override-path", a]);
    let c = shadow(r, &choice);
    assert_eq!(c["current"]["override"], "applicable");
    check_gate(&c, "BLOCKED", "invalid_override");
    assert_eq!(c["compatibility"]["status"], "invalid_override");
    assert!(c["compatibility"]["impact"].is_null());
    assert_eq!(c["strict"]["status"], "invalid_override");
    assert_eq!(
        shadow(r, &args)["current"]["conflicts"][0]["selected"],
        Value::Null
    );
}

#[test]
fn shadow_exposes_budget_displacement_and_retirement() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    let first = seed(r, &"x".repeat(1100), "*", None);
    let next = seed(r, &"PRIVATE".repeat(60), "*", None);
    let retired = seed(r, "PRIVATE", "*", None);
    ok(r, &["memory", "retire", &retired]);
    orphan(r, &first);
    let c = shadow(r, &[]);
    assert_eq!(c["current"]["budget_skipped"][0]["memory_id"], next);
    assert_eq!(
        c["compatibility"]["impact"]["newly_delivered"][0]["memory_id"],
        next
    );
    assert_eq!(
        c["compatibility"]["impact"]["no_longer_delivered"][0]["memory_id"],
        first
    );
    assert!(
        c["compatibility"]["impact"]["budget_delta"]
            .as_i64()
            .unwrap()
            < 0
    );
    assert_eq!(c["inventory"]["class_by_id"][&retired], "retired");
    assert_eq!(c["strict"]["budget_used"], 0);
}

#[test]
fn shadow_missing_metadata_is_not_proof_of_authorization() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    assert_eq!(shadow(r, &[])["target_count"], 0);
    let id = seed(r, "PRIVATE", "PRIVATE/*", Some("csv"));
    let args = ["--changed", "PRIVATE/file"];
    let c = shadow(r, &args);
    assert_eq!(c["target_source"], "changed");
    assert_eq!(c["current"]["delivered"][0]["target"], 1);
    Connection::open(r.join(".ontogen/standalone.sqlite3"))
        .unwrap()
        .execute("DELETE FROM memory_decisions WHERE memory_id=?1", [&id])
        .unwrap();
    let c = shadow(r, &args);
    assert_eq!(c["inventory"]["class_by_id"][&id], "legacy_review");
    assert!(c["current"]["delivered"][0]["target"].is_null());
    assert_eq!(c["strict"]["delivered"], serde_json::json!([]));
    ok(r, &["memory", "retire", &id]);
    let replay = shadow(r, &args);
    assert_eq!(replay["current"]["delivered"], serde_json::json!([]));
    assert_eq!(replay["inventory"]["class_by_id"][&id], "retired");
}

#[test]
fn shadow_current_matches_live_selector_and_preserves_delivery_order() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    let first = seed(r, "PRIVATE", "*", Some("csv"));
    let second = seed(r, "PRIVATE", "*", Some("csv"));
    let args = [
        "--output-target",
        "x",
        "--output-target",
        "y",
        "--output-target",
        "x",
    ];
    let before = files(r);
    let live = || {
        ontogen_inference::standalone_db::select_active_memories(
            r,
            "code-verification",
            &[],
            &["x".into(), "y".into(), "x".into()],
            1200,
            None,
            None,
        )
        .unwrap()
        .0
        .into_iter()
        .map(|m| m.id)
        .collect::<Vec<_>>()
    };
    let original = live();
    assert_eq!(original, vec![first.clone(), first, second.clone(), second]);
    let c = shadow(r, &args);
    let ids: Vec<_> = c["current"]["delivered"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["memory_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, original);
    assert_eq!(live(), original);
    assert_eq!(before, files(r));
    assert_eq!(c["target_count"], 2);
    assert_eq!(
        shadow(r, &["--workflow", "another"])["current"]["delivered"],
        serde_json::json!([])
    );
}

#[test]
fn shadow_reports_unavailable_and_oversized_override_without_fallback() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    let id = seed(r, &"x".repeat(1300), "*", None);
    let c = shadow(r, &["--memory-override", &id]);
    assert_eq!(c["current"]["status"], "override_over_budget");
    check_gate(&c, "BLOCKED", "override_over_budget");
    assert!(c["current"]["impact"].is_null());
    Connection::open(r.join(".ontogen/standalone.sqlite3"))
        .unwrap()
        .execute("UPDATE memories SET scope_globs_json='invalid'", [])
        .unwrap();
    let c = shadow(r, &[]);
    assert_eq!(c["current"]["status"], "selection_unavailable");
    check_gate(&c, "BLOCKED", "selection_unavailable");
    assert_eq!(c["inventory"]["class_by_id"][&id], "invalid_metadata");
    assert!(c["compatibility"]["impact"].is_null());
}

fn check_gate(c: &Value, status: &str, reason: &str) {
    let gate = &c["gate"]["compatibility"];
    assert_eq!(gate["status"], status, "{gate}");
    assert!(
        gate["reasons"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!(reason)),
        "{gate}"
    );
}

#[test]
fn gate_detects_equal_size_substitution() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    let first = seed(r, &"a".repeat(750), "*", None);
    let next = seed(r, &"b".repeat(750), "*", None);
    let before = shadow(r, &[]);
    assert_eq!(before["gate"]["compatibility"]["status"], "PASS");
    assert_eq!(before["gate"]["strict"]["status"], "REVIEW_REQUIRED");
    orphan(r, &first);
    let c = shadow(r, &[]);
    for kind in ["current", "compatibility"] {
        assert_eq!(c[kind]["delivered"].as_array().unwrap().len(), 1);
        assert_eq!(c[kind]["budget_used"], 772);
    }
    assert_eq!(c["current"]["delivered"][0]["memory_id"], first);
    assert_eq!(c["compatibility"]["delivered"][0]["memory_id"], next);
    assert_eq!(c["compatibility"]["impact"]["budget_delta"], 0);
    for code in [
        "substitution",
        "budget_displacement",
        "newly_delivered",
        "no_longer_delivered",
    ] {
        check_gate(&c, "REVIEW_REQUIRED", code);
    }
    assert_eq!(
        shadow(r, &["--workflow", "another"])["gate"]["status"],
        "PASS"
    );
}

#[test]
fn gate_distinguishes_empty_from_missing_origin_evidence() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    assert_eq!(shadow(r, &[])["gate"]["status"], "PASS");
    let id = seed(r, "PRIVATE", "*", None);
    fs::remove_file(r.join(".ontogen/registry.sqlite3")).unwrap();
    let c = shadow(r, &[]);
    assert_eq!(c["inventory"]["class_by_id"][&id], "indeterminate");
    check_gate(&c, "BLOCKED", "indeterminate_origin");
    assert_eq!(c["gate"]["status"], "BLOCKED");
}

#[path = "memory_doctor/recovery.rs"]
mod recovery;

#[test]
fn acceptance_origin_and_feedback() {
    let local = TempDir::new().unwrap();
    let foreign = TempDir::new().unwrap();
    let root = local.path();
    ok(root, &["feedback", "--summary", "local"]);
    let other = ok(foreign.path(), &["feedback", "--summary", "foreign"]);
    assert!(!root.join(".ontogen/standalone.sqlite3").exists());
    reject(
        root,
        &[
            "remember",
            other["id"].as_str().unwrap(),
            "--instruction",
            "PRIVATE",
        ],
        "Unknown feedback",
    );
}

#[path = "memory_doctor/runtime_preflight.rs"]
mod runtime_preflight;
