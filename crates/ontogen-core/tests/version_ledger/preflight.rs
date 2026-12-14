//! Diagnostic only. Closed, rollback-journal fixture databases. No restore API.
use super::*;

#[derive(Debug, PartialEq)]
enum Preflight {
    RegistryOnly { excluded: &'static [&'static str] },
    Compatible { alpha: Value, beta: Value },
    OrphanRisk,
    UnverifiedOrigin,
    UnverifiedHistory,
    Changed,
    InspectionFailed,
}
use Preflight::*;

struct Trial {
    destination: TempDir,
    candidate: TempDir,
    witness: Witness,
}

fn registry(dir: &Path) -> Connection {
    Connection::open(dir.join("registry.db")).unwrap()
}

fn trial(changes: &[Change]) -> Trial {
    let destination = setup();
    let mut db = write(destination.path());
    for &change in changes {
        commit(&mut db, change);
    }
    let candidate = TempDir::new().unwrap();
    for dir in [destination.path(), candidate.path()] {
        registry(dir).execute_batch(
            "CREATE TABLE origins(id TEXT PRIMARY KEY, workspace TEXT, workflow TEXT, body TEXT);
             INSERT INTO origins VALUES ('f1','disposable','export','initial preference'),
             ('f2','disposable','export','correction');"
        ).unwrap();
    }
    Trial {
        destination,
        candidate,
        witness: Witness::observe(&db),
    }
}

fn populated() -> Trial {
    trial(&[A, B, NEXT])
}

fn image(dir: &Path) -> BTreeMap<std::ffi::OsString, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap()
        .map(|item| {
            let file = item.unwrap();
            (file.file_name(), fs::read(file.path()).unwrap())
        })
        .collect()
}

impl Trial {
    fn inspect_candidate(&self, choice: Option<&str>) -> Result<Preflight> {
        let root = self.destination.path();
        let candidate = Connection::open_with_flags(
            self.candidate.path().join("registry.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let mut lookup =
            candidate.prepare("SELECT workspace,workflow,body FROM origins WHERE id=?1")?;
        if fs::read_dir(root).unwrap().next().is_none() {
            return Ok(RegistryOnly {
                excluded: &["standalone", "artifacts", "recipes"],
            });
        }
        let live = Connection::open_with_flags(
            root.join("registry.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let db = Connection::open_with_flags(
            root.join("experiment.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let history = self.witness.assess(&journal(&db));
        if history["freshness"] != "MATCH" || history["transition"] != "VALID" {
            return Ok(UnverifiedHistory);
        }
        let mut versions = db.prepare("SELECT request,digest FROM versions")?;
        let mut rows = versions.query([])?;
        while let Some(row) = rows.next()? {
            let raw: String = row.get(0)?;
            let v: Value = serde_json::from_str(&raw).map_err(|_| Refusal::Invalid)?;
            let id = v["origin"].as_str().ok_or(Refusal::Invalid)?;
            let Some((workspace, workflow, body)) = lookup
                .query_row([id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })
                .optional()?
            else {
                return Ok(OrphanRisk);
            };
            if sha(&raw) != row.get::<_, String>(1)?
                || v["workspace"] != workspace
                || v["workflow"] != workflow
                || v["origin_sha256"] != sha(body)
            {
                return Ok(UnverifiedOrigin);
            }
        }
        let mut retained = live.prepare("SELECT id,workspace,workflow,body FROM origins")?;
        let mut rows = retained.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let current = (
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            );
            let staged = lookup
                .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()?;
            if staged != Some(current) {
                return Ok(UnverifiedOrigin);
            }
        }
        Ok(Compatible {
            alpha: task(&db, "alpha/new", choice)?,
            beta: task(&db, "beta/new", None)?,
        })
    }

    fn preflight(&self, choice: Option<&str>, between: impl FnOnce() -> bool) -> Preflight {
        let pin = || {
            [
                image(self.destination.path()),
                image(self.candidate.path()),
                image(self.witness.dir.path()),
            ]
        };
        let before = pin();
        let result = self.inspect_candidate(choice).unwrap_or(InspectionFailed);
        if !between() {
            return InspectionFailed;
        }
        if before != pin() {
            return Changed;
        }
        result
    }

    fn check(&self, choice: Option<&str>, expected: Preflight) {
        let root = self.destination.path();
        let before = image(root);
        let logical = || {
            root.join("experiment.db").exists().then(|| {
                let db = read(root);
                (
                    history(&db),
                    task(&db, "alpha/new", None).unwrap(),
                    task(&db, "beta/new", None).unwrap(),
                )
            })
        };
        let baseline = logical();
        assert_eq!(self.preflight(choice, || true), expected);
        assert_eq!(logical(), baseline);
        assert_eq!(image(root), before);
    }

    fn edit(&self, sql: &str) {
        registry(self.candidate.path()).execute_batch(sql).unwrap();
    }

    fn exclude(&self, reason: &str) {
        write(self.destination.path())
            .execute("INSERT INTO exclusions VALUES('a2',?1)", [reason])
            .unwrap();
    }
}

fn choices(alpha: Value) -> Preflight {
    Compatible {
        alpha: json!({"selected":alpha}),
        beta: json!({"selected":[["b1","csv"]]}),
    }
}

#[test]
fn a1_empty() {
    let mut t = populated();
    t.destination = TempDir::new().unwrap();
    t.check(
        None,
        RegistryOnly {
            excluded: &["standalone", "artifacts", "recipes"],
        },
    );
}
#[test]
fn a2_populated() {
    trial(&[A, B]).check(None, choices(json!([["a1", "csv"]])));
}
#[test]
fn a3_mem016() {
    let mut t = trial(&[A, B]);
    registry(t.destination.path())
        .execute_batch("DELETE FROM origins WHERE id='f2'")
        .unwrap();
    fs::copy(
        t.destination.path().join("registry.db"),
        t.candidate.path().join("registry.db"),
    )
    .unwrap();
    t.check(None, choices(json!([["a1", "csv"]])));
    registry(t.destination.path())
        .execute_batch("INSERT INTO origins VALUES ('f2','disposable','export','correction')")
        .unwrap();
    let mut db = write(t.destination.path());
    commit(&mut db, NEXT);
    t.witness = Witness::observe(&db);
    drop(db);
    t.check(None, OrphanRisk);
}
#[test]
fn a4_rewritten() {
    let t = populated();
    t.edit("UPDATE origins SET body='changed' WHERE id='f2'");
    t.check(None, UnverifiedOrigin);
}
#[test]
fn a5_foreign() {
    for field in ["workspace", "workflow"] {
        let t = populated();
        t.edit(&format!(
            "UPDATE origins SET {field}='foreign' WHERE id='f2'"
        ));
        t.check(None, UnverifiedOrigin);
    }
}
#[test]
fn a6_superseded_only() {
    let t = trial(&[A, NEXT]);
    t.edit("DELETE FROM origins WHERE id='f1'");
    t.check(None, OrphanRisk);
}
#[test]
fn b1_eligible() {
    populated().check(None, choices(json!([["a2", "json"]])));
}
#[test]
fn b2_quarantine() {
    let t = populated();
    t.exclude("quarantined");
    t.check(None, choices(json!([])));
}
#[test]
fn b3_withdrawal() {
    let t = populated();
    t.exclude("withdrawn");
    t.check(None, choices(json!([])));
}
#[test]
fn b4_stale() {
    let mut t = trial(&[A, B]);
    t.witness = populated().witness;
    t.check(None, UnverifiedHistory);
}
#[test]
fn b5_orphan_override() {
    let t = populated();
    t.edit("DELETE FROM origins WHERE id='f2'");
    t.check(Some("a2"), OrphanRisk);
}
#[test]
fn b6_independent_beta() {
    let t = populated();
    t.check(None, choices(json!([["a2", "json"]])));
    t.exclude("scope_mismatch");
    t.check(None, choices(json!([])));
}

fn drift(t: &Trial, change: impl FnOnce() + Send) {
    let mut after = None;
    t.check(None, choices(json!([["a2", "json"]])));
    let result = t.preflight(None, || {
        std::thread::scope(|s| {
            s.spawn(change).join().unwrap();
        });
        after = Some(image(t.destination.path()));
        true
    });
    assert_eq!(result, Changed);
    assert_eq!(Some(image(t.destination.path())), after);
}
#[test]
fn c1_registry() {
    let t = populated();
    drift(&t, || {
        registry(t.destination.path())
            .execute_batch("INSERT INTO origins VALUES('f3','disposable','export','later')")
            .unwrap()
    });
    t.check(None, UnverifiedOrigin);
}
#[test]
fn c2_standalone() {
    let t = populated();
    drift(&t, || {
        commit(&mut write(t.destination.path()), B2);
    });
}
#[test]
fn c3_eligibility_only() {
    let t = populated();
    let observe = || t.witness.assess(&journal(&read(t.destination.path())));
    let before = observe();
    drift(&t, || t.exclude("quarantined"));
    assert_eq!(before, observe());
    t.check(None, choices(json!([])));
}
#[test]
fn c4_interrupted() {
    let t = populated();
    let before = image(t.destination.path());
    assert_eq!(t.preflight(None, || false), InspectionFailed);
    assert_eq!(image(t.destination.path()), before);
    drift(&t, || t.edit("DELETE FROM origins WHERE id='f2'"));
    t.check(None, OrphanRisk);
    let file = t.candidate.path().join("registry.db");
    let bytes = fs::read(&file).unwrap();
    fs::write(file, &bytes[..bytes.len() / 2]).unwrap();
    t.check(None, InspectionFailed);
}
