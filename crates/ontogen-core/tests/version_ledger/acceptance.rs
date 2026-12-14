use super::*;

#[test]
fn unchanged_history_cannot_certify_eligibility() {
    let dir = prepared();
    let mut db = write(dir.path());
    decide(&mut db, UNDO).unwrap();
    let reference = Witness::observe(&db);
    let before = reference.assess(&journal(&db));
    let alpha = task(&db, "alpha/new", None).unwrap();
    let beta = task(&db, "beta/new", None).unwrap();
    assert_eq!(alpha, json!({"selected":[["a1","csv"]]}));
    assert_eq!(before["freshness"], "MATCH");
    db.execute("INSERT INTO exclusions VALUES('a1','quarantined')", [])
        .unwrap();
    let after = reference.assess(&journal(&db));
    assert_eq!(before, after);
    assert_eq!(
        task(&db, "alpha/new", None).unwrap(),
        json!({"selected":[]})
    );
    assert_eq!(
        task(&db, "alpha/new", Some("a1")),
        Err(Refusal::Unauthorized)
    );
    assert_eq!(task(&db, "beta/new", None).unwrap(), beta);
    assert_eq!(after["automatic_delivery"], false);
}

#[test]
fn three_lineages_replay_old_snapshot_and_new_retraction() {
    let dir = prepared();
    let mut db = write(dir.path());
    let gamma = Change {
        operation: "learn-g",
        lineage: "gamma",
        version: "g1",
        ..B
    };
    commit(&mut db, gamma);
    let pre_retraction = snapshot(&db);
    let outcome = decide(&mut db, UNDO).unwrap();
    let partial = snapshot(&db);
    commit(&mut db, B2);
    let witness = Witness::observe(&db);
    let latest = witness.assess(&journal(&db));
    assert_eq!(latest["freshness"], "MATCH");
    assert_eq!(latest["lineages"]["gamma"]["head"], "g1");
    assert_eq!(
        task(&db, "alpha/x", None).unwrap(),
        json!({"selected":[["a1","csv"]]})
    );
    assert_eq!(task(&db, "beta/x", None).unwrap()["selected"], Value::Null);
    let historical = read(pre_retraction.path());
    assert_eq!(
        task(&historical, "alpha/x", None).unwrap(),
        json!({"selected":[["a2","json"]]})
    );
    let older = witness.assess(&journal(&historical));
    assert_eq!(older["lineages"][A.lineage]["freshness"], "STALE");
    assert_eq!(older["disposition"], "WITHHOLD");
    let mixed = witness.assess(&journal(&read(partial.path())));
    for (line, state) in [
        (A.lineage, "MATCH"),
        (B.lineage, "STALE"),
        ("gamma", "MATCH"),
    ] {
        assert_eq!(mixed["lineages"][line]["freshness"], state);
    }
    assert_eq!(mixed["disposition"], "WITHHOLD");
    let repeated = decide(&mut db, UNDO).unwrap();
    assert!(repeated.replayed);
    assert_eq!(repeated.receipt, outcome.receipt);
    assert_eq!(witness.assess(&journal(&db)), latest);
}

#[test]
fn origin_change_and_cyclic_predecessor_replay() {
    let dir = prepared();
    let db = read(dir.path());
    let reference = Witness::observe(&db);
    for field in ["origin_sha256", "predecessor"] {
        let mut data = journal(&db);
        let event = data.iter_mut().find(|e| e.target == "a2").unwrap();
        let mut req: Value = serde_json::from_str(&event.request).unwrap();
        let mut receipt: Value = serde_json::from_str(&event.receipt).unwrap();
        req[field] = if field == "predecessor" {
            json!("a2")
        } else {
            json!(sha("changed"))
        };
        event.request = req.to_string();
        receipt["digest"] = json!(sha(&event.request));
        event.receipt = receipt.to_string();
        let verdict = reference.assess(&data);
        assert_eq!(verdict["disposition"], "WITHHOLD");
        if field == "predecessor" {
            assert_eq!(verdict["transition"], "INVALID");
        } else {
            assert_eq!(verdict["freshness"], "DIVERGENT");
        }
    }
}

#[test]
fn operation_and_grant_boundaries() {
    let dir = setup();
    let mut db = write(dir.path());
    assert!(history(&db).is_empty());
    for bad in ["", "denied", "cancelled", "expired"] {
        assert_eq!(apply(&mut db, A, bad), Err(Refusal::Unauthorized));
    }
    assert_eq!(events(&db), 0);
    let original = commit(&mut db, A);
    for altered in [
        Change { expected: 1, ..A },
        Change { scope: "beta", ..A },
        Change { origin: "f2", ..A },
        Change {
            instruction: "changed",
            ..A
        },
        Change {
            format: "json",
            ..A
        },
        Change {
            lineage: "gamma",
            ..A
        },
    ] {
        assert_eq!(
            apply(&mut db, altered, &grant(altered)),
            Err(Refusal::Mismatch)
        );
    }
    assert_eq!(commit(&mut db, A).receipt, original.receipt);
    assert_eq!(events(&db), 1);
}
