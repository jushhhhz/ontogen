use std::fs;
use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::audit::{
    AuditDepth, AuditExecutionState, AuditQueueEntry, AuditRequest, AuditSchedulingPolicy,
    AuditTrigger, AuditUrgencyFactors, AuditUrgencyWeights,
};
use crate::changelog::{append_journal_event, detect_git_change_event};
use crate::discovery::discover_project;
use crate::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchedulerState {
    pub paused: bool,
    pub updated_at: String,
    #[serde(default)]
    pub last_dispatch_epoch_secs: Option<u64>,
}

impl Default for SchedulerState {
    fn default() -> Self {
        Self {
            paused: false,
            updated_at: Utc::now().to_rfc3339(),
            last_dispatch_epoch_secs: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditHistoryRecord {
    pub audit_id: String,
    pub completed_at: String,
    pub trigger: AuditTrigger,
    pub depth: AuditDepth,
    pub source_revision: String,
    pub coverage_mode: String,
    pub bypassed_delay: bool,
    #[serde(default)]
    pub checkpoint_id: Option<String>,
    #[serde(default)]
    pub report_sha256: Option<String>,
    #[serde(default)]
    pub finding_count: Option<usize>,
}

pub fn composite_revision(disc: &crate::discovery::ProjectDiscovery) -> String {
    disc.git_head
        .as_ref()
        .map(|h| format!("{h}:{}", disc.fingerprint))
        .unwrap_or_else(|| disc.fingerprint.clone())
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

pub fn read_scheduler_state(workspace_root: &Path) -> Result<SchedulerState> {
    let path = workspace_root
        .join(".advisor")
        .join("audits")
        .join("scheduler-state.json");
    if !path.exists() {
        return Ok(SchedulerState::default());
    }
    Ok(serde_json::from_str(&fs::read_to_string(&path)?)?)
}

pub fn write_scheduler_state(workspace_root: &Path, state: &SchedulerState) -> Result<()> {
    let audits_dir = workspace_root.join(".advisor").join("audits");
    fs::create_dir_all(&audits_dir)?;
    let path = audits_dir.join("scheduler-state.json");
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(state)?.as_bytes())?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn set_paused(workspace_root: &Path, paused: bool) -> Result<SchedulerState> {
    let mut state = read_scheduler_state(workspace_root)?;
    state.paused = paused;
    state.updated_at = Utc::now().to_rfc3339();
    write_scheduler_state(workspace_root, &state)?;
    Ok(state)
}

pub fn is_paused(workspace_root: &Path) -> Result<bool> {
    Ok(read_scheduler_state(workspace_root)?.paused)
}

pub fn read_audit_history(workspace_root: &Path) -> Result<Vec<AuditHistoryRecord>> {
    let path = workspace_root.join(".advisor").join("audits").join("history.jsonl");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&path)?;
    let mut out = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if !t.is_empty() {
            out.push(serde_json::from_str::<AuditHistoryRecord>(t)?);
        }
    }
    Ok(out)
}

/// Dispatch the next eligible queued audit, enforcing debounce, concurrency, pause, and stale invalidation.
pub fn dispatch_next_audit(
    workspace_root: &Path,
    current_revision: &str,
    now_epoch_secs: u64,
    policy: &AuditSchedulingPolicy,
) -> Result<Option<AuditHistoryRecord>> {
    let mut state = read_scheduler_state(workspace_root)?;
    let mut queue = read_queue(workspace_root)?;

    let running_count = queue
        .iter()
        .filter(|e| e.state == AuditExecutionState::Running)
        .count();
    if running_count >= policy.max_concurrent_audits {
        return Ok(None);
    }

    for entry in &mut queue {
        if entry.state == AuditExecutionState::Queued && entry.source_revision != current_revision {
            entry.state = AuditExecutionState::Superseded;
        }
    }

    let eligible_idx = queue.iter().position(|e| {
        if e.state != AuditExecutionState::Queued {
            return false;
        }
        let bypass = e.request.bypass_delay && policy.critical_violation_bypass;
        if state.paused && !bypass {
            return false;
        }
        if !bypass {
            if let Some(last) = state.last_dispatch_epoch_secs {
                if now_epoch_secs.saturating_sub(last) < policy.debounce_seconds {
                    return false;
                }
            }
        }
        true
    });

    let Some(idx) = eligible_idx else {
        write_queue(workspace_root, &queue)?;
        return Ok(None);
    };

    let bypassed = queue[idx].request.bypass_delay && policy.critical_violation_bypass;
    queue[idx].state = AuditExecutionState::Running;
    write_queue(workspace_root, &queue)?;

    let bundle = match crate::assess_workspace(
        workspace_root,
        &crate::AssessOptions {
            depth: queue[idx].request.depth,
            write_checkpoint: false,
            quick: matches!(queue[idx].request.depth, AuditDepth::Level1MicroAudit),
        },
    ) {
        Ok(b) => b,
        Err(e) => {
            queue[idx].state = AuditExecutionState::Failed;
            let _ = write_queue(workspace_root, &queue);
            return Err(e);
        }
    };

    let report_json = serde_json::to_vec(&bundle)?;
    use sha2::{Digest, Sha256};
    let report_sha: String = Sha256::digest(&report_json)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    queue[idx].state = AuditExecutionState::Completed;
    let record = AuditHistoryRecord {
        audit_id: queue[idx].audit_id.clone(),
        completed_at: Utc::now().to_rfc3339(),
        trigger: queue[idx].request.trigger,
        depth: queue[idx].request.depth,
        source_revision: queue[idx].source_revision.clone(),
        coverage_mode: bundle.checkpoint.coverage_mode.clone(),
        bypassed_delay: bypassed,
        checkpoint_id: Some(bundle.checkpoint.checkpoint_id.clone()),
        report_sha256: Some(report_sha),
        finding_count: Some(bundle.findings.len()),
    };

    let mut history = read_audit_history(workspace_root)?;
    history.push(record.clone());
    let audits_dir = workspace_root.join(".advisor").join("audits");
    fs::create_dir_all(&audits_dir)?;
    let hist_path = audits_dir.join("history.jsonl");
    let mut buf = String::new();
    for h in &history {
        buf.push_str(&serde_json::to_string(h)?);
        buf.push('\n');
    }
    let tmp = hist_path.with_extension("tmp");
    fs::write(&tmp, buf.as_bytes())?;
    fs::rename(&tmp, &hist_path)?;

    state.last_dispatch_epoch_secs = Some(now_epoch_secs);
    state.updated_at = Utc::now().to_rfc3339();
    write_scheduler_state(workspace_root, &state)?;
    write_queue(workspace_root, &queue)?;

    Ok(Some(record))
}

/// Lightweight, fail-open active-session `Stop` hook handler.
/// Records meaningful changes to `.advisor/journal.jsonl` and enqueues a Level 1 micro-audit if not paused.
pub fn run_hook_stop(workspace_root: &Path) -> Result<serde_json::Value> {
    let discovery = discover_project(workspace_root)?;
    let rev = composite_revision(&discovery);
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
