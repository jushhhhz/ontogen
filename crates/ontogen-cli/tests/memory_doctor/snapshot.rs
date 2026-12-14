use super::*;
use rusqlite::{
    ErrorCode, OpenFlags,
    backup::{Backup, StepResult},
};
use std::time::Duration;

const R: &str = ".ontogen/registry.sqlite3";
const M: &str = ".ontogen/standalone.sqlite3";
const ART: &str = "fixture.bin";

fn reader(file: &Path) -> Connection {
    Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

fn writer(file: &Path) -> Connection {
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    db.busy_timeout(Duration::ZERO).unwrap();
    db
}

fn image(src: &Path, dst: &Path) {
    let from = reader(src);
    let mut to = Connection::open(dst).unwrap();
    let copy = Backup::new(&from, &mut to).unwrap();
    assert!(matches!(copy.step(-1).unwrap(), StepResult::Done));
    drop(copy);
    to.execute_batch("PRAGMA journal_mode=DELETE").unwrap();
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Busy,
    Interrupted,
    ArtifactDrift,
    BrokenLink,
    IncompleteGeneration,
}

fn reserve(file: &Path) -> Result<Connection, Refusal> {
    let db = writer(file);
    if let Err(e) = db.execute_batch("BEGIN IMMEDIATE") {
        assert_eq!(e.sqlite_error_code(), Some(ErrorCode::DatabaseBusy));
        return Err(Refusal::Busy);
    }
    Ok(db)
}

struct Source {
    tmp: TempDir,
    first: String,
    active: String,
    pinned_hash: String,
}

impl Source {
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let first = seed(tmp.path(), "generation A", "*", Some("csv"));
        let file = tmp.path().join(ART);
        fs::write(&file, b"artifact A").unwrap();
        let pinned_hash = file_sha256(&file).unwrap();
        Self {
            tmp,
            active: first.clone(),
            first,
            pinned_hash,
        }
    }

    fn advance(&mut self) {
        let r = self.tmp.path();
        ok(r, &["memory", "retire", &self.first]);
        self.active = seed(r, "generation B", "*", Some("json"));
        fs::write(r.join(ART), b"artifact B").unwrap();
        self.pinned_hash = file_sha256(&r.join(ART)).unwrap();
    }

    fn capture(&self, between: impl FnOnce() -> Result<(), Refusal>) -> Result<Package, Refusal> {
        let r = self.tmp.path();
        let _reg = reserve(&r.join(R))?;
        let _mem = reserve(&r.join(M))?;
        let dir = TempDir::new().unwrap();
        let dest = dir.path();
        fs::create_dir(dest.join("stores")).unwrap();
        fs::create_dir(dest.join("artifacts")).unwrap();
        let bytes = fs::read(r.join(ART)).map_err(|_| Refusal::ArtifactDrift)?;
        image(&r.join(R), &dest.join(REG));
        between()?;
        image(&r.join(M), &dest.join(MEM));
        fs::write(dest.join(BLOB), bytes).unwrap();
        for file in [dest.join(BLOB), r.join(ART)] {
            if file_sha256(&file).ok().as_ref() != Some(&self.pinned_hash) {
                return Err(Refusal::ArtifactDrift);
            }
        }
        let registry = reader(&dest.join(REG));
        let memories = reader(&dest.join(MEM));
        let mut stmt = memories
            .prepare("SELECT source_correction_id,workflow FROM memories")
            .unwrap();
        for row in stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
        {
            let (id, workflow) = row.unwrap();
            let sql = "SELECT EXISTS(SELECT 1 FROM events WHERE id=?1
                AND kind='feedback' AND json_extract(data,'$.workflow')=?2)";
            let found: bool = registry
                .query_row(sql, [id, workflow], |row| row.get(0))
                .unwrap();
            if !found {
                return Err(Refusal::BrokenLink);
            }
        }
        let watermark: i64 = registry
            .query_row("SELECT MAX(sequence) FROM events", [], |row| row.get(0))
            .unwrap();
        let (count, active, desired): (i64, i64, i64) = memories
            .query_row(
                "SELECT COUNT(*),SUM(status='active'),SUM(status='active' AND id=?1) FROM memories",
                [&self.active],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        let expected = if self.active == self.first { 1 } else { 2 };
        if (watermark, count, active, desired) != (expected, expected, 1, 1) {
            return Err(Refusal::IncompleteGeneration);
        }
        let snapshot = dest.file_name().unwrap().to_str().unwrap().to_owned();
        Ok(seal(
            dir,
            true,
            &format!("fixture-{watermark}-{}", self.pinned_hash),
            &snapshot,
        ))
    }
}

#[derive(Debug, PartialEq)]
enum Generation {
    A,
    B,
    Mixed,
}

fn identities(src: &Source) -> Vec<(String, String)> {
    reader(&src.tmp.path().join(M))
        .prepare("SELECT id,source_correction_id FROM memories ORDER BY instruction")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn oracle(root: &Path, ids: &[(String, String)]) -> Generation {
    let db = reader(&root.join(REG));
    let mem = reader(&root.join(MEM));
    for c in [&db, &mem] {
        assert_eq!(
            c.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "ok"
        );
    }
    let feedback: Vec<String> = db
        .prepare("SELECT id FROM events WHERE kind='feedback' ORDER BY sequence")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    if feedback.iter().ne(ids.iter().map(|(_, origin)| origin)) {
        return Generation::Mixed;
    }
    let mut query = mem
        .prepare(
            "SELECT id,source_correction_id,instruction,status,decision_value
         FROM memories LEFT JOIN memory_decisions ON memory_id=id ORDER BY instruction",
        )
        .unwrap();
    let rows: Vec<(String, String, String, String, String)> = query
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let blob = fs::read(root.join(BLOB)).unwrap();
    let expected = |i: usize, text: &str, status: &str, format: &str| {
        (
            ids[i].0.clone(),
            ids[i].1.clone(),
            text.to_owned(),
            status.to_owned(),
            format.to_owned(),
        )
    };
    match feedback.len() {
        1 if rows == [expected(0, "generation A", "active", "csv")] && blob == b"artifact A" => {
            Generation::A
        }
        2 if rows
            == [
                expected(0, "generation A", "retired", "csv"),
                expected(1, "generation B", "active", "json"),
            ]
            && blob == b"artifact B" =>
        {
            Generation::B
        }
        _ => Generation::Mixed,
    }
}

fn check(src: &Source, expected: Generation) {
    let ids = identities(src);
    let pkg = src.capture(|| Ok(())).unwrap();
    assert_eq!(oracle(pkg.dir.path(), &ids), expected);
    assert_eq!(pkg.review("fixture-a", None), Review::UnknownHistory);
}

#[test]
fn uncoordinated_control_mixes_two_valid_images() {
    let mut src = Source::new();
    let dir = TempDir::new().unwrap();
    let d = dir.path();
    fs::create_dir(d.join("stores")).unwrap();
    fs::create_dir(d.join("artifacts")).unwrap();
    image(&src.tmp.path().join(R), &d.join(REG));
    src.advance();
    image(&src.tmp.path().join(M), &d.join(MEM));
    fs::copy(src.tmp.path().join(ART), d.join(BLOB)).unwrap();
    assert_eq!(oracle(d, &identities(&src)), Generation::Mixed);
    check(&src, Generation::B);
}

#[test]
fn both_writers_and_competing_capture_are_excluded_until_seal() {
    let mut src = Source::new();
    let ids = identities(&src);
    let pkg = src
        .capture(|| {
            let root = src.tmp.path();
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        let append = "BEGIN IMMEDIATE; INSERT INTO events(id,kind,recorded_at,data)
                        VALUES('extra','feedback','now','{}')";
                        for (path, sql) in
                            [(R, append), (M, "UPDATE memories SET status='retired'")]
                        {
                            let err = writer(&root.join(path)).execute_batch(sql).unwrap_err();
                            assert_eq!(err.sqlite_error_code(), Some(ErrorCode::DatabaseBusy));
                        }
                    })
                    .join()
                    .unwrap();
            });
            assert_eq!(src.capture(|| Ok(())).err(), Some(Refusal::Busy));
            Ok(())
        })
        .unwrap();
    assert_eq!(oracle(pkg.dir.path(), &ids), Generation::A);
    src.advance();
    check(&src, Generation::B);
    assert_eq!(oracle(pkg.dir.path(), &ids), Generation::A);
}

#[test]
fn busy_uncommitted_and_interrupted_attempts_release_reservations() {
    let src = Source::new();
    let pending = reserve(&src.tmp.path().join(M)).unwrap();
    pending
        .execute("UPDATE memories SET status='retired'", [])
        .unwrap();
    assert_eq!(src.capture(|| Ok(())).err(), Some(Refusal::Busy));
    drop(reserve(&src.tmp.path().join(R)).unwrap());
    pending.execute_batch("ROLLBACK").unwrap();
    assert_eq!(
        src.capture(|| Err(Refusal::Interrupted)).err(),
        Some(Refusal::Interrupted)
    );
    check(&src, Generation::A);
}

#[test]
fn changed_artifact_and_missing_feedback_refuse_capture() {
    let src = Source::new();
    let file = src.tmp.path().join(ART);
    assert_eq!(
        src.capture(|| {
            fs::write(&file, b"artifact X").unwrap();
            Ok(())
        })
        .err(),
        Some(Refusal::ArtifactDrift)
    );
    fs::write(file, b"artifact A").unwrap();
    check(&src, Generation::A);
    orphan(src.tmp.path(), &src.first);
    assert_eq!(src.capture(|| Ok(())).err(), Some(Refusal::BrokenLink));
}

#[test]
fn committed_wal_only_changes_survive_checkpoint_attempt() {
    let mut src = Source::new();
    let handles = [R, M].map(|path| {
        let db = writer(&src.tmp.path().join(path));
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; PRAGMA wal_checkpoint(TRUNCATE)",
        )
        .unwrap();
        db
    });
    let reg = &handles[0];
    let mem = &handles[1];
    reg.execute_batch(
        "BEGIN IMMEDIATE;
        INSERT INTO events(id,kind,recorded_at,data)
        SELECT 'feedback-b',kind,recorded_at,json_set(data,'$.summary','fixture B')
        FROM events WHERE kind='feedback';
        COMMIT",
    )
    .unwrap();
    assert_eq!(
        src.capture(|| Ok(())).err(),
        Some(Refusal::IncompleteGeneration)
    );
    mem.execute_batch(
        "BEGIN IMMEDIATE;
        UPDATE memories SET status='retired', retired_at=recorded_at;
        INSERT INTO memories(id, recorded_at, workflow, scope_globs_json, incident_family_id,
                             source_correction_id, instruction, status)
        SELECT 'memory-b',recorded_at,workflow,scope_globs_json,incident_family_id,
               'feedback-b','generation B','active' FROM memories;
        INSERT INTO memory_decisions VALUES('memory-b','export-format','json');
        COMMIT",
    )
    .unwrap();
    fs::write(src.tmp.path().join(ART), b"artifact B").unwrap();
    src.pinned_hash = file_sha256(&src.tmp.path().join(ART)).unwrap();
    src.active = "memory-b".into();
    let raw = TempDir::new().unwrap();
    for (path, name) in [(R, REG), (M, MEM)] {
        let from = src.tmp.path().join(path);
        assert!(
            fs::metadata(src.tmp.path().join(format!("{path}-wal")))
                .unwrap()
                .len()
                > 32
        );
        fs::copy(from, raw.path().join(Path::new(name).file_name().unwrap())).unwrap();
    }
    let count = |name: &str, table: &str| {
        reader(&raw.path().join(name))
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
    };
    assert_eq!(count("registry.sqlite3", "events"), 1);
    assert_eq!(count("standalone.sqlite3", "memories"), 1);
    let ids = identities(&src);
    let pkg = src
        .capture(|| {
            for db in &handles {
                let busy: i32 = db
                    .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(busy, 1);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(oracle(pkg.dir.path(), &ids), Generation::B);
    assert_eq!(
        fs::read_dir(pkg.dir.path().join("stores")).unwrap().count(),
        2
    );
    for db in handles {
        assert_eq!(
            db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r
                .get::<_, i32>(0))
                .unwrap(),
            0
        );
    }
    check(&src, Generation::B);
}

#[path = "restore.rs"]
mod restore;

#[path = "switching.rs"]
mod switching;
