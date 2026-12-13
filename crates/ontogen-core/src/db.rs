use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension, backup::Backup};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{OntogenError, Result};
use crate::recipe::active_recipe_info;
use crate::workspace::{normalize_path, validate_operation_id, validate_workflow};
use crate::{DEFAULT_WORKFLOW, SCHEMA_VERSION};

pub fn open_ro(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    Ok(conn)
}

pub fn open_rw(path: &Path) -> Result<Connection> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    Ok(conn)
}

/// Transactional, backup-verified migration from legacy schema (< v2) to canonical schema v2.
pub fn migrate_if_needed(db_path: &Path) -> Result<Option<Value>> {
    if !db_path.exists() {
        return Ok(None);
    }
    let cur_uv = {
        let ro = open_ro(db_path)?;
        check_schema_version_ro(&ro)?
    };
    if cur_uv == SCHEMA_VERSION {
        return Ok(None);
    }

    // Pin the source against concurrent writers until the snapshot and migration finish.
    let conn = open_rw(db_path)?;
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let cur_uv = check_schema_version_ro(&conn)?;
    if cur_uv == SCHEMA_VERSION {
        conn.execute_batch("ROLLBACK")?;
        return Ok(None);
    }
    let mut backup_path = db_path.with_extension("sqlite3.pre-v2.bak");
    if backup_path.exists() {
        backup_path = db_path.with_extension(format!("sqlite3.pre-v2.{}.bak", Uuid::new_v4()));
    }
    File::create_new(&backup_path)?;
    {
        let src = open_ro(db_path)?;
        let mut dst = Connection::open(&backup_path)?;
        let backup = Backup::new(&src, &mut dst)?;
        backup.run_to_completion(100, Duration::from_millis(10), None)?;
    }
    {
        let saved = open_ro(&backup_path)?;
        let integrity: String = saved.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let count = |c: &Connection| -> rusqlite::Result<i64> {
            let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='events')", [], |r| r.get(0))?;
            if !exists { return Ok(0); }
            c.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        };
        if integrity != "ok" || check_schema_version_ro(&saved)? != cur_uv || count(&saved)? != count(&conn)? {
            return Err(OntogenError::new("Legacy snapshot verification failed"));
        }
    }
    let backup_sha = file_sha256(&backup_path)?;
    if let Err(e) = ensure_schema(&conn) {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(e);
    }
    if let Err(e) = conn.execute_batch("COMMIT") {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(e.into());
    }

    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integrity != "ok" {
        return Err(OntogenError::new(format!(
            "Post-migration integrity_check failed: {integrity}. Backup preserved at {}",
            backup_path.display()
        )));
    }

    Ok(Some(json!({
        "migrated_from": cur_uv,
        "migrated_to": SCHEMA_VERSION,
        "backup_path": backup_path.display().to_string(),
        "backup_sha256": backup_sha,
    })))
}

pub fn open_ro_registry(workspace: &Path) -> Result<Connection> {
    let db_file = workspace.join(".ontogen").join("registry.sqlite3");
    if db_file.exists() {
        let conn = open_ro(&db_file)?;
        check_schema_version_ro(&conn)?;
        Ok(conn)
    } else {
        open_memory_schema()
    }
}

pub fn open_rw_registry(workspace: &Path) -> Result<Connection> {
    let db_file = workspace.join(".ontogen").join("registry.sqlite3");
    let _ = migrate_if_needed(&db_file)?;
    let conn = open_rw(&db_file)?;
    ensure_schema(&conn)?;
    Ok(conn)
}

pub fn open_memory_schema() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    ensure_schema(&conn)?;
    Ok(conn)
}

pub fn check_schema_version_ro(db: &Connection) -> Result<u32> {
    let uv: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if uv > SCHEMA_VERSION {
        return Err(OntogenError::new(format!(
            "Registry schema version {uv} is newer than supported version {SCHEMA_VERSION}. Upgrade Ontogen."
        )));
    }
    Ok(uv)
}

pub fn ensure_schema(db: &Connection) -> Result<u32> {
    check_schema_version_ro(db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS events (
            sequence INTEGER PRIMARY KEY,
            id TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL,
            recorded_at TEXT NOT NULL,
            data TEXT NOT NULL,
            operation_id TEXT
        );",
    )?;
    let mut has_op_id = false;
    {
        let mut stmt = db.prepare("PRAGMA table_info(events)")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "operation_id" {
                has_op_id = true;
                break;
            }
        }
    }
    if !has_op_id {
        db.execute("ALTER TABLE events ADD COLUMN operation_id TEXT", [])?;
    }
    db.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_events_operation_id
         ON events(operation_id) WHERE operation_id IS NOT NULL;",
    )?;
    db.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
    Ok(SCHEMA_VERSION)
}

pub fn has_events_table(db: &Connection) -> Result<bool> {
    let found: Option<i64> = db
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'events'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

pub fn find_operation(
    db: &Connection,
    op_id: Option<&str>,
    expected_kind: &str,
) -> Result<Option<Value>> {
    let Some(id) = validate_operation_id(op_id)? else {
        return Ok(None);
    };
    let row: Option<(String, String, String)> = db
        .query_row(
            "SELECT id, kind, data FROM events WHERE operation_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((row_id, row_kind, row_data)) = row else {
        return Ok(None);
    };
    if row_kind != expected_kind {
        return Err(OntogenError::new(format!(
            "Operation ID {id} was already used for '{row_kind}', cannot reuse for '{expected_kind}'."
        )));
    }
    let mut obj: Map<String, Value> = serde_json::from_str(&row_data)?;
    obj.insert("id".to_string(), Value::String(row_id));
    obj.insert("idempotent_replay".to_string(), Value::Bool(true));
    Ok(Some(Value::Object(obj)))
}

pub fn record(
    db: &Connection,
    kind: &str,
    data: Value,
    operation_id: Option<&str>,
) -> Result<Value> {
    validate_operation_id(operation_id)?;
    let hex = Uuid::new_v4().simple().to_string();
    let item_id = format!("{kind}-{}", &hex[..12]);
    let timestamp = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    let data_str = serde_json::to_string(&data)?;
    db.execute(
        "INSERT INTO events (id, kind, recorded_at, data, operation_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![item_id, kind, timestamp, data_str, operation_id],
    )?;
    let mut obj = match data {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    obj.insert("id".to_string(), Value::String(item_id));
    Ok(Value::Object(obj))
}

pub fn get_event(db: &Connection, item_id: &str, kind: &str) -> Result<Value> {
    let raw: Option<String> = db
        .query_row(
            "SELECT data FROM events WHERE id = ?1 AND kind = ?2",
            rusqlite::params![item_id, kind],
            |r| r.get(0),
        )
        .optional()?;
    let Some(raw_str) = raw else {
        return Err(OntogenError::new(format!("Unknown {kind} ID {item_id}.")));
    };
    Ok(serde_json::from_str(&raw_str)?)
}

pub fn file_sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn backup_registry(workspace: &Path, to: &Path, overwrite: bool) -> Result<Value> {
    let db_file = workspace.join(".ontogen").join("registry.sqlite3");
    if !db_file.exists() {
        return Err(OntogenError::new("No local registry.sqlite3 exists to back up."));
    }
    let dest = if to.is_absolute() {
        to.to_path_buf()
    } else {
        normalize_path(&std::env::current_dir()?).join(to)
    };
    if dest.exists() && !overwrite {
        return Err(OntogenError::new(format!(
            "Backup destination {} already exists. Pass --overwrite to replace it.",
            dest.display()
        )));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let suffix = &Uuid::new_v4().simple().to_string()[..8];
    let file_name = dest
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "backup.sqlite3".to_string());
    let tmp = dest
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".{file_name}.tmp-{suffix}"));

    let mut uv: u32 = 0;
    let mut count: i64 = 0;
    let res = (|| -> Result<()> {
        {
            let src = open_ro(&db_file)?;
            uv = check_schema_version_ro(&src)?;
            let mut dst = Connection::open(&tmp)?;
            dst.busy_timeout(Duration::from_secs(10))?;
            let backup = Backup::new(&src, &mut dst)?;
            backup.run_to_completion(100, Duration::from_millis(10), None)?;
        }
        {
            let ver = open_ro(&tmp)?;
            let integrity: String = ver.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            if integrity != "ok" {
                return Err(OntogenError::new(format!(
                    "Backup integrity check failed: {integrity}"
                )));
            }
            count = ver.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?;
        }
        Ok(())
    })();

    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    let digest = file_sha256(&tmp)?;
    if let Err(e) = fs::rename(&tmp, &dest) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    let bytes = fs::metadata(&dest)?.len();
    Ok(json!({
        "backup_path": dest.to_string_lossy(),
        "sha256": digest,
        "bytes": bytes,
        "schema_version": uv,
        "event_count": count,
    }))
}

pub fn restore_registry(
    workspace: &Path,
    from: &Path,
    expected_sha256: Option<&str>,
    no_safety_backup: bool,
) -> Result<Value> {
    let src_path = normalize_path(&fs::canonicalize(from)?);
    if !src_path.is_file() {
        return Err(OntogenError::new(format!(
            "Backup source {} is not a file.",
            src_path.display()
        )));
    }
    let actual_sha = file_sha256(&src_path)?;
    if let Some(exp) = expected_sha256 {
        if actual_sha.to_lowercase() != exp.trim().to_lowercase() {
            return Err(OntogenError::new(format!(
                "Backup SHA-256 mismatch: expected {exp}, got {actual_sha}."
            )));
        }
    }

    let (uv, count) = {
        let src = open_ro(&src_path).map_err(|e| {
            OntogenError::new(format!("Backup file is unreadable or corrupt: {e}"))
        })?;
        let integrity: String = src
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| OntogenError::new(format!("Backup file is unreadable or corrupt: {e}")))?;
        if integrity != "ok" {
            return Err(OntogenError::new(format!(
                "Backup file integrity check failed: {integrity}"
            )));
        }
        if !has_events_table(&src)? {
            return Err(OntogenError::new(
                "Backup file does not contain an events table.",
            ));
        }
        let uv = check_schema_version_ro(&src)?;
        let count: i64 = src.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?;
        (uv, count)
    };

    let db_dir = workspace.join(".ontogen");
    fs::create_dir_all(&db_dir)?;
    let live_db = db_dir.join("registry.sqlite3");

    let safety_path = if live_db.exists() && !no_safety_backup {
        let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let sp = db_dir.join(format!("registry.sqlite3.pre-restore-{stamp}.bak"));
        let cur_src = open_ro(&live_db)?;
        let mut cur_dst = Connection::open(&sp)?;
        let backup = Backup::new(&cur_src, &mut cur_dst)?;
        backup.run_to_completion(100, Duration::from_millis(10), None)?;
        Some(sp)
    } else {
        None
    };

    let suffix = &Uuid::new_v4().simple().to_string()[..8];
    let tmp_live = db_dir.join(format!(".registry.sqlite3.restore-{suffix}.tmp"));
    let copy_res = (|| -> Result<()> {
        {
            let src = open_ro(&src_path)?;
            let mut dst = Connection::open(&tmp_live)?;
            dst.busy_timeout(Duration::from_secs(10))?;
            let backup = Backup::new(&src, &mut dst)?;
            backup.run_to_completion(100, Duration::from_millis(10), None)?;
        }
        {
            let ver = open_ro(&tmp_live)?;
            let integrity: String = ver.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            if integrity != "ok" {
                return Err(OntogenError::new(
                    "Restored temporary database failed integrity check.",
                ));
            }
        }
        Ok(())
    })();

    if let Err(e) = copy_res {
        let _ = fs::remove_file(&tmp_live);
        return Err(e);
    }

    if let Err(e) = fs::rename(&tmp_live, &live_db) {
        let _ = fs::remove_file(&tmp_live);
        return Err(e.into());
    }

    Ok(json!({
        "restored_from": src_path.to_string_lossy(),
        "registry_path": live_db.to_string_lossy(),
        "sha256": actual_sha,
        "schema_version": uv,
        "event_count": count,
        "safety_backup": safety_path.map(|p| p.to_string_lossy().to_string()),
    }))
}

pub fn snapshot_active_state(workspace: &Path, workflow: Option<&str>) -> Result<Value> {
    let t0 = Instant::now();
    let wf = validate_workflow(workflow.unwrap_or(DEFAULT_WORKFLOW))?;
    let db_file = workspace.join(".ontogen").join("registry.sqlite3");
    let (uv, info) = if db_file.exists() {
        let ro_db = open_ro(&db_file)?;
        let uv = check_schema_version_ro(&ro_db)?;
        let info = active_recipe_info(&ro_db, workspace, wf)?;
        (uv, info)
    } else {
        let empty = open_memory_schema()?;
        let info = active_recipe_info(&empty, workspace, wf)?;
        (0u32, info)
    };
    let elapsed_ms = (t0.elapsed().as_secs_f64() * 1000.0 * 1000.0).round() / 1000.0;
    Ok(json!({
        "schema_version": uv,
        "workflow": wf,
        "active": info.active_id,
        "revision": info.revision_id,
        "applies_to": info.applies_to,
        "recipe": info.recipe,
        "source": info.source,
        "snapshot_ms": elapsed_ms,
    }))
}
