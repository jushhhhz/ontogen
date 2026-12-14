use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

const B2: Change = Change {
    operation: "replace-b",
    lineage: B.lineage,
    scope: B.scope,
    version: "b2",
    previous: Some("b1"),
    ..NEXT
};

#[derive(Clone)]
struct Event {
    line: String,
    revision: i64,
    operation: String,
    action: String,
    target: String,
    head: Option<String>,
    request: String,
    receipt: String,
}

fn journal(db: &Connection) -> Vec<Event> {
    db.prepare(
        "SELECT lineage,revision,operation,action,target,head,request,receipt
        FROM events ORDER BY lineage,revision",
    )
    .unwrap()
    .query_map([], |r| {
        Ok(Event {
            line: r.get(0)?,
            revision: r.get(1)?,
            operation: r.get(2)?,
            action: r.get(3)?,
            target: r.get(4)?,
            head: r.get(5)?,
            request: r.get(6)?,
            receipt: r.get(7)?,
        })
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[derive(Default)]
struct Line {
    head: Option<String>,
    parents: BTreeMap<String, Option<String>>,
    terminal: BTreeSet<String>,
    chain: Vec<String>,
}

impl Line {
    fn append(&mut self, e: &Event) -> std::result::Result<(), &'static str> {
        if e.revision != self.chain.len() as i64 + 1 {
            return Err("gap");
        }
        let req: Value = serde_json::from_str(&e.request).map_err(|_| "request")?;
        let receipt: Value = serde_json::from_str(&e.receipt).map_err(|_| "receipt")?;
        if req["workspace"] != "disposable"
            || req["generation"] != "fixture-1"
            || req["lineage"] != e.line
            || req["expected_revision"] != e.revision - 1
            || req["version"] != e.target
            || req["action"] != e.action
            || receipt["digest"] != sha(&e.request)
            || receipt["operation"] != e.operation
            || receipt["lineage"] != e.line
            || receipt["revision"] != e.revision
        {
            return Err("binding");
        }
        let previous = self.head.clone();
        let target = &e.target;
        let current = previous.as_ref() == Some(target);
        let expected = match e.action.as_str() {
            "activate" | "replace" => {
                if (e.action == "activate") != self.chain.is_empty()
                    || (e.action == "replace" && previous.is_none())
                    || req["predecessor"] != json!(previous)
                    || receipt["superseded"] != json!(previous)
                    || receipt["version"] != *target
                    || req["authorization"] != format!("fixture-grant-{target}")
                    || self.parents.contains_key(target)
                {
                    return Err("invalid creation");
                }
                self.parents.insert(target.clone(), previous.clone());
                Some(target.clone())
            }
            "retire" | "retract" => {
                if !self.parents.contains_key(target)
                    || !self.terminal.insert(target.clone())
                    || receipt["target"] != *target
                    || receipt["action"] != e.action
                    || req["authorization"] != format!("fixture-{}-{target}", e.action)
                {
                    return Err("invalid decision");
                }
                let next = if e.action == "retire" {
                    if current { None } else { previous.clone() }
                } else {
                    if !current {
                        return Err("stale retraction");
                    }
                    let parent = self.parents[target].clone().ok_or("initial version")?;
                    let excluded = match receipt["external_exclusion"].as_str() {
                        Some("orphan" | "quarantined" | "scope_mismatch" | "approval_revoked") => {
                            true
                        }
                        None if receipt["external_exclusion"].is_null() => false,
                        _ => return Err("unknown exclusion"),
                    };
                    (!self.terminal.contains(&parent) && !excluded).then_some(parent)
                };
                if receipt.get("head") != Some(&json!(next))
                    || receipt["owner_review"] != (e.action == "retract" && next.is_none())
                {
                    return Err("invalid restoration");
                }
                next
            }
            _ => return Err("unknown action"),
        };
        if expected != e.head {
            return Err("invalid head");
        }
        let entry = json!([
            "disposable",
            "fixture-1",
            e.line,
            e.revision,
            self.chain.last(),
            e.operation,
            e.action,
            e.target,
            previous,
            expected,
            sha(&e.request),
            sha(&e.receipt)
        ]);
        self.chain.push(sha(entry.to_string()));
        self.head = expected;
        Ok(())
    }
}

fn replay(events: &[Event]) -> std::result::Result<BTreeMap<String, Line>, &'static str> {
    let mut lines = BTreeMap::<String, Line>::new();
    let mut ops = BTreeSet::new();
    let mut versions = BTreeSet::new();
    for e in events {
        if !ops.insert(&e.operation) {
            return Err("duplicate operation");
        }
        if matches!(e.action.as_str(), "activate" | "replace") && !versions.insert(&e.target) {
            return Err("duplicate version");
        }
        lines.entry(e.line.clone()).or_default().append(e)?;
    }
    Ok(lines)
}

// Only the accepted source can advance this fixture. Review never rewrites it.
struct Witness {
    dir: TempDir,
    pin: String,
}
impl Witness {
    fn observe(db: &Connection) -> Self {
        let lines = replay(&journal(db)).unwrap();
        let chains: BTreeMap<_, _> = lines
            .into_iter()
            .map(|(name, line)| (name, line.chain))
            .collect();
        let dir = TempDir::new().unwrap();
        let bytes = serde_json::to_vec(&chains).unwrap();
        fs::write(dir.path().join("chains.json"), &bytes).unwrap();
        Self {
            dir,
            pin: sha(bytes),
        }
    }

    fn assess(&self, events: &[Event]) -> Value {
        let mut report = json!({"freshness":"UNVERIFIED","transition":"INVALID",
            "disposition":"WITHHOLD","automatic_delivery":false,"lineages":{}});
        let lines = match replay(events) {
            Ok(lines) => lines,
            Err(reason) => {
                report["reason"] = json!(reason);
                return report;
            }
        };
        report["transition"] = json!("VALID");
        let Ok(bytes) = fs::read(self.dir.path().join("chains.json")) else {
            return report;
        };
        if sha(&bytes) != self.pin {
            return report;
        }
        let trusted: BTreeMap<String, Vec<String>> = serde_json::from_slice(&bytes).unwrap();
        let names: BTreeSet<_> = trusted.keys().chain(lines.keys()).collect();
        let mut states = BTreeSet::new();
        for name in names {
            let observed = lines
                .get(name)
                .map(|l| l.chain.as_slice())
                .unwrap_or_default();
            let known = trusted.get(name).map(Vec::as_slice).unwrap_or_default();
            let state = if observed == known {
                "MATCH"
            } else if known.starts_with(observed) {
                "STALE"
            } else if observed.starts_with(known) {
                "AHEAD_UNVERIFIED"
            } else {
                "DIVERGENT"
            };
            states.insert(state);
            report["lineages"][name] = json!({"freshness":state,"revision":observed.len(),
                "reference_revision":known.len(),"head":lines.get(name).and_then(|l|l.head.as_ref())});
        }
        let overall = if states.contains("DIVERGENT") {
            "DIVERGENT"
        } else if states.contains("AHEAD_UNVERIFIED") {
            "AHEAD_UNVERIFIED"
        } else if states.contains("STALE") {
            "STALE"
        } else {
            "MATCH"
        };
        report["freshness"] = json!(overall);
        if overall == "MATCH" {
            report["disposition"] = json!("VERIFIED_FOR_INSPECTION");
        }
        report
    }
}

fn snapshot(db: &Connection) -> TempDir {
    let copy = TempDir::new().unwrap();
    let mut dst = Connection::open(copy.path().join("experiment.db")).unwrap();
    rusqlite::backup::Backup::new(db, &mut dst)
        .unwrap()
        .run_to_completion(32, std::time::Duration::from_millis(1), None)
        .unwrap();
    copy
}

#[test]
fn identical_guidance_distinguishes_retraction_from_rollback() {
    let dir = setup();
    let mut db = write(dir.path());
    for item in [A, B, B2] {
        commit(&mut db, item);
    }
    let old = snapshot(&db);
    let old_witness = Witness::observe(&db);
    commit(&mut db, NEXT);
    let receipt = decide(&mut db, UNDO).unwrap();
    let reference = Witness::observe(&db);
    assert_eq!(decide(&mut db, UNDO).unwrap().receipt, receipt.receipt);
    drop(db);
    let restored = read(dir.path());
    let rolled = read(old.path());
    for scope in ["alpha", "beta"] {
        assert_eq!(inspect(&restored, scope), inspect(&rolled, scope));
    }
    let current = reference.assess(&journal(&restored));
    let stale = reference.assess(&journal(&rolled));
    assert_eq!(current["freshness"], "MATCH");
    assert_eq!(current["lineages"][A.lineage]["revision"], 3);
    assert_eq!(current["lineages"][A.lineage]["head"], "a1");
    assert_eq!(stale["lineages"][A.lineage]["head"], "a1");
    assert_eq!(stale["lineages"][A.lineage]["revision"], 1);
    assert_eq!(stale["lineages"][B.lineage]["freshness"], "MATCH");
    assert_eq!(stale["freshness"], "STALE");
    assert_eq!(stale["disposition"], "WITHHOLD");
    assert_eq!(
        old_witness.assess(&journal(&restored))["freshness"],
        "AHEAD_UNVERIFIED"
    );
    // Losing the newer reference too still hides a complete rollback.
    assert_eq!(old_witness.assess(&journal(&rolled))["freshness"], "MATCH");
}

#[test]
fn unrelated_beta_rollback_cannot_hide_behind_valid_alpha_restoration() {
    let dir = prepared();
    let mut db = write(dir.path());
    decide(&mut db, UNDO).unwrap();
    let partial = snapshot(&db);
    commit(&mut db, B2);
    let reference = Witness::observe(&db);
    let old = read(partial.path());
    assert_eq!(inspect(&old, "alpha"), inspect(&db, "alpha"));
    assert_ne!(inspect(&old, "beta"), inspect(&db, "beta"));
    let r = reference.assess(&journal(&old));
    assert_eq!(r["lineages"][A.lineage]["freshness"], "MATCH");
    assert_eq!(r["lineages"][B.lineage]["freshness"], "STALE");
    assert_eq!(r["freshness"], "STALE");
    let mut missing = journal(&db);
    missing.retain(|e| e.line != B.lineage);
    assert_eq!(reference.assess(&missing)["freshness"], "STALE");
    let before = journal(&db);
    commit(
        &mut db,
        Change {
            expected: 3,
            previous: Some("a1"),
            ..THIRD
        },
    );
    let new = Witness::observe(&db);
    assert_eq!(new.assess(&before)["freshness"], "STALE");
    let r = new.assess(&journal(&db));
    assert_eq!(r["freshness"], "MATCH");
    assert_eq!(r["lineages"][A.lineage]["head"], "a3");
    assert_eq!(r["lineages"][B.lineage]["head"], "b2");
}

#[test]
fn retired_predecessors_cannot_be_skipped_or_reactivated() {
    for depth in 1..=3 {
        let dir = prepared();
        let mut db = write(dir.path());
        match depth {
            1 => {
                decide(&mut db, RETIRE).unwrap();
            }
            2 => {
                decide(
                    &mut db,
                    Decision {
                        target: "a1",
                        ..RETIRE
                    },
                )
                .unwrap();
                decide(
                    &mut db,
                    Decision {
                        revision: 3,
                        ..UNDO
                    },
                )
                .unwrap();
            }
            _ => {
                commit(&mut db, THIRD);
                decide(
                    &mut db,
                    Decision {
                        revision: 3,
                        ..RETIRE
                    },
                )
                .unwrap();
                decide(
                    &mut db,
                    Decision {
                        target: "a3",
                        revision: 4,
                        ..UNDO
                    },
                )
                .unwrap();
            }
        }
        let reference = Witness::observe(&db);
        let mut records = journal(&db);
        let result = reference.assess(&records);
        assert_eq!(result["freshness"], "MATCH");
        assert!(result["lineages"][A.lineage]["head"].is_null());
        assert_eq!(result["lineages"][B.lineage]["head"], "b1");
        let last = records
            .iter_mut()
            .rev()
            .find(|e| e.line == A.lineage)
            .unwrap();
        last.head = Some("a1".into());
        let forged = reference.assess(&records);
        assert_eq!(forged["transition"], "INVALID");
        assert_eq!(forged["disposition"], "WITHHOLD");
    }
}

#[test]
fn incomplete_forked_and_unwitnessed_histories_are_withheld() {
    let dir = prepared();
    let mut db = write(dir.path());
    let fork = snapshot(&db);
    decide(&mut db, UNDO).unwrap();
    let reference = Witness::observe(&db);
    let mut other = write(fork.path());
    decide(&mut other, RETIRE).unwrap();
    let divergent = reference.assess(&journal(&other));
    assert_eq!(divergent["transition"], "VALID");
    assert_eq!(divergent["freshness"], "DIVERGENT");
    let mut gap = journal(&db);
    gap.remove(1);
    assert_eq!(reference.assess(&gap)["reason"], "gap");
    let mut forged = journal(&db);
    forged[2].head = Some("a2".into());
    assert_eq!(reference.assess(&forged)["reason"], "invalid head");
    let mut duplicate = journal(&db);
    duplicate.push(duplicate[2].clone());
    assert_eq!(
        reference.assess(&duplicate)["reason"],
        "duplicate operation"
    );
    let path = reference.dir.path().join("chains.json");
    fs::write(&path, b"{}").unwrap();
    assert_eq!(reference.assess(&journal(&db))["freshness"], "UNVERIFIED");
    fs::remove_file(path).unwrap();
    let missing = reference.assess(&journal(&db));
    assert_eq!(missing["disposition"], "WITHHOLD");
    assert_eq!(missing["automatic_delivery"], false);
}

#[test]
fn witnessed_exclusion_is_bound_to_the_retraction() {
    let dir = prepared();
    let mut db = write(dir.path());
    db.execute("INSERT INTO exclusions VALUES('a1','quarantined')", [])
        .unwrap();
    decide(&mut db, UNDO).unwrap();
    let reference = Witness::observe(&db);
    let mut log = journal(&db);
    let r = reference.assess(&log);
    assert_eq!(r["freshness"], "MATCH");
    assert!(r["lineages"][A.lineage]["head"].is_null());
    let retraction = log.iter_mut().find(|e| e.action == "retract").unwrap();
    let mut receipt: Value = serde_json::from_str(&retraction.receipt).unwrap();
    receipt["external_exclusion"] = Value::Null;
    receipt["owner_review"] = json!(false);
    receipt["head"] = json!("a1");
    retraction.head = Some("a1".into());
    retraction.receipt = receipt.to_string();
    let forged = reference.assess(&log);
    assert_eq!(forged["freshness"], "DIVERGENT");
    assert_eq!(forged["disposition"], "WITHHOLD");
}

#[path = "acceptance.rs"]
mod acceptance;

#[path = "preflight.rs"]
mod preflight;
