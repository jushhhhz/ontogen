use super::*;

const EPOCH: &str = "fixture-lineage-1";

fn digest(value: &Value) -> String {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("projection.json");
    fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    file_sha256(&path).unwrap()
}

fn active(state: &Value) -> Option<&str> {
    let mut active = state["versions"]
        .as_array()?
        .iter()
        .filter(|v| v["status"] == "active");
    let id = active.next()?["id"].as_str()?;
    (active.next().is_none() && !id.is_empty()).then_some(id)
}

// The independent witness observes the live fixture before any package is replayed.
struct Witness {
    dir: TempDir,
    entries: Vec<Value>,
}
impl Witness {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            entries: vec![],
        }
    }
    fn path(&self) -> PathBuf {
        self.dir.path().join("head.json")
    }
    fn observe(&mut self, state: &Value) {
        let revision = self.entries.len();
        let predecessor = self.entries.last().map(|v| digest(v));
        let id = active(state).unwrap();
        for old in &self.entries {
            assert!(
                state["versions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v["id"] == old["active"] && v["status"] == "retired")
            );
        }
        self.entries
            .push(json!({"revision":revision,"previous":predecessor,
            "active":id,"state":digest(state)}));
        self.persist();
    }
    fn persist(&self) {
        let head = json!({"workspace":"fixture-a","epoch":EPOCH,"revision":self.entries.len()-1,
            "entries":self.entries,"tip":digest(self.entries.last().unwrap())});
        fs::write(self.path(), head.to_string()).unwrap();
    }
}

fn validated_entries(head: &Value) -> Option<&[Value]> {
    let entries = head["entries"].as_array()?;
    if head["revision"] != entries.len().checked_sub(1)? || head["tip"] != digest(entries.last()?) {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut previous = Value::Null;
    for (index, entry) in entries.iter().enumerate() {
        let id = entry["active"].as_str()?;
        if entry["revision"] != index
            || entry["previous"] != previous
            || id.is_empty()
            || !seen.insert(id)
            || entry["state"].as_str()?.len() != 64
        {
            return None;
        }
        previous = json!(digest(entry));
    }
    Some(entries)
}

pub(super) fn compare(
    report: &mut Value,
    observed: &Value,
    trust: &Value,
    evidence: &Path,
    reference: &Path,
) {
    report["package_age"] = json!("UNKNOWN");
    let retired: Vec<_> = observed["versions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["status"] == "retired")
        .map(|v| v["id"].clone())
        .collect();
    report["excluded"] = json!(retired);
    let Some(head) = load(reference) else { return };
    if head["workspace"] != trust["workspace"] {
        report["status"] = json!("REJECTED");
        report["reason"] = json!("foreign_head");
        return;
    }
    if head["epoch"] != EPOCH {
        report["freshness"] = json!("LINEAGE_REVIEW");
        return;
    }
    let Some(entries) = validated_entries(&head) else {
        return;
    };
    let last = entries.len() - 1;
    report["reference_revision"] = json!(last);
    report["excluded"] = json!(
        entries[..last]
            .iter()
            .map(|e| &e["active"])
            .collect::<Vec<_>>()
    );
    let exclusions = report["excluded"].as_array_mut().unwrap();
    for id in retired {
        if !exclusions.contains(&id) {
            exclusions.push(id);
        }
    }
    let fingerprint = digest(observed);
    let Some(base) = entries.iter().position(|e| e["state"] == fingerprint) else {
        report["freshness"] = json!("DIVERGENT");
        return;
    };
    report["snapshot_revision"] = json!(base);
    report["package_age"] = json!(if base == last { "MATCH" } else { "STALE" });
    let path = evidence.join("history.json");
    let Some(h) = load(&path) else { return };
    if file_sha256(&path).ok().as_deref() != trust["history_sha"].as_str()
        || h["base"] != trust["digest"]
        || h["workspace"] != head["workspace"]
        || h["epoch"] != head["epoch"]
        || h["complete"] != true
        || h["start"] != base
    {
        return;
    }
    let Some(events) = h["events"].as_array() else {
        return;
    };
    if h["head"] != base + events.len() {
        return;
    }
    let Some(mut current) = active(observed) else {
        return;
    };
    if entries[base]["active"] != current {
        return;
    }
    let mut seen = std::collections::BTreeSet::new();
    seen.insert(current);
    for (offset, event) in events.iter().enumerate() {
        let revision = base + offset + 1;
        let Some(next) = event["replacement"].as_str() else {
            return;
        };
        if event["revision"] != revision
            || event["retired"] != current
            || next.is_empty()
            || !seen.insert(next)
        {
            return;
        }
        if let Some(expected) = entries.get(revision) {
            if expected["active"] != next || expected["state"] != event["state"] {
                report["freshness"] = json!("DIVERGENT");
                return;
            }
        }
        current = next;
    }
    let end = base + events.len();
    report["history_revision"] = json!(end);
    if end < last {
        report["freshness"] = json!("STALE");
        return;
    }
    if end > last {
        report["freshness"] = json!("AHEAD_UNVERIFIED");
        return;
    }
    report["freshness"] = json!("MATCH");
    report["latest"] = json!(current);
    if base < last {
        report["later_corrections"] = json!([current]);
        report["status"] = json!("RECONCILIATION_REQUIRED");
    } else {
        report["status"] = json!("VERIFIED_FOR_INSPECTION");
    }
}

fn history(case: &mut Case, start: usize, events: &[Value]) {
    let path = case.evidence.path().join("history.json");
    let h = json!({"workspace":"fixture-a","epoch":EPOCH,"base":case.trust["digest"],
        "start":start,"head":start+events.len(),"events":events,"complete":true});
    fs::write(&path, h.to_string()).unwrap();
    case.trust["history_sha"] = json!(file_sha256(&path).unwrap());
}

fn replay(case: &Case, w: &Witness) -> Value {
    let before = files(w.dir.path());
    let r = case.review(Some(&w.path()));
    assert_eq!(before, files(w.dir.path()));
    assert_eq!(r["automatic_delivery"], false);
    if r["freshness"] != "MATCH" {
        assert_ne!(r["status"], "VERIFIED_FOR_INSPECTION");
        assert!(r["latest"].is_null());
    }
    r
}

#[test]
fn rollback_and_successive_corrections_across_processes() {
    let mut src = Source::new();
    let mut w = Witness::new();
    let a = logical(src.tmp.path());
    w.observe(&a);
    let mut old = Case::new(src.capture(|| Ok(())).unwrap(), a);
    history(&mut old, 0, &[]);
    let old_head = fs::read(w.path()).unwrap();
    src.advance();
    let b = logical(src.tmp.path());
    w.observe(&b);
    let mut middle = Case::new(src.capture(|| Ok(())).unwrap(), b.clone());
    history(&mut middle, 1, &[]);
    let first =
        json!({"revision":1,"retired":src.first,"replacement":src.active,"state":digest(&b)});
    let r = src.tmp.path();
    ok(r, &["memory", "retire", &src.active]);
    let newest = seed(r, "generation C", "*", Some("csv"));
    let c = logical(r);
    w.observe(&c);
    let second = json!({"revision":2,"retired":src.active,"replacement":newest,"state":digest(&c)});
    let mut current = Case::new(fixture(r, true), c);
    history(&mut current, 2, &[]);
    let excluded = json!([src.first, src.active]);
    drop(src);
    let positive = replay(&current, &w);
    assert_eq!(positive["freshness"], "MATCH");
    assert_eq!(positive["status"], "VERIFIED_FOR_INSPECTION");
    assert_eq!(positive["latest"], newest);
    for case in [&old, &middle] {
        let rolled = replay(case, &w);
        assert_eq!(rolled["package_age"], "STALE");
        assert_eq!(rolled["freshness"], "STALE");
        assert_eq!(rolled["excluded"], excluded);
    }
    history(&mut middle, 1, std::slice::from_ref(&second));
    assert_eq!(replay(&middle, &w)["latest"], newest);
    history(&mut old, 0, &[first.clone(), second.clone()]);
    let result = replay(&old, &w);
    assert_eq!(result["freshness"], "MATCH");
    assert_eq!(result["package_age"], "STALE");
    assert_eq!(result["status"], "RECONCILIATION_REQUIRED");
    assert_eq!(result["excluded"], excluded);
    assert_eq!(result["later_corrections"], json!([newest]));
    assert_eq!(replay(&old, &w), result);
    let mut fork = second.clone();
    fork["state"] = json!(digest(&json!("different content")));
    history(&mut old, 0, &[first.clone(), fork]);
    assert_eq!(replay(&old, &w)["freshness"], "DIVERGENT");
    history(&mut old, 0, &[second]);
    assert_eq!(replay(&old, &w)["freshness"], "UNVERIFIED");
    fs::remove_file(old.evidence.path().join("history.json")).unwrap();
    let missing = replay(&old, &w);
    assert_eq!(missing["excluded"], excluded);
    assert_eq!(missing["freshness"], "UNVERIFIED");
    let mut broken = load(&w.path()).unwrap();
    broken["entries"][1]["previous"] = Value::Null;
    fs::write(w.path(), broken.to_string()).unwrap();
    assert_eq!(replay(&current, &w)["freshness"], "UNVERIFIED");
    fs::remove_file(w.path()).unwrap();
    let absent = replay(&current, &w);
    assert_eq!(absent["freshness"], "UNVERIFIED");
    assert_eq!(absent["excluded"].as_array().unwrap().len(), 2);
    fs::write(w.path(), old_head).unwrap();
    history(&mut old, 0, &[first]);
    assert_eq!(replay(&old, &w)["freshness"], "AHEAD_UNVERIFIED");
    history(&mut old, 0, &[]);
    // Complete rollback of every reference is indistinguishable from the original state.
    assert_eq!(replay(&old, &w)["freshness"], "MATCH");
}

#[test]
fn missing_foreign_and_inconsistent_reference() {
    let src = Source::new();
    let a = logical(src.tmp.path());
    let mut w = Witness::new();
    w.observe(&a);
    let mut case = Case::new(src.capture(|| Ok(())).unwrap(), a);
    history(&mut case, 0, &[]);
    drop(src);
    let original = load(&w.path()).unwrap();
    for (field, value, reason) in [
        ("epoch", json!("other"), "LINEAGE_REVIEW"),
        ("revision", json!(999), "UNVERIFIED"),
        ("tip", json!("broken"), "UNVERIFIED"),
    ] {
        let mut h = original.clone();
        h[field] = value;
        fs::write(w.path(), h.to_string()).unwrap();
        assert_eq!(replay(&case, &w)["freshness"], reason);
    }
    let mut foreign = original;
    foreign["workspace"] = json!("foreign");
    fs::write(w.path(), foreign.to_string()).unwrap();
    assert_eq!(replay(&case, &w)["status"], "REJECTED");
    fs::remove_file(w.path()).unwrap();
    assert_eq!(replay(&case, &w)["freshness"], "UNVERIFIED");
    w.persist();
    let path = case.evidence.path().join("history.json");
    let mut inflated = load(&path).unwrap();
    inflated["head"] = json!(99);
    fs::write(&path, inflated.to_string()).unwrap();
    case.trust["history_sha"] = json!(file_sha256(&path).unwrap());
    assert_eq!(replay(&case, &w)["freshness"], "UNVERIFIED");
}
