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

use ontogen_core::db::{get_event, open_ro};
use ontogen_core::error::{OntogenError, Result};
use ontogen_core::workspace::{path_matches_any, required_text, validate_operation_id, validate_workflow};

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
        "BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS runs (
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
        CREATE TABLE IF NOT EXISTS memory_decisions (
            memory_id TEXT PRIMARY KEY REFERENCES memories(id),
            decision_key TEXT NOT NULL CHECK (decision_key = 'export-format'),
            decision_value TEXT NOT NULL CHECK (decision_value IN ('csv', 'json'))
        );
        PRAGMA user_version = 2;
        COMMIT;",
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

fn has_memory_decisions(db: &Connection) -> Result<bool> {
    let version: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(version >= 2)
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
    decision: Option<(&str, &str)>,
    operation_id: Option<&str>,
) -> Result<Value> {
    validate_operation_id(operation_id)?;
    let wf = validate_workflow(workflow)?;
    let instr = required_text(instruction, "Memory instruction", 2000)?;
    let family = incident_family_id.unwrap_or(correction_id);
    if decision.is_some_and(|(key, value)| key != "export-format" || !matches!(value, "csv" | "json")) {
        return Err(OntogenError::new("Supported memory decision: export-format with csv or json."));
    }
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
    let tx = rusqlite::Transaction::new_unchecked(&db, rusqlite::TransactionBehavior::Immediate)?;
    if let Some(op_id) = operation_id {
        let existing = tx
            .query_row(
                "SELECT id, recorded_at, workflow, scope_globs_json, incident_family_id, instruction,
                        source_correction_id, status, decision_key, decision_value
                 FROM memories LEFT JOIN memory_decisions ON memory_id = id WHERE operation_id = ?1",
                [op_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?,
                         r.get::<_, Option<String>>(8)?, r.get::<_, Option<String>>(9)?)),
            )
            .optional()?;
        if let Some((id, recorded_at, e_wf, scope_json, fam, e_instr, source_id, status, key, value)) = existing {
            if key.as_deref().zip(value.as_deref()) != decision {
                return Err(OntogenError::new("Memory operation ID already recorded with a different decision."));
            }
            let scopes: Value = serde_json::from_str(&scope_json)?;
            return Ok(json!({
                "id": id,
                "recorded_at": recorded_at,
                "workflow": e_wf,
                "applies_to": scopes,
                "incident_family_id": fam,
                "source_correction_id": source_id,
                "instruction": e_instr,
                "status": status,
                "decision_key": key,
                "decision_value": value,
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
    tx.execute(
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

    if let Some((key, value)) = decision {
        tx.execute(
            "INSERT INTO memory_decisions (memory_id, decision_key, decision_value) VALUES (?1, ?2, ?3)",
            rusqlite::params![mem_id, key, value],
        )?;
    }
    tx.commit()?;

    Ok(json!({
        "id": mem_id,
        "decision_key": decision.map(|(key, _)| key),
        "decision_value": decision.map(|(_, value)| value),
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
    let columns = "id, recorded_at, workflow, scope_globs_json, incident_family_id,
                   source_correction_id, instruction, status, retired_at, retired_reason";
    let source = if has_memory_decisions(&db)? {
        "decision_key, decision_value FROM memories LEFT JOIN memory_decisions ON memory_id = id"
    } else {
        "NULL, NULL FROM memories"
    };
    let mut stmt = db.prepare(&format!("SELECT {columns}, {source} ORDER BY memories.rowid DESC"))?;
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
            "decision_key": r.get::<_, Option<String>>(10)?,
            "decision_value": r.get::<_, Option<String>>(11)?,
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
    pub decision_key: Option<String>,
    pub decision_value: Option<String>,
    pub target_path: Option<String>,
}

impl SelectedMemory {
    fn group(&self) -> (bool, &str, Option<&str>) {
        match self.decision_key.as_deref() {
            Some(key) => (true, key, self.target_path.as_deref()),
            None => (false, &self.incident_family_id, None),
        }
    }

    pub fn context_line(&self) -> String {
        match (&self.decision_key, &self.decision_value, &self.target_path) {
            (Some(key), Some(value), Some(target)) => {
                let path = json!(target);
                format!("- [{}] {key} for {path}: {value}", self.id)
            }
            _ => format!("- [{}] {}", self.id, self.instruction),
        }
    }

    fn comparison_value(&self) -> &str {
        self.decision_value.as_deref().unwrap_or(&self.instruction)
    }
}

pub fn select_active_memories(
    workspace: &Path,
    workflow: &str,
    changed_paths: &[String],
    target_paths: &[String],
    max_chars: usize,
    memory_override: Option<&str>,
    override_path: Option<&str>,
) -> Result<(Vec<SelectedMemory>, Vec<Value>)> {
    if override_path.is_some() && memory_override.is_none() {
        return Err(OntogenError::new("Override path requires a memory override."));
    }
    let mut seen = std::collections::BTreeSet::new();
    let targets: Vec<String> = target_paths.iter().map(|path| path.replace('\\', "/"))
        .filter(|path| seen.insert(path.clone())).collect();
    let override_path = override_path.map(|path| path.replace('\\', "/"));
    let Some(db) = open_standalone_ro(workspace)? else {
        if memory_override.is_some() {
            return Err(OntogenError::new("Memory override must name an active, applicable memory."));
        }
        return Ok((Vec::new(), Vec::new()));
    };
    let source = if has_memory_decisions(&db)? {
        "decision_key, decision_value FROM memories LEFT JOIN memory_decisions ON memory_id = id"
    } else {
        "NULL, NULL FROM memories"
    };
    let mut stmt = db.prepare(&format!(
        "SELECT id, scope_globs_json, incident_family_id, instruction, {source}
         WHERE workflow = ?1 AND status = 'active' ORDER BY memories.rowid ASC"
    ))?;
    let mut rows = stmt.query([workflow])?;
    let mut selected = Vec::new();

    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        let scope_json: String = r.get(1)?;
        let family: String = r.get(2)?;
        let instruction: String = r.get(3)?;
        let globs: Vec<String> = serde_json::from_str(&scope_json)?;
        let memory = SelectedMemory {
            id,
            instruction,
            incident_family_id: family,
            decision_key: r.get(4)?,
            decision_value: r.get(5)?,
            target_path: None,
        };
        if memory.decision_key.is_some() {
            for target in &targets {
                if path_matches_any(std::slice::from_ref(target), &globs) {
                    selected.push(SelectedMemory { target_path: Some(target.clone()), ..memory.clone() });
                }
            }
        } else if changed_paths.is_empty() || path_matches_any(changed_paths, &globs) {
            selected.push(memory);
        }
    }

    let override_memory = if let Some(id) = memory_override {
        let matching = selected.iter().filter(|memory| memory.id == id).collect::<Vec<_>>();
        if matching.first().is_some_and(|memory| memory.decision_key.is_some())
            && targets.len() > 1 && override_path.is_none()
        {
            return Err(OntogenError::new("A keyed memory override requires --memory-override-path for multiple targets."));
        }
        Some(matching.into_iter().find(|memory| match override_path.as_deref() {
            Some(path) => memory.target_path.as_deref() == Some(path),
            None => true,
        }).ok_or_else(|| OntogenError::new("Memory override must name an active, applicable memory for the target."))?)
    } else {
        None
    };
    let override_group = override_memory.map(SelectedMemory::group);

    // Detect conflicts before applying the context budget, independently per target.
    let mut groups = BTreeMap::<_, Vec<&SelectedMemory>>::new();
    for memory in &selected {
        groups.entry(memory.group()).or_default().push(memory);
    }
    let mut withheld = std::collections::BTreeSet::new();
    let mut conflicts = Vec::new();
    for ((keyed, group, target), memories) in groups {
        if !memories.iter().any(|memory| memory.comparison_value() != memories[0].comparison_value()) {
            continue;
        }
        let chosen = memory_override.filter(|_| override_group == Some((keyed, group, target)));
        if chosen.is_none() {
            withheld.insert((keyed, group, target));
        }
        conflicts.push(json!({
            "incident_family_id": (!keyed).then_some(group),
            "decision_key": keyed.then_some(group),
            "target_path": target,
            "memory_ids": memories.iter().map(|memory| &memory.id).collect::<Vec<_>>(),
            "alternatives": memories.iter().map(|memory| {
                let mut alternative = json!({"id": memory.id, "instruction": memory.instruction});
                if keyed {
                    alternative["decision_value"] = json!(memory.decision_value);
                }
                alternative
            }).collect::<Vec<_>>(),
            "selected_for_task": chosen,
            "suggested_compromise": "Continue checks that all alternatives permit. Defer the disputed decision and ask the owner to choose a memory for this task.",
        }));
    }

    let mut context = Vec::new();
    let mut total_chars = override_memory.map_or(0, |memory| memory.context_line().len() + 1);
    if total_chars > max_chars {
        return Err(OntogenError::new("Memory override exceeds the context budget."));
    }
    for memory in &selected {
        if override_group == Some(memory.group()) {
            if memory_override == Some(memory.id.as_str()) {
                context.push(memory.clone());
            }
            continue;
        }
        if withheld.contains(&memory.group()) {
            continue;
        }
        let chars = memory.context_line().len() + 1;
        if total_chars + chars <= max_chars {
            total_chars += chars;
            context.push(memory.clone());
        }
    }

    Ok((context, conflicts))
}
