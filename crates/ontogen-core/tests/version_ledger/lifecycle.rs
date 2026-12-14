use super::*;

#[derive(Clone, Copy)]
enum Action {
    Retract,
    Retire,
}

#[derive(Clone, Copy)]
struct Decision {
    operation: &'static str,
    lineage: &'static str,
    target: &'static str,
    revision: i64,
    action: Action,
}

const UNDO: Decision = Decision {
    operation: "undo-a2",
    lineage: A.lineage,
    target: "a2",
    revision: 2,
    action: Action::Retract,
};
const RETIRE: Decision = Decision {
    operation: "retire-a2",
    action: Action::Retire,
    ..UNDO
};
const THIRD: Change = Change {
    operation: "create-a3",
    version: "a3",
    expected: 2,
    previous: Some("a2"),
    ..A
};

impl Decision {
    fn name(self) -> &'static str {
        match self.action {
            Action::Retract => "retract",
            Action::Retire => "retire",
        }
    }
    fn payload(self) -> String {
        let mut data = json!({"workspace":"disposable","generation":"fixture-1","schema":1,
            "lineage":self.lineage,"version":self.target,"expected_revision":self.revision,
            "action":self.name(),"actor":"synthetic-owner","reason":"fixture correction",
            "authorization":format!("fixture-{}-{}",self.name(),self.target)});
        data.sort_all_objects();
        data.to_string()
    }
}

fn eligible(db: &Connection, id: &str, status: &str) -> Result<bool> {
    let row = db
        .query_row(
            "SELECT v.request,v.digest,f.body,l.scope
        FROM lifecycle v JOIN lineages l ON l.id=v.lineage
        JOIN feedback f ON f.id=json_extract(v.request,'$.origin') AND f.workflow=l.workflow
        WHERE v.id=?1 AND v.status=?2 AND NOT EXISTS(SELECT 1 FROM exclusions WHERE version=v.id)",
            [id, status],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((request, digest, body, scope)) = row else {
        return Ok(false);
    };
    let value: Value = serde_json::from_str(&request).map_err(|_| Refusal::Invalid)?;
    Ok(sha(&request) == digest
        && value["origin_sha256"] == sha(body)
        && value["authorization"] == format!("fixture-grant-{id}")
        && value["scope"] == json!([scope])
        && value["version"] == id
        && value["workflow"] == "export"
        && value["workspace"] == "disposable")
}

fn transition(db: &mut Connection, d: Decision, approval: &str) -> Result<Outcome> {
    if d.operation.trim().is_empty() {
        return Err(Refusal::Invalid);
    }
    let payload = d.payload();
    let digest = sha(&payload);
    if approval != digest {
        return Err(Refusal::Unauthorized);
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(original) = retry(&tx, d.operation, &payload)? {
        return Ok(original);
    }
    let (head, revision, parent, status) = tx
        .query_row(
            "SELECT h.head,h.revision,v.predecessor,v.status FROM heads h
        JOIN lifecycle v ON v.lineage=h.lineage WHERE h.lineage=?1 AND v.id=?2",
            [d.lineage, d.target],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or(Refusal::Stale)?;
    if revision != d.revision || !matches!(status.as_str(), "active" | "superseded") {
        return Err(Refusal::Stale);
    }
    let current = head.as_deref() == Some(d.target);
    let next = match d.action {
        Action::Retire => {
            if current {
                None
            } else {
                head
            }
        }
        Action::Retract => {
            if !current {
                return Err(Refusal::Stale);
            }
            let predecessor = parent.ok_or(Refusal::Invalid)?;
            eligible(&tx, &predecessor, "superseded")?.then_some(predecessor)
        }
    };
    let review = matches!(d.action, Action::Retract) && next.is_none();
    let excluded: Option<String> = if review {
        tx.query_row(
            "SELECT x.reason FROM exclusions x JOIN versions v ON v.predecessor=x.version
                      WHERE v.id=?1",
            [d.target],
            |row| row.get(0),
        )
        .optional()?
    } else {
        None
    };
    let receipt=json!({"operation":d.operation,"revision":revision+1,"action":d.name(),
        "target":d.target,"lineage":d.lineage,"head":next,"digest":digest,
        "owner_review":review,"external_exclusion":excluded,"suggestion":review.then_some("keep inactive or propose a fresh scoped rule")}).to_string();
    tx.execute(
        "INSERT INTO events VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            d.operation,
            d.lineage,
            revision + 1,
            d.name(),
            d.target,
            next,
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

fn decide(db: &mut Connection, d: Decision) -> Result<Outcome> {
    transition(db, d, &sha(d.payload()))
}

fn task(db: &Connection, path: &str, choice: Option<&str>) -> Result<Value> {
    let (scope, file) = path.split_once('/').ok_or(Refusal::Invalid)?;
    if !matches!(scope, "alpha" | "beta")
        || file.is_empty()
        || file.contains(['/', char::from(92)])
        || matches!(file, "." | "..")
    {
        return Err(Refusal::Invalid);
    }
    let tx = db.unchecked_transaction()?;
    let view = inspect(&tx, scope);
    let Some(id) = choice else { return Ok(view) };
    if !eligible(&tx, id, "active")? {
        return Err(Refusal::Unauthorized);
    }
    let entry = view["conflict"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r[0] == id))
        .ok_or(Refusal::Invalid)?;
    Ok(json!({"selected":[entry]}))
}

fn prepared() -> TempDir {
    let dir = setup();
    let mut db = write(dir.path());
    for item in [A, B, NEXT] {
        commit(&mut db, item);
    }
    dir
}

fn events(db: &Connection) -> i64 {
    db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn immediate_identity_survives_restart_and_can_be_replaced_again() {
    if let Some(path) = std::env::var_os("H5_READ_ONLY_RESTART") {
        let db = read(Path::new(&path));
        assert_eq!(
            task(&db, "alpha/new", None).unwrap(),
            json!({"selected":[["a1","csv"]]})
        );
        assert_eq!(
            task(&db, "beta/new", None).unwrap(),
            json!({"selected":[["b1","csv"]]})
        );
        assert_eq!(events(&db), 4);
        println!("REOPENED_H5");
        return;
    }
    let dir = prepared();
    let mut db = write(dir.path());
    let first = decide(&mut db, UNDO).unwrap();
    assert!(!first.replayed);
    assert_eq!(history(&db)[1].1, "retracted");
    drop(db);
    let out = Command::new(std::env::current_exe().unwrap())
        .env("H5_READ_ONLY_RESTART", dir.path())
        .args([
            "--exact",
            "lifecycle::immediate_identity_survives_restart_and_can_be_replaced_again",
            "--nocapture",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("REOPENED_H5"),
        "{out:?}"
    );
    let mut db = write(dir.path());
    commit(
        &mut db,
        Change {
            previous: Some("a1"),
            expected: 3,
            ..THIRD
        },
    );
    let retry = decide(&mut db, UNDO).unwrap();
    assert!(retry.replayed);
    assert_eq!(first.receipt, retry.receipt);
    assert_eq!(events(&db), 5);
    assert_eq!(inspect(&db, "alpha"), json!({"selected":[["a3","csv"]]}));
    decide(
        &mut db,
        Decision {
            operation: "undo-a3",
            target: "a3",
            revision: 4,
            ..UNDO
        },
    )
    .unwrap();
    assert_eq!(inspect(&db, "alpha"), json!({"selected":[["a1","csv"]]}));
}

#[test]
fn only_immediate_predecessor_and_never_automatic_retirement_fallback() {
    for retired in [false, true] {
        let dir = prepared();
        let mut db = write(dir.path());
        commit(&mut db, THIRD);
        if retired {
            decide(
                &mut db,
                Decision {
                    revision: 3,
                    ..RETIRE
                },
            )
            .unwrap();
        }
        let result = decide(
            &mut db,
            Decision {
                operation: "undo-a3",
                target: "a3",
                revision: if retired { 4 } else { 3 },
                ..UNDO
            },
        )
        .unwrap();
        let receipt: Value = serde_json::from_str(&result.receipt).unwrap();
        assert_eq!(receipt["owner_review"], retired);
        assert_eq!(
            inspect(&db, "alpha"),
            if retired {
                json!({"selected":[]})
            } else {
                json!({"selected":[["a2","json"]]})
            }
        );
        assert_eq!(history(&db)[0].1, "superseded");
        assert_eq!(history(&db)[2].1, "retracted");
    }
    let dir = prepared();
    let mut db = write(dir.path());
    decide(&mut db, RETIRE).unwrap();
    assert_eq!(inspect(&db, "alpha"), json!({"selected":[]}));
    assert_eq!(decide(&mut db, UNDO), Err(Refusal::Stale));
    assert_eq!(history(&db)[1].1, "retired");
}

#[test]
fn exclusions_stop_reactivation_and_orphan_override() {
    for reason in [
        "orphan",
        "quarantined",
        "approval_revoked",
        "scope_mismatch",
    ] {
        let dir = prepared();
        let mut db = write(dir.path());
        db.execute("INSERT INTO exclusions VALUES('a1',?1)", [reason])
            .unwrap();
        let outcome = decide(&mut db, UNDO).unwrap();
        let receipt: Value = serde_json::from_str(&outcome.receipt).unwrap();
        assert_eq!(receipt["owner_review"], true);
        assert!(receipt["head"].is_null());
        assert_eq!(inspect(&db, "alpha"), json!({"selected":[]}));
        assert_eq!(history(&db)[1].1, "retracted");
    }
    let dir = prepared();
    let mut db = write(dir.path());
    db.execute("INSERT INTO exclusions VALUES('a2','orphan')", [])
        .unwrap();
    let before = events(&db);
    assert_eq!(task(&db, "alpha/x", Some("a2")), Err(Refusal::Unauthorized));
    assert_eq!(events(&db), before);
    assert_eq!(
        decide(
            &mut db,
            Decision {
                revision: 1,
                ..UNDO
            }
        ),
        Err(Refusal::Stale)
    );
}

#[test]
fn restored_conflict_is_local_and_choice_expires() {
    let dir = prepared();
    let mut db = write(dir.path());
    commit(
        &mut db,
        Change {
            operation: "extra",
            lineage: "extra",
            version: "c1",
            previous: None,
            expected: 0,
            ..NEXT
        },
    );
    decide(&mut db, UNDO).unwrap();
    let conflict = json!({"selected":null,"conflict":[["a1","csv"],["c1","json"]]});
    assert_eq!(task(&db, "alpha/fresh", None).unwrap(), conflict);
    assert_eq!(
        task(&db, "beta/fresh", None).unwrap(),
        json!({"selected":[["b1","csv"]]})
    );
    assert_eq!(
        task(&db, "alpha/fresh", Some("a1")).unwrap(),
        json!({"selected":[["a1","csv"]]})
    );
    assert_eq!(task(&db, "alpha/fresh", None).unwrap(), conflict);
    assert_eq!(task(&db, "beta/fresh", Some("a1")), Err(Refusal::Invalid));
    assert_eq!(events(&db), 5);
}

#[test]
fn rejected_decisions_and_interrupted_events_have_no_effect() {
    let dir = prepared();
    let mut db = write(dir.path());
    let before = history(&db);
    for d in [
        Decision {
            revision: 1,
            ..UNDO
        },
        Decision {
            target: "a1",
            ..UNDO
        },
        Decision {
            target: "b1",
            ..UNDO
        },
    ] {
        assert_eq!(decide(&mut db, d), Err(Refusal::Stale));
    }
    let initial = Decision {
        operation: "undo-b",
        lineage: B.lineage,
        target: "b1",
        revision: 1,
        ..UNDO
    };
    assert_eq!(decide(&mut db, initial), Err(Refusal::Invalid));
    assert_eq!(
        transition(&mut db, UNDO, &sha(RETIRE.payload())),
        Err(Refusal::Unauthorized)
    );
    assert_eq!(
        decide(
            &mut db,
            Decision {
                operation: A.operation,
                ..UNDO
            }
        ),
        Err(Refusal::Mismatch)
    );
    db.execute_batch(
        "CREATE TEMP TRIGGER interrupt AFTER INSERT ON events
        BEGIN SELECT raise(ABORT,'fixture interruption'); END;",
    )
    .unwrap();
    assert_eq!(decide(&mut db, UNDO), Err(Refusal::Storage));
    assert_eq!(apply(&mut db, THIRD, &grant(THIRD)), Err(Refusal::Storage));
    drop(db);
    let mut db = write(dir.path());
    assert_eq!(history(&db), before);
    assert_eq!(events(&db), 3);
    assert!(!decide(&mut db, UNDO).unwrap().replayed);
    assert_eq!(
        decide(
            &mut db,
            Decision {
                operation: UNDO.operation,
                ..RETIRE
            }
        ),
        Err(Refusal::Mismatch)
    );
    for sql in [
        "DELETE FROM events",
        "UPDATE events SET head=NULL",
        "INSERT OR REPLACE INTO events SELECT * FROM events",
    ] {
        assert!(db.execute_batch(sql).is_err());
    }
    assert_eq!(events(&db), 4);
}

#[test]
fn competing_retractions_replacements_and_retirements_serialize() {
    for rival in ["retract", "replace", "retire", "duplicate"] {
        let dir = prepared();
        let start = Barrier::new(2);
        let outcomes = std::thread::scope(|scope| {
            let jobs = [false, true].map(|other| {
                let (dir, start) = (&dir, &start);
                scope.spawn(move || {
                    let mut db = write(dir.path());
                    start.wait();
                    match (other, rival) {
                        (true, "retract") => decide(
                            &mut db,
                            Decision {
                                operation: "other-undo",
                                ..UNDO
                            },
                        ),
                        (true, "replace") => apply(&mut db, THIRD, &grant(THIRD)),
                        (true, "retire") => decide(
                            &mut db,
                            Decision {
                                target: "a1",
                                ..RETIRE
                            },
                        ),
                        _ => decide(&mut db, UNDO),
                    }
                })
            });
            jobs.map(|j| j.join().unwrap())
        });
        assert_eq!(
            outcomes
                .iter()
                .filter(|r| matches!(r,Ok(o) if !o.replayed))
                .count(),
            1
        );
        if rival == "duplicate" {
            let [a, b] = outcomes.map(|r| r.unwrap());
            assert_eq!(a.receipt, b.receipt);
            assert_ne!(a.replayed, b.replayed);
        } else {
            assert_eq!(
                outcomes
                    .iter()
                    .filter(|r| **r == Err(Refusal::Stale))
                    .count(),
                1
            );
        }
        let db = read(dir.path());
        assert_eq!(events(&db), 4);
        let rows = history(&db);
        let active: Vec<_> = rows
            .iter()
            .filter(|row| row.1 == "active" && row.0.starts_with('a'))
            .collect();
        assert_eq!(active.len(), 1);
        let expected = match (rows[0].1.as_str(), rows[1].1.as_str()) {
            ("retired", "active") => "a2",
            ("active", "retracted") => "a1",
            ("superseded", "superseded") => "a3",
            _ => panic!("inconsistent result"),
        };
        assert_eq!(active[0].0, expected);
    }
}

#[test]
fn historical_snapshot_and_pinned_read_do_not_overwrite_a_later_retraction() {
    let dir = prepared();
    let mut db = write(dir.path());
    db.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    let reader = read(dir.path());
    reader.execute_batch("BEGIN").unwrap();
    let prior = inspect(&reader, "alpha");
    assert_eq!(prior, json!({"selected":[["a2","json"]]}));
    let copy = TempDir::new().unwrap();
    let mut image = Connection::open(copy.path().join("experiment.db")).unwrap();
    rusqlite::backup::Backup::new(&db, &mut image)
        .unwrap()
        .run_to_completion(32, std::time::Duration::from_millis(1), None)
        .unwrap();
    drop(image);
    let original = decide(&mut db, UNDO).unwrap();
    assert_eq!(inspect(&reader, "alpha"), prior);
    reader.execute_batch("COMMIT").unwrap();
    assert_eq!(
        inspect(&reader, "alpha"),
        json!({"selected":[["a1","csv"]]})
    );
    let old = read(copy.path());
    assert_eq!(inspect(&old, "alpha"), prior);
    assert_eq!(events(&old), 3);
    assert_eq!(events(&reader), 4);
    assert_eq!(history(&reader)[1].1, "retracted");
    assert_eq!(decide(&mut db, UNDO).unwrap().receipt, original.receipt);
    assert_eq!(events(&reader), 4);
}

#[test]
fn storage_refuses_ancestor_skip_even_without_the_transition_helper() {
    let dir = prepared();
    let mut db = write(dir.path());
    commit(&mut db, THIRD);
    let before = history(&db);
    for (kind, target, head) in [
        ("retract", "a3", "a1"),
        ("retire", "a3", "a2"),
        ("retract", "a2", "a1"),
    ] {
        assert!(
            db.execute(
                "INSERT INTO events VALUES('bad','alpha-export',4,?1,?2,?3,'{}','{}')",
                [kind, target, head]
            )
            .is_err()
        );
    }
    assert_eq!(history(&db), before);
    assert_eq!(events(&db), 4);
}

#[path = "witness.rs"]
mod witness;
