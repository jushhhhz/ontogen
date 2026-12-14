//! 44H.6B. Test-only, disposable CLI databases. No publication path.
use super::*;
use rusqlite::OpenFlags;
use serde_json::json;
use std::collections::BTreeSet;

const REG: &str = ".ontogen/registry.sqlite3";
const MEM: &str = ".ontogen/standalone.sqlite3";
type Check<T> = Result<T, &'static str>;

fn reader(path: &Path) -> Check<Connection> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        if Path::new(&name)
            .try_exists()
            .map_err(|_| "inspection_failed")?
        {
            return Err("sidecar");
        }
    }
    let bytes = fs::read(path).map_err(|_| "missing_store")?;
    if bytes.get(18..20) != Some(&[1, 1]) {
        return Err("unsupported_format");
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "open_failed")?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY")
        .map_err(|_| "inspection_failed")?;
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(|_| "schema")?;
    if version != 2 {
        return Err("schema");
    }
    Ok(db)
}

fn events(db: &Connection) -> Check<BTreeMap<String, (String, String)>> {
    let mut stmt = db
        .prepare("SELECT id,kind,data FROM events")
        .map_err(|_| "schema")?;
    stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))
        .map_err(|_| "events")?
        .collect::<rusqlite::Result<_>>()
        .map_err(|_| "events")
}

fn inspect(root: &Path, candidate: &Path) -> Check<Value> {
    let staged = events(&reader(candidate)?)?;
    if !root
        .join(REG)
        .try_exists()
        .map_err(|_| "inspection_failed")?
    {
        if fs::read_dir(root)
            .map_err(|_| "inspection_failed")?
            .next()
            .is_none()
        {
            return Ok(
                json!({"status":"registry_only_empty","excludes":["standalone","artifacts","recipes"]}),
            );
        }
        return Err("missing_registry");
    }
    let current = events(&reader(&root.join(REG))?)?;
    let db = reader(&root.join(MEM))?;
    let dangling:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM memory_decisions d LEFT JOIN memories m ON m.id=d.memory_id WHERE m.id IS NULL OR d.decision_key!='export-format' OR d.decision_value NOT IN ('csv','json'))",[],|r|r.get(0)).map_err(|_|"schema")?;
    if dangling {
        return Err("decision_link");
    }
    let mut stmt = db
        .prepare("SELECT id,source_correction_id,workflow,status FROM memories")
        .map_err(|_| "schema")?;
    let mut rows = stmt.query([]).map_err(|_| "memories")?;
    let mut ids = BTreeSet::new();
    let mut affected = BTreeSet::new();
    let mut reasons = BTreeSet::new();
    let mut retired = 0;
    while let Some(row) = rows.next().map_err(|_| "memories")? {
        let field = |n: usize| row.get::<_, String>(n).map_err(|_| "memory_field");
        let (id, source, workflow, status) = (field(0)?, field(1)?, field(2)?, field(3)?);
        ids.insert(id.clone());
        match status.as_str() {
            "retired" => retired += 1,
            "active" => {}
            _ => return Err("status"),
        }
        let reason = match staged.get(&source) {
            None => "missing_origin",
            Some((kind, _)) if kind != "feedback" => "wrong_kind",
            Some((_, data)) => match serde_json::from_str::<Value>(data) {
                Err(_) => "invalid_feedback",
                Ok(v) if workflow.is_empty() || v["workflow"] != workflow => "workflow_mismatch",
                Ok(_) if current.get(&source) != staged.get(&source) => "origin_changed",
                _ => continue,
            },
        };
        reasons.insert(reason);
        affected.insert(id);
    }
    let mut impacts = 0;
    let mut runs = db
        .prepare("SELECT memory_ids_json FROM runs")
        .map_err(|_| "schema")?;
    let references = runs
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|_| "runs")?;
    for entry in references {
        let refs: Vec<String> =
            serde_json::from_str(&entry.map_err(|_| "runs")?).map_err(|_| "invalid_run")?;
        if refs.iter().any(|id| !ids.contains(id)) {
            return Err("dangling_run");
        }
        if refs.iter().any(|id| affected.contains(id)) {
            impacts += 1
        }
    }
    if current.iter().any(|(k, v)| staged.get(k) != Some(v)) {
        reasons.insert("registry_difference");
    }
    Ok(
        json!({"status":if reasons.is_empty(){"insufficient_evidence"}else{"incompatible"},
        "origins":if affected.is_empty(){"comparable_only"}else{"affected"},
        "reasons":reasons,"affected":affected.len(),"retired":retired,"affected_runs":impacts}),
    )
}

fn evaluate(root: &Path, candidate: &Path, between: impl FnOnce() -> bool) -> Value {
    let pin = || (files(root), files(candidate.parent().unwrap()));
    let before = pin();
    let mut report = inspect(root, candidate)
        .unwrap_or_else(|reason| json!({"status":"unavailable","reason":reason}));
    if !between() {
        report = json!({"status":"interrupted"})
    } else if before != pin() {
        report = json!({"status":"changed"})
    }
    json!({"product":"registry_only","inspection":report,"authorization":"unverified_legacy",
      "eligibility":"diagnostic_only","continuity":"unproven","publication_authorized":false,"mutation_performed":false})
}

struct Trial {
    live: TempDir,
    backup: TempDir,
    id: String,
}
impl Trial {
    fn new() -> Self {
        let live = TempDir::new().unwrap();
        let id = seed(live.path(), "PRIVATE", "alpha/*", Some("csv"));
        let t = Self {
            live,
            backup: TempDir::new().unwrap(),
            id,
        };
        ok(
            t.live.path(),
            &["backup", "--to", t.path().to_str().unwrap()],
        );
        t
    }
    fn path(&self) -> PathBuf {
        self.backup.path().join("candidate.db")
    }
    fn db(&self) -> Connection {
        Connection::open(self.live.path().join(MEM)).unwrap()
    }
    fn later(&self, scope: &str) -> String {
        seed(self.live.path(), "PRIVATE", scope, Some("json"))
    }
    fn change(&self, sql: &str) {
        Connection::open(self.path())
            .unwrap()
            .execute_batch(sql)
            .unwrap()
    }
    fn check(&self, status: &str) -> Value {
        let state = || (files(self.live.path()), files(self.backup.path()));
        let before = state();
        let report = evaluate(self.live.path(), &self.path(), || true);
        assert!(before == state(), "inspection mutated input");
        assert_eq!(report["publication_authorized"], false);
        assert_eq!(report["mutation_performed"], false);
        assert_eq!(report["authorization"], "unverified_legacy");
        assert!(!report.to_string().contains("PRIVATE"));
        assert_eq!(report["continuity"], "unproven");
        let r = &report["inspection"];
        assert_eq!(r["status"], status, "{r}");
        r.clone()
    }
    fn reason(&self, expected: &str) {
        let r = self.check("incompatible");
        assert!(
            r["reasons"].as_array().unwrap().contains(&json!(expected)),
            "{r}"
        );
    }
    fn retire(&self, id: &str) {
        ok(self.live.path(), &["memory", "retire", id]);
    }
    // Create an independent hypothetical pair for the real CLI diagnostic.
    fn projection(&self) -> (Value, Value) {
        let scratch = TempDir::new().unwrap();
        let root = scratch.path();
        fs::create_dir(root.join(".ontogen")).unwrap();
        fs::copy(self.path(), root.join(REG)).unwrap();
        fs::copy(self.live.path().join(MEM), root.join(MEM)).unwrap();
        let args = [
            "--output-target",
            "alpha/out",
            "--output-target",
            "beta/out",
        ];
        (shadow(self.live.path(), &args), shadow(root, &args))
    }
}

#[test]
fn a1_empty() {
    let mut t = Trial::new();
    t.live = TempDir::new().unwrap();
    assert_eq!(
        t.check("registry_only_empty")["excludes"],
        json!(["standalone", "artifacts", "recipes"])
    );
}
#[test]
fn a2_identical() {
    let t = Trial::new();
    assert_eq!(
        t.check("insufficient_evidence")["origins"],
        "comparable_only"
    );
    let (before, after) = t.projection();
    assert_eq!(before, after);
}
#[test]
fn a3_mem016() {
    let t = Trial::new();
    t.later("beta/*");
    t.reason("missing_origin");
    assert_eq!(
        doctor(t.live.path(), true)["origins"]["matching_legacy_origin"],
        2
    );
}
#[test]
fn a4_retired_origin() {
    let t = Trial::new();
    t.retire(&t.later("beta/*"));
    t.reason("missing_origin");
    assert_eq!(t.check("incompatible")["retired"], 1);
}
#[test]
fn a5_standalone_only() {
    let mut t = Trial::new();
    let root = TempDir::new().unwrap();
    fs::create_dir(root.path().join(".ontogen")).unwrap();
    fs::copy(t.live.path().join(MEM), root.path().join(MEM)).unwrap();
    t.live = root;
    assert_eq!(t.check("unavailable")["reason"], "missing_registry");
}
#[test]
fn b1_content() {
    let t = Trial::new();
    t.change("UPDATE events SET data=json_set(data,'$.summary','changed') WHERE kind='feedback'");
    t.reason("origin_changed");
    let (before, after) = t.projection();
    assert_eq!(before["current"], after["current"]);
}
#[test]
fn b2_kind() {
    let t = Trial::new();
    t.change("UPDATE events SET kind='candidate' WHERE kind='feedback'");
    t.reason("wrong_kind");
}
#[test]
fn b3_workflow() {
    let t = Trial::new();
    t.change("UPDATE events SET data=json_set(data,'$.workflow','foreign') WHERE kind='feedback'");
    t.reason("workflow_mismatch");
}
#[test]
fn b4_legacy() {
    let t = Trial::new();
    assert_eq!(
        doctor(t.live.path(), true)["origins"]["matching_legacy_origin"],
        1
    );
    t.check("insufficient_evidence");
}
#[test]
fn b5_invalid() {
    let t = Trial::new();
    t.change("UPDATE events SET data='bad' WHERE kind='feedback'");
    t.reason("invalid_feedback");
    let t = Trial::new();
    t.db().execute_batch("PRAGMA foreign_keys=OFF; INSERT INTO memory_decisions VALUES('absent','export-format','csv')").unwrap();
    assert_eq!(t.check("unavailable")["reason"], "decision_link");
}

#[test]
fn c1_unsafe_selection() {
    let t = Trial::new();
    let id = t.later("beta/*");
    t.reason("missing_origin");
    let (before, after) = t.projection();
    assert_eq!(before["current"], after["current"]);
    assert!(
        after["current"]["delivered"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["memory_id"] == id)
    );
    assert!(
        !after["compatibility"]["delivered"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["memory_id"] == id)
    );
}
#[test]
fn c2_retirement() {
    let t = Trial::new();
    t.retire(&t.id);
    assert_eq!(t.check("insufficient_evidence")["retired"], 1);
    let (before, after) = t.projection();
    assert_eq!(before["current"], after["current"]);
    assert_eq!(after["current"]["delivered"], json!([]));
}
#[test]
fn c3_conflict() {
    let t = Trial::new();
    t.later("alpha/*");
    t.reason("missing_origin");
    let (before, after) = t.projection();
    assert_eq!(before["compatibility"]["conflicts"][0]["target"], 1);
    assert_eq!(after["compatibility"]["conflicts"], json!([]));
    assert_eq!(after["compatibility"]["delivered"][0]["memory_id"], t.id);
}
#[test]
fn c4_run() {
    let t = Trial::new();
    let id = t.later("beta/*");
    t.db().execute("INSERT INTO runs VALUES('r','now','code-verification','model','recipe','rev',?1,'task',NULL,NULL,'prompt','{}','test','[]',0,0,NULL,0)",[json!([id]).to_string()]).unwrap();
    assert_eq!(t.check("incompatible")["affected_runs"], 1);
}
#[test]
fn c5_independent() {
    let t = Trial::new();
    t.later("beta/*");
    t.reason("missing_origin");
    let (before, after) = t.projection();
    for view in [before, after] {
        assert!(
            view["compatibility"]["delivered"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["target"] == 1 && r["memory_id"] == t.id)
        );
    }
}
#[test]
fn d1_wal() {
    let t = Trial::new();
    let db = Connection::open(t.live.path().join(REG)).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; PRAGMA wal_checkpoint(TRUNCATE)",
    )
    .unwrap();
    let main = || fs::read(t.live.path().join(REG)).unwrap();
    let before = main();
    db.execute_batch(
        "INSERT INTO events(id,kind,recorded_at,data) VALUES('new','feedback','now','{}')",
    )
    .unwrap();
    assert!(main() == before);
    assert!(
        t.live
            .path()
            .join(format!("{REG}-wal"))
            .metadata()
            .unwrap()
            .len()
            > 32
    );
    assert_eq!(t.check("unavailable")["reason"], "sidecar");
}
fn race(t: &Trial, reverse: bool) {
    let mut after = None;
    let row = || {
        t.db()
            .query_row(
                "SELECT status,retired_at,retired_reason FROM memories",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .unwrap()
    };
    let initial = row();
    let report = evaluate(t.live.path(), &t.path(), || {
        t.retire(&t.id);
        assert_eq!(row().0, "retired");
        if reverse {
            t.db()
                .execute_batch(
                    "UPDATE memories SET status='active',retired_at=NULL,retired_reason=NULL",
                )
                .unwrap();
            assert_eq!(row(), initial);
        }
        after = Some(files(t.live.path()));
        true
    });
    assert_eq!(report["inspection"]["status"], "changed");
    assert_eq!(report["publication_authorized"], false);
    assert!(after == Some(files(t.live.path())));
}
#[test]
fn d2_writer() {
    race(&Trial::new(), false)
}
#[test]
fn d3_reversal() {
    race(&Trial::new(), true);
    // Negative control. Replacing the complete image hides the intervening commit.
    let t = Trial::new();
    let path = t.live.path().join(MEM);
    let initial = fs::read(&path).unwrap();
    let report = evaluate(t.live.path(), &t.path(), || {
        t.retire(&t.id);
        assert!(fs::read(&path).unwrap() != initial);
        fs::write(&path, &initial).unwrap();
        true
    });
    assert_eq!(report["inspection"]["status"], "insufficient_evidence");
    assert_eq!(report["publication_authorized"], false);
}
#[test]
fn d4_late_writer() {
    let t = Trial::new();
    let stale = t.check("insufficient_evidence");
    t.later("beta/*");
    assert_eq!(stale["affected"], 0);
    t.reason("missing_origin");
}
#[test]
fn d5_unavailable() {
    let t = Trial::new();
    let before = files(t.live.path());
    let report = evaluate(t.live.path(), &t.path(), || false);
    assert_eq!(report["inspection"]["status"], "interrupted");
    assert!(before == files(t.live.path()));
    t.change("PRAGMA user_version=99");
    assert_eq!(t.check("unavailable")["reason"], "schema");
}
