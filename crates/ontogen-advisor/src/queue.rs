use std::fs;
use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::audit::{
    AuditDepth, AuditExecutionState, AuditQueueEntry, AuditRequest, AuditTrigger,
    AuditUrgencyFactors, AuditUrgencyWeights,
};
use crate::changelog::{append_journal_event, detect_git_change_event};
use crate::discovery::discover_project;
use crate::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchedulerState {
    pub paused: bool,
    pub updated_at: String,
}

impl Default for SchedulerState {
    fn default() -> Self {
        Self {
            paused: false,
            updated_at: Utc::now().to_rfc3339(),
        }
    }
}

pub fn read_queue(workspace_root: &Path) -> Result<Vec<AuditQueueEntry>> {
    let path = workspace_root.join(".advisor").join("audits").join("queue.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&content)?)
}

pub fn write_queue(workspace_root: &Path, entries: &[AuditQueueEntry]) -> Result<()> {
    let audits_dir = workspace_root.join(".advisor").join("audits");
    fs::create_dir_all(&audits_dir)?;
    let path = audits_dir.join("queue.json");
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(entries)?.as_bytes())?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Enqueue an audit entry, deduplicating identical `(trigger, scope, source_revision)` entries
/// and marking queued entries for older revisions as `Superseded`.
pub fn enqueue_audit(workspace_root: &Path, entry: AuditQueueEntry) -> Result<bool> {
    let mut queue = read_queue(workspace_root)?;

    for existing in &mut queue {
        if existing.state == AuditExecutionState::Queued
            && existing.source_revision != entry.source_revision
        {
            existing.state = AuditExecutionState::Superseded;
        }
    }

    let is_dup = queue.iter().any(|e| {
        e.state == AuditExecutionState::Queued
            && e.request.trigger == entry.request.trigger
            && e.request.scope == entry.request.scope
            && e.source_revision == entry.source_revision
    });

    if is_dup {
        write_queue(workspace_root, &queue)?;
        return Ok(false);
    }

    queue.push(entry);
    write_queue(workspace_root, &queue)?;
    Ok(true)
}

pub fn set_paused(workspace_root: &Path, paused: bool) -> Result<SchedulerState> {
    let audits_dir = workspace_root.join(".advisor").join("audits");
    fs::create_dir_all(&audits_dir)?;
    let state = SchedulerState {
        paused,
        updated_at: Utc::now().to_rfc3339(),
    };
    let path = audits_dir.join("scheduler-state.json");
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&state)?.as_bytes())?;
    fs::rename(&tmp, &path)?;
    Ok(state)
}

pub fn is_paused(workspace_root: &Path) -> Result<bool> {
    let path = workspace_root
        .join(".advisor")
        .join("audits")
        .join("scheduler-state.json");
    if !path.exists() {
        return Ok(false);
    }
    let state: SchedulerState = serde_json::from_str(&fs::read_to_string(&path)?)?;
    Ok(state.paused)
}

/// Lightweight, fail-open active-session `Stop` hook handler.
/// Records meaningful changes to `.advisor/journal.jsonl` and enqueues a Level 1 micro-audit if not paused.
pub fn run_hook_stop(workspace_root: &Path) -> Result<serde_json::Value> {
    let discovery = discover_project(workspace_root)?;
    let rev = discovery
        .git_head
        .clone()
        .unwrap_or_else(|| discovery.fingerprint.clone());
    let chk_id = format!("hook-stop-{}", Utc::now().format("%Y%m%dT%H%M%SZ"));

    let mut journal_recorded = false;
    if let Some(event) = detect_git_change_event(&discovery.root, &chk_id)? {
        journal_recorded = append_journal_event(&discovery.root, event)?;
    }

    let paused = is_paused(&discovery.root)?;
    let mut audit_enqueued = false;
    if journal_recorded && !paused {
        let urgency = AuditUrgencyFactors::default()
            .compute_urgency(&AuditUrgencyWeights::default(), false, false);
        let entry = AuditQueueEntry {
            audit_id: format!("aud-{}", Utc::now().format("%Y%m%dT%H%M%SZ")),
            state: AuditExecutionState::Queued,
            request: AuditRequest {
                trigger: AuditTrigger::ChangeTriggered,
                depth: AuditDepth::Level1MicroAudit,
                bypass_delay: false,
                rationale: "Meaningful change detected at session stop hook".to_string(),
                scope: vec!["workspace".to_string()],
            },
            urgency,
            source_revision: rev,
        };
        audit_enqueued = enqueue_audit(&discovery.root, entry)?;
    }

    Ok(json!({
        "hook": "stop",
        "journal_recorded": journal_recorded,
        "audit_enqueued": audit_enqueued,
        "paused": paused
    }))
}
