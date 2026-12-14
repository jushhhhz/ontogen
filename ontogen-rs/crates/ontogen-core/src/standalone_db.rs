use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::{get_event, open_ro};
use crate::error::{OntogenError, Result};
use crate::workspace::{path_matches_any, required_text, validate_operation_id, validate_workflow};
use crate::DEFAULT_WORKFLOW;

pub const STANDALONE_SCHEMA_VERSION: u32 = 2;

fn standalone_db_path(workspace: &Path) -> PathBuf {
    workspace.join(".ontogen").join("standalone.sqlite3")
}

pub fn ensure_standalone_schema(db: &Connection) -> Result<()> {
    let uv: u32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if uv > STANDALONE_SCHEMA_VERSION {
        return Err(OntogenError::new(format!(
            "Standalone schema version {uv} is newer than supported version {STANDALONE_SCHEMA_VERSION}."
        )));
    }
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS runs (
            id TEXT PRIMARY KEY,
            recorded_at TEXT NOT NULL,
            workflow TEXT NOT NULL,
            model_sha256 TEXT NOT NULL,
            recipe_id TEXT NOT NULL,
            recipe_revision TEXT NOT NULL,
            memory_ids_json TEXT NOT NULL,
            task_blob TEXT NOT NULL,
            diff_blob TEXT,
            log_blob TEXT,
            prompt_blob TEXT NOT NULL,
            response_json TEXT NOT NULL,
            verdict TEXT NOT NULL,
            cited_refs_json TEXT NOT NULL,
            valid_spans INTEGER NOT NULL,
            context_overflow INTEGER NOT NULL,
            peak_rss_mb REAL,
            wall_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS memories (
            id TEXT PRIMARY KEY,
            recorded_at TEXT NOT NULL,
            workflow TEXT NOT NULL,
            scope_globs_json TEXT NOT NULL,
            incident_family_id TEXT NOT NULL,
            source_correction_id TEXT NOT NULL,
            instruction TEXT NOT NULL,
            status TEXT NOT NULL,
            retired_at TEXT,
            retired_reason TEXT,
            operation_id TEXT UNIQUE
        );
        CREATE TABLE IF NOT EXISTS model_revisions (
            sha256 TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            path TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            registered_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS eval_sessions (
            id TEXT PRIMARY KEY,
            created_at TEXT NOT NULL,
            suite_sha256 TEXT NOT NULL,
            arm_a_label TEXT NOT NULL,
            arm_b_label TEXT NOT NULL,
            seed INTEGER NOT NULL,
            blind_map_json TEXT NOT NULL,
            packet_json TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS eval_grades (
            session_id TEXT NOT NULL,
            case_id TEXT NOT NULL,
            graded_at TEXT NOT NULL,
            left_pass INTEGER NOT NULL,
            right_pass INTEGER NOT NULL,
            left_unsupported_supported INTEGER NOT NULL,
            right_unsupported_supported INTEGER NOT NULL,
            notes TEXT,
            PRIMARY KEY (session_id, case_id)
        );
        CREATE TABLE IF NOT EXISTS chat_threads (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS chat_messages (
            id TEXT PRIMARY KEY,
            thread_id TEXT NOT NULL,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            kind TEXT NOT NULL DEFAULT 'chat',
            meta_json TEXT,
            created_at TEXT NOT NULL
        );
        PRAGMA user_version = 2;",
    )?;
    Ok(())
}

pub fn open_standalone_rw(workspace: &Path) -> Result<Connection> {
    let path = standalone_db_path(workspace);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(&path)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    ensure_standalone_schema(&conn)?;
    Ok(conn)
}

pub fn open_standalone_ro(workspace: &Path) -> Result<Option<Connection>> {
    let path = standalone_db_path(workspace);
    if !path.exists() {
        return Ok(None);
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(&path, flags)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    let uv: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if uv > STANDALONE_SCHEMA_VERSION {
        return Err(OntogenError::new(format!(
            "Standalone schema version {uv} is newer than supported version {STANDALONE_SCHEMA_VERSION}."
        )));
    }
    Ok(Some(conn))
}

pub fn write_blob(workspace: &Path, bytes: &[u8]) -> Result<String> {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let sha: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let blobs_dir = workspace.join(".ontogen").join("blobs");
    fs::create_dir_all(&blobs_dir)?;
    let target = blobs_dir.join(&sha);
    if target.exists() {
        return Ok(sha);
    }
    let tmp = blobs_dir.join(format!(".tmp-{}", &Uuid::new_v4().simple().to_string()[..12]));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if let Err(e) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        if !target.exists() {
            return Err(e.into());
        }
    }
    Ok(sha)
}

pub fn read_blob(workspace: &Path, sha256: &str) -> Result<Vec<u8>> {
    let path = workspace.join(".ontogen").join("blobs").join(sha256);
    let bytes = fs::read(&path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if actual != sha256 {
        return Err(OntogenError::new(format!(
            "Blob {sha256} failed SHA-256 verification (got {actual})."
        )));
    }
    Ok(bytes)
}

pub fn register_model_revision(
    db: &Connection,
    sha256: &str,
    name: &str,
    path: &Path,
    bytes: u64,
) -> Result<()> {
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    db.execute(
        "INSERT OR IGNORE INTO model_revisions (sha256, name, path, bytes, registered_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![sha256, name, path.to_string_lossy().as_ref(), bytes as i64, now],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn record_run(
    db: &Connection,
    workflow: &str,
    model_sha256: &str,
    recipe_id: &str,
    recipe_revision: &str,
    memory_ids: &[String],
    task_blob: &str,
    diff_blob: Option<&str>,
    log_blob: Option<&str>,
    prompt_blob: &str,
    response_json: &str,
    verdict: &str,
    cited_refs: &[String],
    valid_spans: bool,
    context_overflow: bool,
    peak_rss_mb: Option<f64>,
    wall_ms: u128,
) -> Result<String> {
    let run_id = format!("run-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    db.execute(
        "INSERT INTO runs (
            id, recorded_at, workflow, model_sha256, recipe_id, recipe_revision,
            memory_ids_json, task_blob, diff_blob, log_blob, prompt_blob,
            response_json, verdict, cited_refs_json, valid_spans, context_overflow,
            peak_rss_mb, wall_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        rusqlite::params![
            run_id,
            now,
            workflow,
            model_sha256,
            recipe_id,
            recipe_revision,
            serde_json::to_string(memory_ids)?,
            task_blob,
            diff_blob,
            log_blob,
            prompt_blob,
            response_json,
            verdict,
            serde_json::to_string(cited_refs)?,
            if valid_spans { 1 } else { 0 },
            if context_overflow { 1 } else { 0 },
            peak_rss_mb,
            wall_ms as i64,
        ],
    )?;
    Ok(run_id)
}

pub fn cmd_remember(
    workspace: &Path,
    correction_id: &str,
    instruction: &str,
    workflow: &str,
    applies_to: &[String],
    incident_family_id: Option<&str>,
    operation_id: Option<&str>,
) -> Result<Value> {
    validate_operation_id(operation_id)?;
    let wf = validate_workflow(workflow)?;
    let instr = required_text(instruction, "Memory instruction", 2000)?;
    let family = incident_family_id.unwrap_or(correction_id);
    let reg_path = workspace.join(".ontogen").join("registry.sqlite3");
    if !reg_path.exists() {
        return Err(OntogenError::new(format!(
            "No registry.sqlite3 found; cannot verify correction ID {correction_id}."
        )));
    }
    {
        let reg_db = open_ro(&reg_path)?;
        get_event(&reg_db, correction_id, "feedback")?;
    }

    let db = open_standalone_rw(workspace)?;
    if let Some(op_id) = operation_id {
        let existing: Option<(String, String, String, String, String, String)> = db
            .query_row(
                "SELECT id, recorded_at, workflow, scope_globs_json, incident_family_id, instruction
                 FROM memories WHERE operation_id = ?1",
                [op_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;
        if let Some((id, recorded_at, e_wf, scope_json, fam, e_instr)) = existing {
            let scopes: Value = serde_json::from_str(&scope_json)?;
            return Ok(json!({
                "id": id,
                "recorded_at": recorded_at,
                "workflow": e_wf,
                "applies_to": scopes,
                "incident_family_id": fam,
                "source_correction_id": correction_id,
                "instruction": e_instr,
                "status": "active",
                "idempotent_replay": true,
            }));
        }
    }

    let norm_applies: Vec<String> = if applies_to.is_empty() {
        vec!["*".to_string()]
    } else {
        applies_to.iter().map(|p| p.replace('\\', "/")).collect()
    };
    let mem_id = format!("mem-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    let scope_json = serde_json::to_string(&norm_applies)?;
    db.execute(
        "INSERT INTO memories (
            id, recorded_at, workflow, scope_globs_json, incident_family_id,
            source_correction_id, instruction, status, operation_id
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', ?8)",
        rusqlite::params![
            mem_id,
            now,
            wf,
            scope_json,
            family,
            correction_id,
            instr,
            operation_id
        ],
    )?;

    Ok(json!({
        "id": mem_id,
        "recorded_at": now,
        "workflow": wf,
        "applies_to": norm_applies,
        "incident_family_id": family,
        "source_correction_id": correction_id,
        "instruction": instr,
        "status": "active",
    }))
}

pub fn cmd_memory_list(
    workspace: &Path,
    workflow: Option<&str>,
    include_retired: bool,
) -> Result<Value> {
    if let Some(wf) = workflow {
        validate_workflow(wf)?;
    }
    let Some(db) = open_standalone_ro(workspace)? else {
        return Ok(json!({ "memories": [], "count": 0 }));
    };
    let mut stmt = db.prepare(
        "SELECT id, recorded_at, workflow, scope_globs_json, incident_family_id,
                source_correction_id, instruction, status, retired_at, retired_reason
         FROM memories ORDER BY rowid DESC",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let wf: String = r.get(2)?;
        let status: String = r.get(7)?;
        if let Some(filter) = workflow {
            if wf != filter {
                continue;
            }
        }
        if !include_retired && status != "active" {
            continue;
        }
        let scopes: Value = serde_json::from_str(&r.get::<_, String>(3)?)?;
        out.push(json!({
            "id": r.get::<_, String>(0)?,
            "recorded_at": r.get::<_, String>(1)?,
            "workflow": wf,
            "applies_to": scopes,
            "incident_family_id": r.get::<_, String>(4)?,
            "source_correction_id": r.get::<_, String>(5)?,
            "instruction": r.get::<_, String>(6)?,
            "status": status,
            "retired_at": r.get::<_, Option<String>>(8)?,
            "retired_reason": r.get::<_, Option<String>>(9)?,
        }));
    }
    let count = out.len();
    Ok(json!({ "memories": out, "count": count }))
}

pub fn cmd_memory_retire(workspace: &Path, memory_id: &str, reason: &str) -> Result<Value> {
    let reason_txt = required_text(reason, "Retire reason", 2000)?;
    let db = open_standalone_rw(workspace)?;
    let status: Option<String> = db
        .query_row(
            "SELECT status FROM memories WHERE id = ?1",
            [memory_id],
            |r| r.get(0),
        )
        .optional()?;
    match status.as_deref() {
        None => return Err(OntogenError::new(format!("Unknown memory ID {memory_id}."))),
        Some("retired") => {
            return Err(OntogenError::new(format!(
                "Memory {memory_id} is already retired."
            )));
        }
        _ => {}
    }
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    db.execute(
        "UPDATE memories SET status = 'retired', retired_at = ?1, retired_reason = ?2 WHERE id = ?3",
        rusqlite::params![now, reason_txt, memory_id],
    )?;
    Ok(json!({
        "id": memory_id,
        "status": "retired",
        "retired_at": now,
        "retired_reason": reason_txt,
    }))
}

#[derive(Debug, Clone)]
pub struct SelectedMemory {
    pub id: String,
    pub instruction: String,
    pub incident_family_id: String,
}

pub fn select_active_memories(
    workspace: &Path,
    workflow: &str,
    changed_paths: &[String],
    max_chars: usize,
) -> Result<(Vec<SelectedMemory>, Vec<Value>)> {
    let Some(db) = open_standalone_ro(workspace)? else {
        return Ok((Vec::new(), Vec::new()));
    };
    let mut stmt = db.prepare(
        "SELECT id, scope_globs_json, incident_family_id, instruction
         FROM memories WHERE workflow = ?1 AND status = 'active' ORDER BY rowid ASC",
    )?;
    let mut rows = stmt.query([workflow])?;
    let mut selected = Vec::new();
    let mut total_chars = 0usize;
    let mut by_scope: BTreeMap<String, Vec<String>> = BTreeMap::new();

    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let scope_json: String = r.get(1)?;
        let family: String = r.get(2)?;
        let instruction: String = r.get(3)?;
        let globs: Vec<String> = serde_json::from_str(&scope_json)?;
        let matches = if changed_paths.is_empty() {
            true
        } else {
            path_matches_any(changed_paths, &globs)
        };
        if !matches {
            continue;
        }
        if total_chars + instruction.len() > max_chars && !selected.is_empty() {
            continue;
        }
        total_chars += instruction.len();
        by_scope.entry(scope_json).or_default().push(id.clone());
        selected.push(SelectedMemory {
            id,
            instruction,
            incident_family_id: family,
        });
    }

    let conflicts: Vec<Value> = by_scope
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(scope, ids)| {
            json!({
                "scope": scope,
                "memory_ids": ids,
                "note": "Multiple active memories share equal specificity; both included until resolved.",
            })
        })
        .collect();

    Ok((selected, conflicts))
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn create_chat_thread(ws: &Path, title: &str) -> Result<Value> {
    let conn = open_standalone_rw(ws)?;
    let id = format!("thr-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let ts = now_iso();
    let t = if title.trim().is_empty() { "New Conversation" } else { title.trim() };
    conn.execute(
        "INSERT INTO chat_threads (id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
        (&id, t, &ts, &ts),
    )?;
    Ok(json!({ "id": id, "title": t, "created_at": ts, "updated_at": ts }))
}

pub fn list_chat_threads(ws: &Path) -> Result<Vec<Value>> {
    let Some(conn) = open_standalone_ro(ws)? else {
        return Ok(vec![]);
    };
    let mut stmt = conn.prepare(
        "SELECT id, title, created_at, updated_at FROM chat_threads ORDER BY updated_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "title": r.get::<_, String>(1)?,
            "created_at": r.get::<_, String>(2)?,
            "updated_at": r.get::<_, String>(3)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn get_chat_messages(ws: &Path, thread_id: &str) -> Result<Vec<Value>> {
    let Some(conn) = open_standalone_ro(ws)? else {
        return Ok(vec![]);
    };
    let mut stmt = conn.prepare(
        "SELECT id, thread_id, role, content, kind, meta_json, created_at
         FROM chat_messages WHERE thread_id = ?1 ORDER BY created_at ASC, rowid ASC",
    )?;
    let rows = stmt.query_map([thread_id], |r| {
        let meta_s: Option<String> = r.get(5)?;
        let meta: Value = meta_s
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "thread_id": r.get::<_, String>(1)?,
            "role": r.get::<_, String>(2)?,
            "content": r.get::<_, String>(3)?,
            "kind": r.get::<_, String>(4)?,
            "meta": meta,
            "created_at": r.get::<_, String>(6)?,
        }))
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn append_chat_message(
    ws: &Path,
    thread_id: &str,
    role: &str,
    content: &str,
    kind: &str,
    meta: Option<&Value>,
) -> Result<Value> {
    let conn = open_standalone_rw(ws)?;
    let id = format!("msg-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let ts = now_iso();
    let meta_s = meta.map(|v| v.to_string());
    conn.execute(
        "INSERT INTO chat_messages (id, thread_id, role, content, kind, meta_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        (&id, thread_id, role, content, kind, &meta_s, &ts),
    )?;
    conn.execute(
        "UPDATE chat_threads SET updated_at = ?1 WHERE id = ?2",
        (&ts, thread_id),
    )?;
    Ok(json!({
        "id": id,
        "thread_id": thread_id,
        "role": role,
        "content": content,
        "kind": kind,
        "meta": meta.cloned().unwrap_or(Value::Null),
        "created_at": ts,
    }))
}

pub fn delete_chat_thread(ws: &Path, thread_id: &str) -> Result<()> {
    let conn = open_standalone_rw(ws)?;
    conn.execute("DELETE FROM chat_messages WHERE thread_id = ?1", [thread_id])?;
    conn.execute("DELETE FROM chat_threads WHERE id = ?1", [thread_id])?;
    Ok(())
}

pub fn get_daily_usage_heatmap(ws: &Path, days: i64) -> Result<Value> {
    let today = Utc::now().date_naive();
    let mut by_day: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    if let Some(conn) = open_standalone_ro(ws)? {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT substr(created_at, 1, 10), meta_json FROM chat_messages WHERE role = 'assistant'",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            }) {
                for r in rows.flatten() {
                    let toks = r
                        .1
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .and_then(|v| v["usage"]["total_tokens"].as_u64())
                        .unwrap_or(0);
                    let entry = by_day.entry(r.0).or_insert((0, 0));
                    entry.0 += 1;
                    entry.1 += toks;
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare("SELECT substr(recorded_at, 1, 10) FROM runs") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for r in rows.flatten() {
                    let entry = by_day.entry(r).or_insert((0, 0));
                    entry.0 += 1;
                }
            }
        }
    }

    let mut series = Vec::with_capacity(days.max(1) as usize);
    let mut total_tokens = 0u64;
    for offset in (0..days.max(1)).rev() {
        let d = (today - chrono::Duration::days(offset)).format("%Y-%m-%d").to_string();
        let (count, tokens) = by_day.get(&d).copied().unwrap_or((0, 0));
        total_tokens += tokens;
        series.push(json!({ "date": d, "count": count, "tokens": tokens }));
    }
    let today_key = today.format("%Y-%m-%d").to_string();
    let (today_count, today_tokens) = by_day.get(&today_key).copied().unwrap_or((0, 0));
    Ok(json!({
        "days": series,
        "today_count": today_count,
        "today_tokens": today_tokens,
        "total_tokens": total_tokens,
    }))
}
