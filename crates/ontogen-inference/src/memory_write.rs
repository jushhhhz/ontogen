use crate::{
    memory_doctor::open,
    standalone_db::{STANDALONE_SCHEMA_VERSION, ensure_standalone_schema},
};
use chrono::{SecondsFormat, Utc};
use ontogen_core::{
    db::get_event,
    error::{OntogenError, Result},
    workspace::{required_text, validate_operation_id, validate_workflow},
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};
use uuid::Uuid;

const STORE: &str = "standalone.sqlite3";
fn unverifiable() -> OntogenError {
    OntogenError::new("replay_unverifiable: request identity cannot be established")
}
fn migration() -> OntogenError {
    OntogenError::new(
        "migration_required: legacy memory store is read-only until verified recovery is available",
    )
}
fn canonical(scopes: &[String]) -> Result<Vec<String>> {
    let mut paths = Vec::new();
    for s in scopes {
        let path = s.replace('\\', "/");
        if path.contains(':')
            || path.chars().any(char::is_control)
            || path
                .split('/')
                .any(|part| part.trim() != part || matches!(part, "" | "." | ".."))
        {
            return Err(OntogenError::new(
                "invalid_scope: use a relative path or glob",
            ));
        }
        paths.push(path);
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

// Never open an existing file through the schema-initializing connection.
// Validate once read-only and repeat under the write reservation.
fn existing(
    dir: &Path,
    validate: impl Fn(&Connection) -> Result<Option<Value>>,
    apply: impl Fn(&Connection) -> Result<Value>,
) -> Result<Value> {
    let mut db = Connection::open_with_flags(
        dir.join(STORE),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_secs(10))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if tx.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? != STANDALONE_SCHEMA_VERSION
    {
        return Err(migration());
    }
    if let Some(receipt) = validate(&tx)? {
        return Ok(receipt);
    }
    let receipt = apply(&tx)?;
    tx.commit()?;
    Ok(receipt)
}

// Publish a complete first database without overwriting a competing creator.
// Staging is on the same filesystem, with no fallback to an unsafe overwrite.
fn first_write(dir: &Path, apply: impl Fn(&Connection) -> Result<Value>) -> Result<Option<Value>> {
    let stage = dir.join(format!(".memory-{}.tmp", Uuid::new_v4()));
    fs::File::create_new(&stage)?;
    let result = (|| {
        let mut db = Connection::open(&stage)?;
        ensure_standalone_schema(&db)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let receipt = apply(&tx)?;
        tx.commit()?;
        db.close().map_err(|(_, e)| e)?;
        match fs::hard_link(&stage, dir.join(STORE)) {
            Ok(()) => Ok(Some(receipt)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(None),
            Err(e) => Err(e.into()),
        }
    })();
    if fs::remove_file(&stage).is_err() {
        return Err(OntogenError::new(
            "staging_cleanup_failed: inspect operation outcome before retry",
        ));
    }
    result
}

struct Request<'a> {
    source: &'a str,
    instruction: &'a str,
    workflow: &'a str,
    family: &'a str,
    scopes: Vec<String>,
    decision: Option<(&'a str, &'a str)>,
    operation: Option<&'a str>,
}
impl Request<'_> {
    fn replay(&self, db: &Connection) -> Result<Option<Value>> {
        let Some(id) = self.operation else {
            return Ok(None);
        };
        let mut stmt = db
            .prepare(
                "SELECT id, recorded_at, workflow, scope_globs_json, incident_family_id,
            instruction, source_correction_id, status, decision_key, decision_value
            FROM memories LEFT JOIN memory_decisions ON memory_id=id WHERE operation_id=?1 LIMIT 2",
            )
            .map_err(|_| unverifiable())?;
        let mut rows = stmt.query([id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let text = |i: usize| row.get::<_, String>(i).map_err(|_| unverifiable());
        let scopes: Vec<String> = serde_json::from_str(&text(3)?).map_err(|_| unverifiable())?;
        let key: Option<String> = row.get(8)?;
        let value: Option<String> = row.get(9)?;
        let status = text(7)?;
        if scopes.is_empty()
            || key.is_some() != value.is_some()
            || !matches!(status.as_str(), "active" | "retired")
        {
            return Err(unverifiable());
        }
        let stored = canonical(&scopes).map_err(|_| unverifiable())?;
        let fields = (text(0)?, text(1)?, text(2)?, text(4)?, text(5)?, text(6)?);
        if rows.next()?.is_some() {
            return Err(unverifiable());
        }
        let (memory, at, wf, family, instruction, source) = fields;
        if wf != self.workflow
            || family != self.family
            || instruction != self.instruction
            || source != self.source
            || stored != self.scopes
            || key.as_deref().zip(value.as_deref()) != self.decision
        {
            return Err(OntogenError::new(
                "operation_mismatch: memory operation ID already recorded with different terms",
            ));
        }
        Ok(Some(
            json!({"id":memory,"recorded_at":at,"workflow":wf,"applies_to":scopes,
            "incident_family_id":family,"source_correction_id":source,"instruction":instruction,
            "status":"active","current_status":status,"decision_key":key,"decision_value":value,
            "idempotent_replay":true}),
        ))
    }

    fn insert(&self, db: &Connection) -> Result<Value> {
        let id = format!("mem-{}", &Uuid::new_v4().simple().to_string()[..12]);
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
        db.execute(
            "INSERT INTO memories (id, recorded_at, workflow, scope_globs_json,
            incident_family_id, source_correction_id, instruction, status, operation_id)
            VALUES (?1,?2,?3,?4,?5,?6,?7,'active',?8)",
            params![
                id,
                now,
                self.workflow,
                serde_json::to_string(&self.scopes)?,
                self.family,
                self.source,
                self.instruction,
                self.operation
            ],
        )?;
        if let Some((key, value)) = self.decision {
            db.execute("INSERT INTO memory_decisions (memory_id,decision_key,decision_value) VALUES (?1,?2,?3)",params![id,key,value])?;
        }
        Ok(
            json!({"id":id,"recorded_at":now,"workflow":self.workflow,"applies_to":self.scopes,
            "incident_family_id":self.family,"source_correction_id":self.source,"instruction":self.instruction,
            "status":"active","decision_key":self.decision.map(|d|d.0),"decision_value":self.decision.map(|d|d.1)}),
        )
    }
}

#[allow(clippy::too_many_arguments)]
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
    required_text(instruction, "Memory instruction", 2000)?;
    if decision.is_some_and(|(k, v)| k != "export-format" || !matches!(v, "csv" | "json")) {
        return Err(OntogenError::new(
            "Supported memory decision: export-format with csv or json.",
        ));
    }
    let req = Request {
        source: correction_id,
        instruction,
        workflow: wf,
        family: incident_family_id.unwrap_or(correction_id),
        scopes: if applies_to.is_empty() {
            vec!["*".into()]
        } else {
            canonical(applies_to)?
        },
        decision,
        operation: operation_id,
    };
    let dir = workspace.join(".ontogen");
    // Keep the registry read transaction alive through standalone commit.
    let (registry, _) = open(&dir, "registry.sqlite3")?
        .ok_or_else(|| OntogenError::new("Missing registry.sqlite3"))?;
    let event = get_event(&registry, correction_id, "feedback")?;
    if event["workflow"].as_str() != Some(wf) {
        return Err(OntogenError::new(
            "workflow_mismatch: feedback must belong to the requested workflow",
        ));
    }
    if let Some((db, version)) = open(&dir, STORE)? {
        if version != STANDALONE_SCHEMA_VERSION {
            return Err(if operation_id.is_some() {
                unverifiable()
            } else {
                migration()
            });
        }
        if let Some(receipt) = req.replay(&db)? {
            return Ok(receipt);
        }
    } else if let Some(receipt) = first_write(&dir, |db| req.insert(db))? {
        return Ok(receipt);
    }
    existing(&dir, |db| req.replay(db), |db| req.insert(db))
}

pub fn cmd_memory_retire(workspace: &Path, memory_id: &str, reason: &str) -> Result<Value> {
    let reason = required_text(reason, "Retire reason", 2000)?;
    let dir = workspace.join(".ontogen");
    let unknown = || OntogenError::new(format!("Unknown memory ID {memory_id}."));
    let validate = |db: &Connection| -> Result<Option<Value>> {
        let status: Option<String> = db
            .query_row(
                "SELECT status FROM memories WHERE id=?1",
                [memory_id],
                |r| r.get(0),
            )
            .optional()?;
        match status.as_deref() {
            Some("active") => Ok(None),
            Some("retired") => Err(OntogenError::new(format!(
                "Memory {memory_id} is already retired."
            ))),
            None => Err(unknown()),
            _ => Err(OntogenError::new("invalid_status")),
        }
    };
    {
        let (db, version) = open(&dir, STORE)?.ok_or_else(unknown)?;
        if version != STANDALONE_SCHEMA_VERSION {
            return Err(migration());
        }
        validate(&db)?;
    }
    existing(&dir, validate, |tx| {
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
        if tx.execute("UPDATE memories SET status='retired',retired_at=?1,retired_reason=?2 WHERE id=?3 AND status='active'",params![now,reason,memory_id])?!=1{
            return Err(OntogenError::new("Retirement conflict"));
        }
        Ok(json!({"id":memory_id,"status":"retired","retired_at":now,"retired_reason":reason}))
    })
}
