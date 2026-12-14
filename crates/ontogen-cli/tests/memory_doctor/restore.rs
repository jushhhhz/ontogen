use super::*;

#[path = "freshness.rs"]
mod freshness;

const TASK: &[&str] = &[
    "--changed",
    "input",
    "--output-target",
    "reports/a",
    "--output-target",
    "other/b",
];
const ENTRY: &str = "recovery::snapshot::restore::reopen_in_child";

fn load(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn record(db: &Connection, sql: &str) -> Value {
    let mut stmt = db.prepare(sql).unwrap();
    Value::Array(
        stmt.query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|s| serde_json::from_str(&s.unwrap()).unwrap())
            .collect(),
    )
}

fn logical(root: &Path) -> Value {
    let reg = reader(&root.join(R));
    let mem = reader(&root.join(M));
    json!({
        "feedback":record(&reg,"SELECT json_array(id,kind,data) FROM events ORDER BY sequence"),
        "versions":record(&mem,"SELECT json_object('id',id,'origin',source_correction_id,
            'workflow',workflow,'scope',scope_globs_json,'family',incident_family_id,
            'instruction',instruction,'key',decision_key,'value',decision_value,'status',status)
            FROM memories LEFT JOIN memory_decisions ON memory_id=id ORDER BY id"),
        "behavior":shadow(root,TASK)["current"]
    })
}

fn stage(root: &Path, dest: &Path, trust: &Value) -> Result<bool, &'static str> {
    let file = root.join(MANIFEST);
    if file.is_symlink() || root.is_symlink() {
        return Err("manifest");
    }
    let digest = file_sha256(&file).map_err(|_| "manifest")?;
    if trust["digest"] != digest {
        return Err("digest");
    }
    let m = load(&file).ok_or("manifest")?;
    if m["workspace"] != "fixture-a"
        || trust["workspace"] != m["workspace"]
        || m["format"] != 1
        || m["validation"] != "fixture_only"
        || m["snapshot"] != trust["snapshot"]
    {
        return Err("identity");
    }
    let full = match m["product"].as_str() {
        Some("workspace") => true,
        Some("registry_only") => false,
        _ => return Err("product"),
    };
    let mut layout = vec![("registry", REG, R, Some(2))];
    if full {
        layout.extend([("standalone", MEM, M, Some(2)), ("blob", BLOB, ART, None)]);
    }
    let deps = if full {
        json!([{"from":MEM,"requires":BLOB}])
    } else {
        json!([])
    };
    let excluded = if full {
        json!([])
    } else {
        json!(["standalone", "artifacts"])
    };
    let items = m["components"].as_array().ok_or("inventory")?;
    if items.len() != layout.len()
        || m["dependencies"] != deps
        || m["excluded"] != excluded
        || m["external"] != json!([])
        || m["absent"] != json!([])
    {
        return Err("inventory");
    }
    for (dir, limit) in [
        ("", if full { 3 } else { 2 }),
        ("stores", if full { 2 } else { 1 }),
        ("artifacts", if full { 1 } else { 0 }),
    ] {
        if limit == 0 {
            continue;
        }
        let directory = root.join(dir);
        if directory.is_symlink()
            || fs::read_dir(directory).map_err(|_| "component")?.count() > limit
        {
            return Err("inventory");
        }
    }
    fs::create_dir(dest.join(".ontogen")).unwrap();
    for (item, (role, path, target, uv)) in items.iter().zip(layout) {
        let src = root.join(path);
        let dst = dest.join(target);
        if item["role"] != role
            || item["path"] != path
            || item["schema"] != json!(uv)
            || !src.symlink_metadata().is_ok_and(|m| m.is_file())
            || src.parent().unwrap().is_symlink()
        {
            return Err("component");
        }
        let bytes = fs::copy(src, &dst).map_err(|_| "copy")?;
        if item["bytes"] != bytes || item["sha256"] != file_sha256(&dst).map_err(|_| "hash")? {
            return Err("hash");
        }
        if let Some(schema) = uv {
            let db = reader(&dst);
            let version: i32 = db
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .map_err(|_| "schema")?;
            let result: String = db
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))
                .map_err(|_| "integrity")?;
            if version != schema || result != "ok" {
                return Err("integrity");
            }
            if path == REG {
                let end: i64 = db
                    .query_row("SELECT MAX(sequence) FROM events", [], |r| r.get(0))
                    .map_err(|_| "watermark")?;
                if m["registry_watermark"] != end {
                    return Err("watermark");
                }
            }
        }
    }
    Ok(full)
}

fn inspect(root: &Path, evidence: &Path) -> Result<Value, &'static str> {
    let trust = load(&evidence.join("trust.json")).ok_or("trust")?;
    let tmp = TempDir::new().unwrap();
    let dest = tmp.path();
    if !stage(root, dest, &trust)? {
        return Ok(json!({"status":"REGISTRY_ONLY","standalone":dest.join(M).exists()}));
    }
    let before = files(dest);
    let doctor = ok(dest, &["memory", "doctor"]);
    if doctor["flagged"] != 0 || doctor["repairs"] != 0 {
        return Err("links");
    }
    let observed = logical(dest);
    if observed != trust["baseline"] {
        return Err("logical_drift");
    }
    if before != files(dest) {
        return Err("mutation");
    }
    let mut report = json!({"status":"HISTORY_UNVERIFIED","behavior_match":true,
        "historical_delivery":observed["behavior"]["delivered"].as_array().unwrap().len(),
        "conflicts":observed["behavior"]["conflicts"].as_array().unwrap().len(),
        "override":observed["behavior"]["override"],"excluded":[],"later_corrections":[]});
    report["freshness"] = json!("UNVERIFIED");
    report["automatic_delivery"] = json!(false);
    if let Some(reference) = std::env::var_os("ONTOGEN_TEST_44H3C1_HEAD") {
        freshness::compare(
            &mut report,
            &observed,
            &trust,
            evidence,
            Path::new(&reference),
        );
        return Ok(report);
    }
    let versions = observed["versions"].as_array().unwrap();
    let later = trust["later_versions"].as_array().unwrap_or(versions);
    let known: Vec<_> = versions
        .iter()
        .filter(|v| {
            v["status"] == "active"
                && later
                    .iter()
                    .any(|row| row["id"] == v["id"] && row["status"] == "retired")
        })
        .map(|v| v["id"].clone())
        .collect();
    report["excluded"] = json!(known);
    let path = evidence.join("history.json");
    let Some(history) = load(&path) else {
        return Ok(report);
    };
    if file_sha256(&path).ok().as_deref() != trust["history_sha"].as_str()
        || history["workspace"] != trust["workspace"]
        || history["base"] != trust["digest"]
    {
        return Ok(report);
    }
    let Some(events) = history["events"].as_array() else {
        return Ok(report);
    };
    let mut excluded = vec![];
    let mut replacements = vec![];
    for (i, event) in events.iter().enumerate() {
        if event["revision"] != i + 1
            || !versions
                .iter()
                .any(|v| v["id"] == event["retired"] && v["status"] == "active")
            || excluded.contains(&event["retired"])
        {
            return Ok(report);
        }
        excluded.push(event["retired"].clone());
        if !known.contains(&event["retired"]) {
            return Ok(report);
        }
        if !event["replacement"].is_null() {
            let Some(id) = event["replacement"].as_str() else {
                return Ok(report);
            };
            let Some(later) = trust["later_versions"].as_array() else {
                return Ok(report);
            };
            if !later
                .iter()
                .any(|v| v["id"] == event["retired"] && v["status"] == "retired")
                || !later
                    .iter()
                    .any(|v| v["id"] == id && v["status"] == "active")
                || replacements.contains(&id)
            {
                return Ok(report);
            }
            if id.is_empty() || versions.iter().any(|v| v["id"] == id) {
                return Ok(report);
            }
            replacements.push(id);
            report["later_corrections"] = json!(replacements);
        }
    }
    let mut expected = versions.clone();
    for v in &mut expected {
        if excluded.contains(&v["id"]) {
            v["status"] = json!("retired");
        }
    }
    expected.extend(
        later
            .iter()
            .filter(|v| {
                v["id"]
                    .as_str()
                    .is_some_and(|id| replacements.contains(&id))
            })
            .cloned(),
    );
    if expected.len() != later.len() || !expected.iter().all(|v| later.contains(v)) {
        return Ok(report);
    }
    if history["head"] == events.len() && history["complete"] == true {
        report["status"] = json!(if excluded.is_empty() {
            "VERIFIED_FOR_INSPECTION"
        } else {
            "RECONCILIATION_REQUIRED"
        });
    }
    Ok(report)
}

#[test]
fn reopen_in_child() {
    if let Some(path) = std::env::var_os("ONTOGEN_TEST_44H3C_INPUT") {
        let evidence = std::env::current_dir().unwrap();
        let mut receipt = inspect(Path::new(&path), &evidence)
            .unwrap_or_else(|reason| json!({"status":"REJECTED","reason":reason}));
        receipt["published"] = json!(false);
        println!("RECEIPT {receipt}");
        return;
    }
    let mut src = Source::new();
    let baseline = logical(src.tmp.path());
    let pkg = src.capture(|| Ok(())).unwrap();
    src.advance();
    let later = logical(src.tmp.path());
    let old = src.first.clone();
    let new = src.active.clone();
    assert!(
        later["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == old && v["status"] == "retired")
    );
    assert_eq!(later["behavior"]["delivered"][0]["memory_id"], new);
    let event = json!({"revision":1,"retired":old,"replacement":new});
    let b = src.capture(|| Ok(())).unwrap();
    drop(src);
    let mut case = Case::new(pkg, baseline);
    let successor = later["versions"].clone();
    let current = Case::new(b, later);
    assert_eq!(current.run()["status"], "VERIFIED_FOR_INSPECTION");
    let same = case.run();
    assert_eq!(same["historical_delivery"], 2);
    assert_eq!(same["status"], "VERIFIED_FOR_INSPECTION");
    case.trust["later_versions"] = successor;
    let stale = case.run();
    assert_eq!(stale["status"], "HISTORY_UNVERIFIED");
    assert_eq!(stale["excluded"], json!([old]));
    case.history(json!([event]), 1);
    let result = case.run();
    assert_eq!(result["status"], "RECONCILIATION_REQUIRED");
    assert_eq!(result["excluded"], json!([old]));
    assert_eq!(result["later_corrections"], json!([new]));
    assert_eq!(result, case.run());
    case.history(
        json!([{"revision":1,"retired":old,"replacement":"unknown"}]),
        1,
    );
    assert_eq!(case.run()["status"], "HISTORY_UNVERIFIED");
    case.history(json!([event]), 2);
    let gap = case.run();
    assert_eq!(gap["status"], "HISTORY_UNVERIFIED");
    assert_eq!(gap["excluded"], json!([old]));
    let hp = case.evidence.path().join("history.json");
    fs::write(&hp, b"{}").unwrap();
    assert_eq!(case.run()["status"], "HISTORY_UNVERIFIED");
    let foreign = json!({"workspace":"fixture-a","base":"another-capture","events":[],"head":0,"complete":true});
    fs::write(&hp, foreign.to_string()).unwrap();
    case.trust["history_sha"] = json!(file_sha256(&hp).unwrap());
    assert_eq!(case.run()["status"], "HISTORY_UNVERIFIED");
    fs::remove_file(case.evidence.path().join("history.json")).unwrap();
    assert_eq!(case.run()["excluded"], json!([old]));
    assert_eq!(case.run()["status"], "HISTORY_UNVERIFIED");
}

struct Case {
    package: TempDir,
    evidence: TempDir,
    trust: Value,
}

impl Case {
    fn new(pkg: Package, baseline: Value) -> Self {
        let snapshot = load(&pkg.dir.path().join(MANIFEST)).unwrap()["snapshot"].clone();
        let mut case = Self {
            package: pkg.dir,
            evidence: TempDir::new().unwrap(),
            trust: json!({"snapshot":snapshot,"workspace":"fixture-a","digest":pkg.expected_digest,"baseline":baseline}),
        };
        case.history(json!([]), 0);
        case
    }

    fn history(&mut self, events: Value, head: usize) {
        let path = self.evidence.path().join("history.json");
        let history = json!({"workspace":"fixture-a","base":self.trust["digest"],"events":events,"head":head,"complete":true});
        fs::write(&path, history.to_string()).unwrap();
        self.trust["history_sha"] = json!(file_sha256(&path).unwrap());
    }

    fn run(&self) -> Value {
        self.review(None)
    }

    fn review(&self, reference: Option<&Path>) -> Value {
        let e = self.evidence.path();
        fs::write(e.join("trust.json"), self.trust.to_string()).unwrap();
        let p = self.package.path();
        let before = (files(p), files(e));
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.env_remove("ONTOGEN_TEST_44H3C1_HEAD");
        if let Some(head) = reference {
            child.env("ONTOGEN_TEST_44H3C1_HEAD", head);
        }
        let out = child
            .current_dir(e)
            .env("ONTOGEN_TEST_44H3C_INPUT", p)
            .args(["--exact", ENTRY, "--nocapture"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(before, (files(p), files(e)));
        let stdout = String::from_utf8(out.stdout).unwrap();
        let line = stdout
            .lines()
            .find_map(|l| l.strip_prefix("RECEIPT "))
            .expect("missing receipt");
        assert!(!line.contains("PRIVATE") && !line.contains("generation A"));
        let receipt: Value = serde_json::from_str(line).unwrap();
        assert_eq!(receipt["published"], false);
        receipt
    }
}

#[test]
fn scoped_conflict_does_not_inherit_task_override() {
    let src = TempDir::new().unwrap();
    let broad = seed(src.path(), "PRIVATE", "*", Some("csv"));
    seed(src.path(), "PRIVATE", "reports/*", Some("json"));
    let mut args = TASK.to_vec();
    args.extend([
        "--memory-override",
        &broad,
        "--memory-override-path",
        "reports/a",
    ]);
    assert_eq!(
        shadow(src.path(), &args)["current"]["override"],
        "applicable"
    );
    let baseline = logical(src.path());
    assert_eq!(
        baseline["behavior"]["delivered"],
        json!([{"memory_id":broad,"target":2}])
    );
    let case = Case::new(fixture(src.path(), true), baseline);
    drop(src);
    let r = case.run();
    assert_eq!(r["status"], "VERIFIED_FOR_INSPECTION");
    assert_eq!(r["override"], "none");
    assert_eq!(r["conflicts"], 1);
    assert_eq!(r["historical_delivery"], 1);
}

#[test]
fn partial_foreign_damaged_and_divergent_inputs() {
    let src = Source::new();
    let r = src.tmp.path();
    let baseline = logical(r);
    let partial = Case::new(fixture(r, false), Value::Null);
    let mut case = Case::new(fixture(r, true), baseline.clone());
    let missing = Case::new(fixture(r, true), baseline.clone());
    let corrupt = Case::new(fixture(r, true), baseline.clone());
    let mut changed = vec![];
    for sql in [
        "UPDATE memories SET instruction='generation X'",
        "UPDATE memories SET scope_globs_json='[\"other/*\"]'",
        "UPDATE memory_decisions SET decision_value='json'",
    ] {
        let pkg = fixture(r, true);
        Connection::open(pkg.dir.path().join(MEM))
            .unwrap()
            .execute(sql, [])
            .unwrap();
        let updated = seal(pkg.dir, true, "g1", "s1");
        changed.push(Case::new(updated, baseline.clone()));
    }
    orphan(r, &src.first);
    let orphaned = Case::new(fixture(r, true), baseline);
    drop(src);
    let report = partial.run();
    assert_eq!(report["status"], "REGISTRY_ONLY");
    assert_eq!(report["standalone"], false);
    let stray = case.package.path().join("stores/extra");
    fs::write(&stray, b"unexpected").unwrap();
    assert_eq!(case.run()["reason"], "inventory");
    fs::remove_file(stray).unwrap();
    case.trust["workspace"] = json!("foreign");
    assert_eq!(case.run()["reason"], "identity");
    fs::remove_file(missing.package.path().join(BLOB)).unwrap();
    assert_eq!(missing.run()["reason"], "component");
    fs::write(corrupt.package.path().join(MEM), b"bad").unwrap();
    assert_eq!(corrupt.run()["reason"], "hash");
    assert_eq!(orphaned.run()["reason"], "links");
    for c in changed {
        assert_eq!(c.run()["reason"], "logical_drift");
    }
}
