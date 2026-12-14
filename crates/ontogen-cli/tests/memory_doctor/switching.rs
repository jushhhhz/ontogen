use super::*;
use std::process::{Child, Stdio};
use std::time::Instant;

const ENTRY: &str = "recovery::snapshot::switching::interrupt_and_retry";
const CATALOG: &str = "catalog.db";
const PARTS: [&str; 4] = [REG, MEM, BLOB, MANIFEST];
const OP: &str = "test-A-to-B";

fn hashes(root: &Path) -> Option<Vec<String>> {
    PARTS
        .iter()
        .map(|path| file_sha256(&root.join(path)).ok())
        .collect()
}

fn copy_parts(from: &Path, to: &Path, mut checkpoint: impl FnMut()) {
    for part in PARTS {
        let dst = to.join(part);
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        fs::copy(from.join(part), dst).unwrap();
        if part == REG {
            checkpoint();
        }
    }
}

struct Lab {
    dir: TempDir,
    ids: Vec<(String, String)>,
    expected: Value,
}

impl Lab {
    fn new() -> Self {
        let mut src = Source::new();
        let a = src.capture(|| Ok(())).unwrap();
        src.advance();
        let b = src.capture(|| Ok(())).unwrap();
        let ids = identities(&src);
        assert_eq!(oracle(a.dir.path(), &ids[..1]), Generation::A);
        assert_eq!(oracle(b.dir.path(), &ids), Generation::B);
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        copy_parts(a.dir.path(), &root.join("A"), || {});
        copy_parts(b.dir.path(), &root.join("incoming"), || {});
        let expected = json!({"A":hashes(a.dir.path()).unwrap(),"B":hashes(b.dir.path()).unwrap()});
        let db = Connection::open(root.join(CATALOG)).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
            CREATE TABLE pointer(slot INTEGER PRIMARY KEY CHECK(slot=1), generation TEXT NOT NULL);
            INSERT INTO pointer VALUES(1,'A');
            CREATE TABLE switches(seq INTEGER PRIMARY KEY, old_id TEXT, new_id TEXT);
            CREATE TRIGGER count_changes AFTER UPDATE ON pointer BEGIN
              INSERT INTO switches(old_id,new_id) VALUES(OLD.generation,NEW.generation);
            END;
            CREATE TABLE receipts(op TEXT PRIMARY KEY, payload TEXT NOT NULL);",
        )
        .unwrap();
        Self { dir, ids, expected }
    }

    fn worker(&self, stop: &str) -> Child {
        Command::new(std::env::current_exe().unwrap())
            .current_dir(self.dir.path())
            .args(["--exact", ENTRY, "--nocapture"])
            .env("H3D_STOP", stop)
            .env("H3D_BINDINGS", self.expected.to_string())
            .stdout(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn run(&self, mode: &str) {
        let mut child = self.worker(mode);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                return;
            }
            if Instant::now() > deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("worker timed out");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn observe(&self, name: &str) -> Option<String> {
        let root = self.dir.path();
        let pin = pin(root, &self.expected).unwrap();
        assert_eq!(pin, root.join(name));
        let db = reader(&root.join(CATALOG));
        let count = |table: &str| {
            db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i32>(0)
            })
            .unwrap()
        };
        let n = i32::from(name == "B");
        assert_eq!((count("switches"), count("receipts")), (n, n));
        assert_eq!(oracle(&root.join("A"), &self.ids[..1]), Generation::A);
        if n == 0 {
            return None;
        }
        assert_eq!(oracle(&pin, &self.ids), Generation::B);
        let raw: String = db
            .query_row("SELECT payload FROM receipts WHERE op=?1", [OP], |r| {
                r.get(0)
            })
            .unwrap();
        let receipt: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(receipt["operation"], OP);
        assert_eq!(receipt["target"], file_sha256(&pin.join(MANIFEST)).unwrap());
        assert_eq!(
            receipt["previous"],
            file_sha256(&root.join("A").join(MANIFEST)).unwrap()
        );
        assert!(!raw.contains("generation B") && !raw.contains("PRIVATE"));
        Some(raw)
    }
}

fn checked(root: &Path, expected: &Value, name: &str) -> Option<PathBuf> {
    if !matches!(name, "A" | "B") {
        return None;
    }
    let path = root.join(name);
    (json!(hashes(&path)?) == expected[name]).then_some(path)
}

fn pin(root: &Path, expected: &Value) -> Option<PathBuf> {
    let db =
        Connection::open_with_flags(root.join(CATALOG), OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let name = catalog_state(&db, expected).ok()?;
    checked(root, expected, &name)
}

fn catalog_state(db: &Connection, expected: &Value) -> Result<String, &'static str> {
    let sql = "SELECT generation,(SELECT count(*) FROM receipts),
        (SELECT payload FROM receipts WHERE op=?1),
        (SELECT count(*) FROM switches),
        (SELECT count(*) FROM switches WHERE old_id='A' AND new_id='B')
        FROM pointer WHERE slot=1";
    let (name, count, payload, total, valid): (String, i32, Option<String>, i32, i32) = db
        .query_row(sql, [OP], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .map_err(|_| "pointer")?;
    match (name.as_str(), count, payload, total, valid) {
        ("A", 0, None, 0, 0) => Ok(name),
        ("B", 1, Some(body), 1, 1) if body == binding(expected) => Ok(name),
        ("A" | "B", ..) => Err("operation mismatch"),
        _ => Err("invalid generation"),
    }
}

fn binding(expected: &Value) -> String {
    json!({"operation":OP,"previous":expected["A"][3],"target":expected["B"][3],
        "actor":"fixture","validation":"hashes_verified","components":3})
    .to_string()
}

fn switch(
    root: &Path,
    expected: &Value,
    mut pause: impl FnMut(&str),
) -> Result<&'static str, &'static str> {
    let db = reserve(&root.join(CATALOG)).map_err(|_| "busy")?;
    let active = catalog_state(&db, expected)?;
    checked(root, expected, &active).ok_or("invalid generation")?;
    if active == "B" {
        pause("replay");
        return Ok("replayed");
    }
    let receipt = binding(expected);
    pause("before");
    copy_parts(&root.join("incoming"), &root.join("B"), || pause("partial"));
    checked(root, expected, "B").ok_or("invalid candidate")?;
    pause("verified");
    checked(root, expected, "B").ok_or("candidate changed")?;
    let updated = db
        .execute(
            "UPDATE pointer SET generation='B' WHERE slot=1 AND generation='A'",
            [],
        )
        .unwrap();
    assert_eq!(updated, 1);
    pause("pointer");
    db.execute(
        "INSERT INTO receipts VALUES(?1,?2)",
        rusqlite::params![OP, receipt],
    )
    .unwrap();
    pause("receipt");
    db.execute_batch("COMMIT").unwrap();
    pause("committed");
    if pin(root, expected) != Some(root.join("B")) {
        return Err("postcheck");
    }
    Ok("committed")
}

#[test]
fn interrupt_and_retry() {
    if let Ok(stop) = std::env::var("H3D_STOP") {
        let root = std::env::current_dir().unwrap();
        assert!(
            root.canonicalize()
                .unwrap()
                .starts_with(std::env::temp_dir().canonicalize().unwrap())
        );
        let expected: Value =
            serde_json::from_str(&std::env::var("H3D_BINDINGS").unwrap()).unwrap();
        let result = switch(&root, &expected, |point| {
            if stop == point {
                fs::write(root.join(point), b"paused").unwrap();
                std::thread::sleep(Duration::from_secs(30));
                panic!("parent did not terminate child");
            }
        });
        assert_eq!(
            result,
            Ok(if stop == "finish" {
                "committed"
            } else {
                "replayed"
            })
        );
        return;
    }
    for point in [
        "before",
        "partial",
        "verified",
        "pointer",
        "receipt",
        "committed",
        "replay",
    ] {
        let lab = Lab::new();
        if point == "replay" {
            lab.run("finish");
        }
        let root = lab.dir.path();
        let mut child = lab.worker(point);
        let deadline = Instant::now() + Duration::from_secs(15);
        while !root.join(point).exists() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "premature exit at {point}"
            );
            if Instant::now() > deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("no checkpoint {point}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let visible = if matches!(point, "committed" | "replay") {
            "B"
        } else {
            "A"
        };
        let during = pin(root, &lab.expected);
        child.kill().unwrap();
        assert!(!child.wait().unwrap().success());
        assert_eq!(during, Some(root.join(visible)));
        let prior = lab.observe(visible);
        lab.run(if prior.is_some() {
            "replayed"
        } else {
            "finish"
        });
        let saved = lab.observe("B");
        if prior.is_some() {
            assert_eq!(prior, saved);
        }
        lab.run("replayed");
        assert_eq!(lab.observe("B"), saved);
    }
}

fn read_across_switch(
    root: &Path,
    expected: &Value,
    pinned: bool,
    after_registry: impl FnOnce(),
) -> Generation {
    let first = pin(root, expected).unwrap();
    let reg = reader(&first.join(REG));
    let id: String = reg
        .query_row(
            "SELECT id FROM events ORDER BY sequence DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    after_registry();
    let remaining = if pinned {
        first
    } else {
        pin(root, expected).unwrap()
    };
    let mem = reader(&remaining.join(MEM));
    let (origin, decision): (String, String) = mem
        .query_row(
            "SELECT source_correction_id, decision_value FROM memories
         JOIN memory_decisions ON id=memory_id WHERE status='active'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    let blob = fs::read(remaining.join(BLOB)).unwrap();
    match (id == origin, decision.as_str(), blob.as_slice()) {
        (true, "csv", b"artifact A") => Generation::A,
        (true, "json", b"artifact B") => Generation::B,
        _ => Generation::Mixed,
    }
}

#[test]
fn pinned_readers_and_unsafe_control_straddle_commit() {
    let lab = Lab::new();
    let root = lab.dir.path();
    let expected = &lab.expected;
    std::thread::scope(|scope| {
        let mut reads = vec![];
        for pinned in [true, true, true, false] {
            let (started, wait) = std::sync::mpsc::channel();
            let (resume, paused) = std::sync::mpsc::channel();
            let handle = scope.spawn(move || {
                read_across_switch(root, expected, pinned, || {
                    started.send(()).unwrap();
                    paused.recv_timeout(Duration::from_secs(15)).unwrap();
                })
            });
            wait.recv_timeout(Duration::from_secs(15)).unwrap();
            reads.push((handle, resume, pinned));
        }
        let result = switch(root, expected, |point| {
            if point == "pointer" || point == "receipt" {
                assert_eq!(switch(root, expected, |_| {}), Err("busy"));
                assert_eq!(
                    read_across_switch(root, expected, true, || {}),
                    Generation::A
                );
            }
        });
        assert_eq!(result, Ok("committed"));
        assert_eq!(
            read_across_switch(root, expected, true, || {}),
            Generation::B
        );
        for (handle, resume, pinned) in reads {
            resume.send(()).unwrap();
            assert_eq!(
                handle.join().unwrap(),
                if pinned {
                    Generation::A
                } else {
                    Generation::Mixed
                }
            );
        }
    });
    lab.observe("B");
}

#[test]
fn invalid_generation_or_receipt_cannot_claim_success() {
    let lab = Lab::new();
    let root = lab.dir.path();
    let expected = &lab.expected;
    let attempt = || switch(root, expected, |_| {});
    let changed = switch(root, expected, |point| {
        if point == "verified" {
            fs::write(root.join("B").join(BLOB), b"changed").unwrap();
        }
    });
    assert_eq!(changed, Err("candidate changed"));
    lab.observe("A");
    assert_eq!(attempt(), Ok("committed"));
    let receipt = lab.observe("B").unwrap();
    let db = writer(&root.join(CATALOG));
    db.execute("UPDATE receipts SET payload='wrong operation binding'", [])
        .unwrap();
    assert!(pin(root, expected).is_none());
    assert_eq!(attempt(), Err("operation mismatch"));
    db.execute("UPDATE receipts SET payload=?1", [receipt])
        .unwrap();
    fs::remove_file(root.join("B").join(MEM)).unwrap();
    assert!(pin(root, expected).is_none());
    assert_eq!(attempt(), Err("invalid generation"));
    db.execute("UPDATE pointer SET generation='unknown'", [])
        .unwrap();
    assert!(pin(root, expected).is_none());
    assert_eq!(attempt(), Err("invalid generation"));
}

#[test]
fn reset_pointer_and_lost_receipt_cannot_repeat_a_recorded_switch() {
    let lab = Lab::new();
    let root = lab.dir.path();
    lab.run("finish");
    let db = writer(&root.join(CATALOG));
    db.execute_batch(
        "BEGIN IMMEDIATE; DELETE FROM receipts; UPDATE pointer SET generation='A'; COMMIT",
    )
    .unwrap();
    let before = files(&root.join("B"));
    assert!(pin(root, &lab.expected).is_none());
    assert_eq!(
        switch(root, &lab.expected, |_| {}),
        Err("operation mismatch")
    );
    assert_eq!(before, files(&root.join("B")));
}
