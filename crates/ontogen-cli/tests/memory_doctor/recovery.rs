use super::*;
use ontogen_core::db::file_sha256;
use serde_json::json;

const MANIFEST: &str = "manifest.json";
const REG: &str = "stores/registry.sqlite3";
const MEM: &str = "stores/standalone.sqlite3";
const BLOB: &str = "artifacts/fixture.bin";

#[derive(Debug, PartialEq)]
enum Review {
    InvalidManifest,
    WrongWorkspace,
    ComponentMismatch,
    RegistryOnly,
    IncompatibleDestination,
    UnknownHistory,
    Reconcile(Vec<String>),
    LegacyInspection,
}

struct Package {
    dir: TempDir,
    expected_digest: String,
    inventory: Value,
}

fn inventory(root: &Path, complete: bool) -> Value {
    let mut items = vec![];
    for (role, path, schema) in [
        ("registry", REG, Some(2)),
        ("standalone", MEM, Some(2)),
        ("blob", BLOB, None),
    ] {
        if !complete && path != REG {
            continue;
        }
        let src = root.join(path);
        if let Some(expected) = schema {
            let db = Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
            let actual: i32 = db
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(actual, expected);
        }
        items.push(json!({"role":role,"path":path,"schema":schema,
            "bytes":fs::metadata(&src).unwrap().len(),"sha256":file_sha256(&src).unwrap()}));
    }
    Value::Array(items)
}

fn fixture(source: &Path, complete: bool) -> Package {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("stores")).unwrap();
    fs::copy(source.join(".ontogen/registry.sqlite3"), root.join(REG)).unwrap();
    if complete {
        fs::copy(source.join(".ontogen/standalone.sqlite3"), root.join(MEM)).unwrap();
        fs::create_dir(root.join("artifacts")).unwrap();
        fs::write(root.join(BLOB), b"synthetic dependency").unwrap();
    }
    seal(dir, complete, "g1", if complete { "s1" } else { "s2" })
}

fn seal(dir: TempDir, complete: bool, generation: &str, snapshot: &str) -> Package {
    let root = dir.path();
    let items = inventory(root, complete);
    let db =
        Connection::open_with_flags(root.join(REG), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let watermark: i64 = db
        .query_row("SELECT MAX(rowid) FROM events", [], |r| r.get(0))
        .unwrap();
    let manifest = json!({
        "format":1,"product":if complete {"workspace"} else {"registry_only"},
        "workspace":"fixture-a","snapshot":snapshot,"generation":generation,
        "created_utc":"2026-12-14T00:00:00Z","registry_watermark":watermark,"memory_revision":null,
        "components":items,"dependencies":if complete {json!([{"from":MEM,"requires":BLOB}])}else{json!([])},
        "absent":[],"external":[],"excluded":if complete {json!([])}else{json!(["standalone","artifacts"])},
        "validation":"fixture_only"
    });
    let file = root.join(MANIFEST);
    fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
    Package {
        dir,
        expected_digest: file_sha256(&file).unwrap(),
        inventory: items,
    }
}

impl Package {
    fn review(&self, workspace: &str, destination: Option<&Path>) -> Review {
        let root = self.dir.path();
        let file = root.join(MANIFEST);
        if file_sha256(&file).ok().as_ref() != Some(&self.expected_digest) {
            return Review::InvalidManifest;
        }
        let m: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        if m["workspace"] != workspace {
            return Review::WrongWorkspace;
        }
        if m["components"] != self.inventory {
            return Review::ComponentMismatch;
        }
        for item in self.inventory.as_array().unwrap() {
            let file = root.join(item["path"].as_str().unwrap());
            if file_sha256(&file).ok().as_deref() != item["sha256"].as_str() {
                return Review::ComponentMismatch;
            }
        }
        if m["product"] == "registry_only" {
            return if destination.is_some() {
                Review::IncompatibleDestination
            } else {
                Review::RegistryOnly
            };
        }
        let Some(dest) = destination else {
            return Review::UnknownHistory;
        };
        let read =
            |p: PathBuf| Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY);
        let old = read(root.join(MEM)).unwrap();
        let Ok(later) = read(dest.join(".ontogen/standalone.sqlite3")) else {
            return Review::UnknownHistory;
        };
        let mut stmt = old
            .prepare("SELECT id FROM memories WHERE status='active' ORDER BY id")
            .unwrap();
        let mut excluded = vec![];
        for row in stmt.query_map([], |row| row.get::<_, String>(0)).unwrap() {
            let id = row.unwrap();
            let status = later.query_row("SELECT status FROM memories WHERE id=?1", [&id], |r| {
                r.get::<_, String>(0)
            });
            if status.as_deref() == Ok("retired") {
                excluded.push(id);
            }
        }
        if !excluded.is_empty() {
            return Review::Reconcile(excluded);
        }
        for (path, name) in [(REG, "registry.sqlite3"), (MEM, "standalone.sqlite3")] {
            if file_sha256(&root.join(path)).ok()
                != file_sha256(&dest.join(".ontogen").join(name)).ok()
            {
                return Review::UnknownHistory;
            }
        }
        Review::LegacyInspection
    }
}

#[test]
fn historical_package_preserves_later_retirement_and_correction() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    let id = seed(r, "PRIVATE old", "*", Some("csv"));
    let p = fixture(r, true);
    let partial = fixture(r, false);
    let before = files(r);
    assert_eq!(p.review("fixture-a", Some(r)), Review::LegacyInspection);
    assert_eq!(p.review("fixture-a", None), Review::UnknownHistory);
    assert_eq!(p.review("fixture-b", None), Review::WrongWorkspace);
    assert_eq!(partial.review("fixture-a", None), Review::RegistryOnly);
    assert_eq!(before, files(r));
    ok(r, &["memory", "retire", &id]);
    let new = seed(r, "PRIVATE new", "*", Some("json"));
    let after = files(r);
    assert_eq!(
        partial.review("fixture-a", Some(r)),
        Review::IncompatibleDestination
    );
    for _ in 0..2 {
        assert_eq!(
            p.review("fixture-a", Some(r)),
            Review::Reconcile(vec![id.clone()])
        );
    }
    let c = shadow(r, &["--output-target", "out"]);
    assert_eq!(
        c["current"]["delivered"],
        json!([{"memory_id":new,"target":1}])
    );
    assert_eq!(after, files(r));
}

#[test]
fn package_rejects_changed_manifest_missing_blob_and_mixed_stores() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    seed(r, "PRIVATE", "*", None);
    let p = fixture(r, true);
    let q = fixture(r, true);
    let s = fixture(r, true);
    seed(r, "PRIVATE later", "*", None);
    let before = files(r);
    assert_eq!(s.review("fixture-a", Some(r)), Review::UnknownHistory);
    fs::write(p.dir.path().join(MANIFEST), b"{}").unwrap();
    fs::remove_file(q.dir.path().join(BLOB)).unwrap();
    fs::copy(r.join(".ontogen/registry.sqlite3"), s.dir.path().join(REG)).unwrap();
    assert_eq!(p.review("fixture-a", Some(r)), Review::InvalidManifest);
    for bad in [q, s] {
        assert_eq!(bad.review("fixture-a", Some(r)), Review::ComponentMismatch);
    }
    assert_eq!(before, files(r));
}

#[test]
fn trusted_digest_does_not_permit_wrong_inventory_or_changed_instruction() {
    let tmp = TempDir::new().unwrap();
    let r = tmp.path();
    let id = seed(r, "PRIVATE old", "*", Some("csv"));
    let mut p = fixture(r, true);
    let file = p.dir.path().join(MANIFEST);
    let original: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let before = files(r);
    for (key, value) in [
        ("path", json!(REG)),
        ("path", json!("../outside")),
        ("schema", json!(99)),
    ] {
        let mut changed = original.clone();
        changed["components"][1][key] = value;
        fs::write(&file, serde_json::to_vec(&changed).unwrap()).unwrap();
        p.expected_digest = file_sha256(&file).unwrap();
        assert_eq!(p.review("fixture-a", Some(r)), Review::ComponentMismatch);
    }
    assert_eq!(before, files(r));

    let q = fixture(r, true);
    let args = ["--output-target", "out"];
    let old = shadow(r, &args);
    let rows = Connection::open(r.join(".ontogen/standalone.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE memories SET instruction='PRIVATE new' WHERE id=?1",
            [id],
        )
        .unwrap();
    assert_eq!(rows, 1);
    let changed = files(r);
    assert_eq!(old["current"], shadow(r, &args)["current"]);
    assert_eq!(q.review("fixture-a", Some(r)), Review::UnknownHistory);
    assert_eq!(changed, files(r));
}

#[path = "snapshot.rs"]
mod snapshot;
