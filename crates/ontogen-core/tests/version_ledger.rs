//! MEM-011 through MEM-015 experiments. This fixture never opens an Ontogen workspace.
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::Path, process::Command, sync::Barrier};
use tempfile::TempDir;

const SCHEMA: &str = r#"
CREATE TABLE feedback(id TEXT PRIMARY KEY NOT NULL, workflow TEXT NOT NULL, body TEXT NOT NULL);
INSERT INTO feedback VALUES ('f1','export','initial preference'),('f2','export','correction');
CREATE TABLE lineages(
    id TEXT PRIMARY KEY NOT NULL, scope TEXT NOT NULL, workflow TEXT NOT NULL
);
CREATE TABLE versions(
    id TEXT PRIMARY KEY NOT NULL,
    lineage TEXT NOT NULL REFERENCES lineages(id),
    revision INTEGER NOT NULL CHECK(revision>0),
    predecessor TEXT,
    operation TEXT NOT NULL UNIQUE,
    request TEXT NOT NULL CHECK(json_valid(request)),
    digest TEXT NOT NULL,
    receipt TEXT NOT NULL CHECK(json_valid(receipt)),
    UNIQUE(lineage,revision),
    UNIQUE(lineage,id),
    FOREIGN KEY(lineage,predecessor) REFERENCES versions(lineage,id)
);
CREATE TABLE events(
    operation TEXT PRIMARY KEY NOT NULL,
    lineage TEXT NOT NULL REFERENCES lineages(id),
    revision INTEGER NOT NULL,
    action TEXT NOT NULL CHECK(action IN ('activate','replace','retract','retire')),
    target TEXT NOT NULL,
    head TEXT,
    request TEXT NOT NULL,
    receipt TEXT NOT NULL,
    UNIQUE(lineage,revision),
    FOREIGN KEY(lineage,target) REFERENCES versions(lineage,id),
    FOREIGN KEY(lineage,head) REFERENCES versions(lineage,id)
);
CREATE TABLE exclusions(version TEXT PRIMARY KEY REFERENCES versions(id), reason TEXT NOT NULL);
CREATE VIEW heads AS SELECT lineage,revision,head FROM events e
    WHERE NOT EXISTS(SELECT 1 FROM events n WHERE n.lineage=e.lineage AND n.revision>e.revision);
CREATE TRIGGER continuity BEFORE INSERT ON versions BEGIN
    SELECT CASE WHEN NEW.revision != 1+coalesce(
        (SELECT revision FROM heads WHERE lineage=NEW.lineage),0)
        OR NEW.predecessor IS NOT (SELECT head FROM heads WHERE lineage=NEW.lineage)
        OR EXISTS(SELECT 1 FROM versions WHERE id=NEW.id OR operation=NEW.operation)
        THEN raise(ABORT,'invalid append') END;
END;
CREATE TRIGGER advance BEFORE INSERT ON events BEGIN
    SELECT CASE WHEN NEW.revision != 1+coalesce(
        (SELECT revision FROM heads WHERE lineage=NEW.lineage),0)
        OR EXISTS(SELECT 1 FROM events WHERE target=NEW.head AND action IN ('retire','retract'))
        OR (NEW.action IN ('activate','replace') AND (
            NEW.head IS NOT NEW.target OR NOT EXISTS(
                SELECT 1 FROM versions WHERE id=NEW.target AND revision=NEW.revision
                AND operation=NEW.operation AND request=NEW.request AND receipt=NEW.receipt
                AND json_extract(request,'$.action')=NEW.action)))
        OR (NEW.action IN ('retire','retract') AND EXISTS(
            SELECT 1 FROM events WHERE target=NEW.target AND action IN ('retire','retract')))
        OR (NEW.action='retire' AND NEW.head IS NOT (
            SELECT nullif(head,NEW.target) FROM heads WHERE lineage=NEW.lineage))
        OR (NEW.action='retract' AND (
            NEW.target IS NOT (SELECT head FROM heads WHERE lineage=NEW.lineage)
            OR (SELECT predecessor FROM versions WHERE id=NEW.target) IS NULL
            OR (NEW.head IS NOT NULL AND (
                NEW.head IS NOT (SELECT predecessor FROM versions WHERE id=NEW.target)
                OR EXISTS(SELECT 1 FROM exclusions WHERE version=NEW.head)))))
        THEN raise(ABORT,'invalid event') END;
END;
CREATE VIEW lifecycle AS SELECT v.*,
    CASE WHEN EXISTS(SELECT 1 FROM events WHERE target=v.id AND action='retire') THEN 'retired'
         WHEN EXISTS(SELECT 1 FROM events WHERE target=v.id AND action='retract') THEN 'retracted'
         WHEN h.head=v.id THEN 'active' ELSE 'superseded' END AS status
    FROM versions v JOIN heads h ON h.lineage=v.lineage;
"#;

fn setup() -> TempDir {
    let dir = TempDir::new().unwrap();
    let db = Connection::open(dir.path().join("experiment.db")).unwrap();
    db.execute_batch(SCHEMA).unwrap();
    for table in ["lineages", "versions", "feedback", "events", "exclusions"] {
        for action in ["UPDATE", "DELETE"] {
            db.execute_batch(&format!(
                "CREATE TRIGGER forbid_{action}_{table} BEFORE {action} ON {table}
                BEGIN SELECT raise(ABORT,'immutable'); END;"
            ))
            .unwrap();
        }
    }
    dir
}

fn connect(dir: &Path, flag: OpenFlags) -> Connection {
    let db = Connection::open_with_flags(dir.join("experiment.db"), flag).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA recursive_triggers=ON; PRAGMA busy_timeout=5000;",
    )
    .unwrap();
    db
}

fn read(dir: &Path) -> Connection {
    connect(dir, OpenFlags::SQLITE_OPEN_READ_ONLY)
}
fn write(dir: &Path) -> Connection {
    connect(dir, OpenFlags::SQLITE_OPEN_READ_WRITE)
}

#[derive(Clone, Copy)]
struct Change {
    operation: &'static str,
    lineage: &'static str,
    scope: &'static str,
    version: &'static str,
    previous: Option<&'static str>,
    expected: i64,
    format: &'static str,
    instruction: &'static str,
    origin: &'static str,
}

const A: Change = Change {
    operation: "learn-a",
    lineage: "alpha-export",
    scope: "alpha",
    version: "a1",
    previous: None,
    expected: 0,
    format: "csv",
    instruction: "Prefer CSV",
    origin: "f1",
};
const B: Change = Change {
    operation: "learn-b",
    lineage: "beta-export",
    scope: "beta",
    version: "b1",
    ..A
};
const NEXT: Change = Change {
    operation: "replace-a",
    version: "a2",
    previous: Some("a1"),
    expected: 1,
    format: "json",
    instruction: "Prefer JSON",
    origin: "f2",
    ..A
};

fn sha(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn request(c: Change, body: &str) -> String {
    let mut value = json!({
        "schema":1,"workspace":"disposable","generation":"fixture-1","workflow":"export",
        "family":"export-format","scope":[c.scope],"lineage":c.lineage,"version":c.version,
        "action":if c.previous.is_some(){"replace"}else{"activate"},
        "predecessor":c.previous,"expected_revision":c.expected,
        "instruction":c.instruction,"decision_key":"export-format","decision_value":c.format,
        "origin":c.origin,"origin_sha256":sha(body),"actor":"synthetic-owner",
        "authorization":format!("fixture-grant-{}",c.version),"reason":"offline test"
    });
    value.sort_all_objects();
    value.to_string()
}

fn grant(c: Change) -> String {
    let body = match c.origin {
        "f1" => "initial preference",
        "f2" => "correction",
        _ => "unknown",
    };
    sha(request(c, body))
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Mismatch,
    Stale,
    Scope,
    UnknownOrigin,
    Unauthorized,
    Invalid,
    Duplicate,
    Storage,
}
type Result<T> = std::result::Result<T, Refusal>;
impl From<rusqlite::Error> for Refusal {
    fn from(_: rusqlite::Error) -> Self {
        Self::Storage
    }
}

#[derive(Debug, PartialEq)]
struct Outcome {
    receipt: String,
    replayed: bool,
}

fn retry(db: &Connection, operation: &str, payload: &str) -> Result<Option<Outcome>> {
    if let Some((original, receipt)) = db
        .query_row(
            "SELECT request,receipt FROM events WHERE operation=?1",
            [operation],
            |row| Ok((row.get::<_, String>(0)?, row.get(1)?)),
        )
        .optional()?
    {
        if original != payload {
            return Err(Refusal::Mismatch);
        }
        return Ok(Some(Outcome {
            receipt,
            replayed: true,
        }));
    }
    Ok(None)
}

fn apply(db: &mut Connection, c: Change, approved: &str) -> Result<Outcome> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let body: String = tx
        .query_row(
            "SELECT body FROM feedback WHERE workflow='export' AND id=?1",
            [c.origin],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(Refusal::UnknownOrigin)?;
    let payload = request(c, &body);
    let digest = sha(&payload);
    if digest != approved {
        return Err(Refusal::Unauthorized);
    }
    if let Some(saved) = retry(&tx, c.operation, &payload)? {
        return Ok(saved);
    }
    if !matches!(c.format, "csv" | "json")
        || !matches!(c.scope, "alpha" | "beta")
        || [c.operation, c.lineage, c.version, c.instruction]
            .iter()
            .any(|s| s.trim().is_empty())
    {
        return Err(Refusal::Invalid);
    }
    let head = tx
        .query_row(
            "SELECT h.head,h.revision,l.scope FROM heads h JOIN lineages l ON h.lineage=l.id
        WHERE h.lineage=?1 AND h.head IS NOT NULL",
            [c.lineage],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    match head {
        Some((id, rev, scope)) => {
            if Some(id.as_str()) != c.previous || c.expected != rev {
                return Err(Refusal::Stale);
            }
            if scope != c.scope {
                return Err(Refusal::Scope);
            }
        }
        None if c.previous.is_none() && c.expected == 0 => {
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM lineages WHERE id=?1)",
                [c.lineage],
                |r| r.get(0),
            )? {
                return Err(Refusal::Stale);
            }
            tx.execute(
                "INSERT INTO lineages VALUES(?1,?2,'export')",
                [c.lineage, c.scope],
            )?;
        }
        _ => return Err(Refusal::Stale),
    }
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM versions WHERE id=?1)",
        [c.version],
        |r| r.get(0),
    )? {
        return Err(Refusal::Duplicate);
    }
    let revision = c.expected + 1;
    let receipt = json!({"operation":c.operation,"version":c.version,"lineage":c.lineage,
        "revision":revision,"superseded":c.previous,"digest":digest})
    .to_string();
    tx.execute(
        "INSERT INTO versions VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            c.version,
            c.lineage,
            revision,
            c.previous,
            c.operation,
            payload,
            digest,
            receipt
        ],
    )?;
    tx.execute(
        "INSERT INTO events VALUES(?1,?2,?3,?4,?5,?5,?6,?7)",
        params![
            c.operation,
            c.lineage,
            revision,
            if c.previous.is_some() {
                "replace"
            } else {
                "activate"
            },
            c.version,
            payload,
            receipt
        ],
    )?;
    tx.commit()?;
    Ok(Outcome {
        receipt,
        replayed: false,
    })
}

fn commit(db: &mut Connection, c: Change) -> Outcome {
    apply(db, c, &grant(c)).unwrap()
}

fn history(db: &Connection) -> Vec<(String, String, String)> {
    db.prepare("SELECT id,status,request FROM lifecycle ORDER BY lineage,revision")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn inspect(db: &Connection, scope: &str) -> Value {
    let mut stmt = db
        .prepare(
            "SELECT v.id,json_extract(request,'$.decision_value')
        FROM lifecycle v JOIN lineages l ON l.id=v.lineage
        WHERE status='active' AND scope=?1 AND NOT EXISTS(SELECT 1 FROM exclusions WHERE version=v.id) ORDER BY v.id",
        )
        .unwrap();
    let choices: Vec<(String, String)> = stmt
        .query_map([scope], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    if choices.windows(2).any(|pair| pair[0].1 != pair[1].1) {
        json!({"conflict":choices,"selected":null})
    } else {
        json!({"selected":choices})
    }
}

#[test]
fn replacement_survives_restart() {
    if let Some(dir) = std::env::var_os("H4_READ_ONLY_RESTART") {
        let db = read(Path::new(&dir));
        assert_eq!(inspect(&db, "alpha"), json!({"selected":[["a2","json"]]}));
        assert_eq!(inspect(&db, "beta"), json!({"selected":[["b1","csv"]]}));
        let rows = history(&db);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0],
            (
                "a1".into(),
                "superseded".into(),
                request(A, "initial preference")
            )
        );
        assert_eq!(
            rows[1],
            ("a2".into(), "active".into(), request(NEXT, "correction"))
        );
        println!("REOPENED_LEDGER");
        return;
    }
    let dir = setup();
    let mut db = write(dir.path());
    commit(&mut db, A);
    commit(&mut db, B);
    let beta = inspect(&db, "beta");
    let result = commit(&mut db, NEXT);
    assert_eq!(inspect(&db, "beta"), beta);
    drop(db);
    let child = Command::new(std::env::current_exe().unwrap())
        .env("H4_READ_ONLY_RESTART", dir.path())
        .args(["--exact", "replacement_survives_restart", "--nocapture"])
        .output()
        .unwrap();
    assert!(
        child.status.success()
            && String::from_utf8_lossy(&child.stdout).contains("REOPENED_LEDGER"),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let mut db = write(dir.path());
    let again = Change {
        operation: "replace-again",
        version: "a3",
        previous: Some("a2"),
        expected: 2,
        ..A
    };
    commit(&mut db, again);
    let replay = commit(&mut db, NEXT);
    assert!(replay.replayed);
    assert_eq!(result.receipt, replay.receipt);
    assert_eq!(history(&db).len(), 4);
    assert_eq!(inspect(&db, "alpha"), json!({"selected":[["a3","csv"]]}));
}

#[test]
fn rejected_writes_and_history_edits_leave_ledger_intact() {
    let dir = setup();
    let mut db = write(dir.path());
    commit(&mut db, A);
    commit(&mut db, B);
    let before = history(&db);
    assert_eq!(apply(&mut db, A, "unbound"), Err(Refusal::Unauthorized));
    for (change, error) in [
        (
            Change {
                operation: A.operation,
                instruction: "edited",
                ..A
            },
            Refusal::Mismatch,
        ),
        (
            Change {
                expected: 2,
                ..NEXT
            },
            Refusal::Stale,
        ),
        (
            Change {
                previous: Some("b1"),
                ..NEXT
            },
            Refusal::Stale,
        ),
        (
            Change {
                scope: "beta",
                ..NEXT
            },
            Refusal::Scope,
        ),
        (
            Change {
                origin: "missing",
                ..NEXT
            },
            Refusal::UnknownOrigin,
        ),
        (
            Change {
                format: "xml",
                ..NEXT
            },
            Refusal::Invalid,
        ),
        (
            Change {
                version: "b1",
                ..NEXT
            },
            Refusal::Duplicate,
        ),
    ] {
        assert_eq!(apply(&mut db, change, &grant(change)), Err(error));
    }
    assert_eq!(
        apply(
            &mut db,
            Change {
                instruction: "edited",
                ..NEXT
            },
            &grant(NEXT)
        ),
        Err(Refusal::Unauthorized)
    );
    for sql in [
        "UPDATE versions SET request='{}'",
        "DELETE FROM versions",
        "INSERT OR REPLACE INTO versions SELECT * FROM versions",
        "UPDATE lineages SET scope='beta'",
        "UPDATE feedback SET body='changed'",
    ] {
        assert!(db.execute_batch(sql).is_err());
    }
    assert_eq!(before, history(&db));
    assert!(!commit(&mut db, NEXT).replayed);
}

#[test]
fn rollback_does_not_consume_identity_or_leave_a_partial_head() {
    let dir = setup();
    let mut db = write(dir.path());
    commit(&mut db, A);
    let before = history(&db);
    db.execute_batch(
        "CREATE TEMP TRIGGER interrupt AFTER INSERT ON versions
        BEGIN SELECT raise(ABORT,'fixture interruption'); END;",
    )
    .unwrap();
    for change in [B, NEXT] {
        assert_eq!(
            apply(&mut db, change, &grant(change)),
            Err(Refusal::Storage)
        );
    }
    drop(db);
    let mut db = write(dir.path());
    assert_eq!(history(&db), before);
    assert_eq!(
        db.query_row("SELECT count(*) FROM lineages", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    for change in [B, NEXT] {
        assert!(!commit(&mut db, change).replayed);
    }
}

#[test]
fn competing_replacements_have_one_winner() {
    let dir = setup();
    commit(&mut write(dir.path()), A);
    let other = Change {
        operation: "compete",
        version: "rival",
        instruction: "Different JSON",
        ..NEXT
    };
    let start = Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let jobs = [NEXT, other].map(|change| {
            let (dir, start) = (&dir, &start);
            scope.spawn(move || {
                let mut db = write(dir.path());
                start.wait();
                apply(&mut db, change, &grant(change))
            })
        });
        jobs.map(|job| job.join().unwrap())
    });
    assert_eq!(results.iter().filter(|v| v.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|v| **v == Err(Refusal::Stale))
            .count(),
        1
    );
    let db = read(dir.path());
    let rows = history(&db);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].1, "superseded");
    let receipt: Value = serde_json::from_str(
        &results
            .iter()
            .find_map(|r| r.as_ref().ok())
            .unwrap()
            .receipt,
    )
    .unwrap();
    assert_eq!(rows[1].0, receipt["version"]);
    assert_eq!(rows[1].1, "active");
}

#[test]
fn independent_overlapping_lineages_keep_conflicts_visible() {
    let dir = setup();
    let mut db = write(dir.path());
    for change in [
        A,
        B,
        Change {
            operation: "other",
            lineage: "independent",
            version: "c1",
            previous: None,
            expected: 0,
            ..NEXT
        },
    ] {
        commit(&mut db, change);
    }
    assert_eq!(
        inspect(&db, "alpha"),
        json!({"selected":null,"conflict":[["a1","csv"],["c1","json"]]})
    );
    assert_eq!(inspect(&db, "beta"), json!({"selected":[["b1","csv"]]}));
    assert_eq!(history(&db).iter().filter(|v| v.1 == "active").count(), 3);
}

#[test]
fn pinned_reader_sees_one_complete_revision_until_refresh() {
    let dir = setup();
    let mut writer = write(dir.path());
    writer.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    commit(&mut writer, A);
    let reader = read(dir.path());
    reader.execute_batch("BEGIN").unwrap();
    let old = inspect(&reader, "alpha");
    assert_eq!(old, json!({"selected":[["a1","csv"]]}));
    commit(&mut writer, NEXT);
    assert_eq!(inspect(&reader, "alpha"), old);
    assert_eq!(history(&reader).len(), 1);
    reader.execute_batch("COMMIT").unwrap();
    assert_eq!(
        inspect(&reader, "alpha"),
        json!({"selected":[["a2","json"]]})
    );
    assert_eq!(history(&reader)[0].1, "superseded");
}

#[test]
fn older_snapshot_cannot_prove_the_current_head_by_matching_text() {
    let dir = setup();
    let mut db = write(dir.path());
    commit(&mut db, A);
    let snapshot = TempDir::new().unwrap();
    let mut target = Connection::open(snapshot.path().join("experiment.db")).unwrap();
    rusqlite::backup::Backup::new(&db, &mut target)
        .unwrap()
        .run_to_completion(64, std::time::Duration::from_millis(1), None)
        .unwrap();
    drop(target);
    commit(&mut db, NEXT);
    let last = Change {
        operation: "return-csv",
        version: "a3",
        previous: Some("a2"),
        expected: 2,
        ..A
    };
    commit(&mut db, last);
    let witness = history(&db);
    drop(db);
    let old = read(snapshot.path());
    let prior = history(&old);
    assert_eq!(prior.len(), 1);
    assert_eq!(prior[0].2, witness[0].2);
    assert_eq!(prior[0].1, "active");
    assert_eq!(witness[0].1, "superseded");
    let staged = inspect(&old, "alpha");
    let current = inspect(&read(dir.path()), "alpha");
    assert_eq!(staged["selected"][0][1], current["selected"][0][1]);
    assert_eq!(staged["selected"][0][0], "a1");
    assert_eq!(current["selected"][0][0], "a3");
    assert_eq!(witness[1].1, "superseded");
    assert_eq!(witness[2].1, "active");
}

#[path = "version_ledger/lifecycle.rs"]
mod lifecycle;
