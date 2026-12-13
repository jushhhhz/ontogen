use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{ADVISOR_SCHEMA_VERSION, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ChangeCategory {
    Added,
    Changed,
    Fixed,
    Removed,
    Deprecated,
    Security,
    Performance,
    Architecture,
    Refactor,
    Documentation,
    Dependency,
    Migration,
    Configuration,
    Testing,
    Evaluation,
    Packaging,
}

impl ChangeCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Changed => "Changed",
            Self::Fixed => "Fixed",
            Self::Removed => "Removed",
            Self::Deprecated => "Deprecated",
            Self::Security => "Security",
            Self::Performance => "Performance",
            Self::Architecture => "Architecture",
            Self::Refactor => "Refactor",
            Self::Documentation => "Documentation",
            Self::Dependency => "Dependency",
            Self::Migration => "Migration",
            Self::Configuration => "Configuration",
            Self::Testing => "Testing",
            Self::Evaluation => "Evaluation",
            Self::Packaging => "Packaging",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSignificance {
    Minor,
    Major,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeEvent {
    pub schema_version: String,
    pub change_id: String,
    pub timestamp: String,
    pub checkpoint_id: String,
    pub source_revision: String,
    pub affected_files: Vec<String>,
    pub category: ChangeCategory,
    pub significance: ChangeSignificance,
    pub summary: String,
    pub reverted: bool,
    pub verification_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconcileResult {
    pub changed: bool,
    pub active_events: usize,
    pub reverted_events: usize,
    pub changelog_path: String,
}

const MANAGED_START: &str = "<!-- advisor:managed:start -->";
const MANAGED_END: &str = "<!-- advisor:managed:end -->";

/// Exclude Advisor-owned outputs, secrets, runtime DBs, and build artifacts.
pub fn sanitize_affected_files(files: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for f in files {
        let norm = f.replace('\\', "/");
        let lower = norm.to_ascii_lowercase();
        if lower.starts_with(".advisor/")
            || lower == ".advisor"
            || lower == "changelog.md"
            || lower.ends_with("/changelog.md")
            || lower.starts_with("target/")
            || lower.starts_with("node_modules/")
            || lower == ".env"
            || lower.contains("/.env")
            || lower.ends_with(".pem")
            || lower.ends_with(".key")
            || lower.ends_with(".sqlite3")
            || lower.ends_with(".db")
            || lower.ends_with(".gguf")
        {
            continue;
        }
        out.push(norm);
    }
    out.sort();
    out.dedup();
    out
}

pub fn compute_change_id(source_revision: &str, affected_files: &[String], summary: &str) -> String {
    let mut h = Sha256::new();
    h.update(source_revision.as_bytes());
    for f in affected_files {
        h.update(b"\0");
        h.update(f.as_bytes());
    }
    h.update(b"\0");
    h.update(summary.as_bytes());
    let hex = format!("{:x}", h.finalize());
    format!("chg-{}", &hex[..12])
}

pub fn read_journal_events(workspace_root: &Path) -> Result<Vec<ChangeEvent>> {
    let path = workspace_root.join(".advisor").join("journal.jsonl");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(&path)?;
    let mut events = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        events.push(serde_json::from_str::<ChangeEvent>(trimmed)?);
    }
    Ok(events)
}

/// Append a `ChangeEvent` to `.advisor/journal.jsonl` idempotently by `change_id`.
/// Returns `Ok(true)` if appended, `Ok(false)` if already present.
pub fn append_journal_event(workspace_root: &Path, mut event: ChangeEvent) -> Result<bool> {
    event.affected_files = sanitize_affected_files(&event.affected_files);
    if event.change_id.is_empty() {
        event.change_id = compute_change_id(&event.source_revision, &event.affected_files, &event.summary);
    }

    let mut existing = read_journal_events(workspace_root)?;
    if existing.iter().any(|e| e.change_id == event.change_id) {
        return Ok(false);
    }
    existing.push(event);

    let adv_dir = workspace_root.join(".advisor");
    fs::create_dir_all(&adv_dir)?;
    let journal_path = adv_dir.join("journal.jsonl");
    let mut buf = String::new();
    for e in &existing {
        buf.push_str(&serde_json::to_string(e)?);
        buf.push('\n');
    }
    atomic_write_str(&journal_path, &buf)?;
    Ok(true)
}

/// Inspect `git status --porcelain` read-only and build a `ChangeEvent` if meaningful files changed.
pub fn detect_git_change_event(workspace_root: &Path, checkpoint_id: &str) -> Result<Option<ChangeEvent>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(workspace_root)
        .args(["status", "--porcelain"])
        .output();
    let out = match out {
        Ok(o) if o.status.success() => o,
        _ => return Ok(None),
    };

    let raw_files: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let trimmed = l.trim();
            if trimmed.len() >= 3 {
                Some(trimmed[2..].trim().trim_matches('"').to_string())
            } else {
                None
            }
        })
        .collect();

    let affected = sanitize_affected_files(&raw_files);
    if affected.is_empty() {
        return Ok(None);
    }

    let rev = Command::new("git")
        .arg("-C")
        .arg(workspace_root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "uncommitted".to_string());

    let summary = format!("Observed changes in {} file(s): {}", affected.len(), affected.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
    let change_id = compute_change_id(&rev, &affected, &summary);

    Ok(Some(ChangeEvent {
        schema_version: ADVISOR_SCHEMA_VERSION.to_string(),
        change_id,
        timestamp: Utc::now().to_rfc3339(),
        checkpoint_id: checkpoint_id.to_string(),
        source_revision: rev,
        affected_files: affected,
        category: ChangeCategory::Changed,
        significance: ChangeSignificance::Minor,
        summary,
        reverted: false,
        verification_status: "pending".to_string(),
    }))
}

/// Reconcile `.advisor/journal.jsonl` into `CHANGELOG.md` under `## [Unreleased]` idempotently,
/// preserving manual entries and excluding reverted events.
pub fn reconcile_changelog(workspace_root: &Path) -> Result<ReconcileResult> {
    let events = read_journal_events(workspace_root)?;
    let mut active_events = 0usize;
    let mut reverted_events = 0usize;
    let mut grouped: BTreeMap<ChangeCategory, Vec<String>> = BTreeMap::new();

    for e in &events {
        if e.reverted {
            reverted_events += 1;
            continue;
        }
        active_events += 1;
        grouped
            .entry(e.category)
            .or_default()
            .push(format!("- {} (`{}`)", e.summary, e.change_id));
    }

    let mut managed_block = String::from(MANAGED_START);
    managed_block.push('\n');
    for (cat, items) in &grouped {
        managed_block.push_str(&format!("### {}\n", cat.as_str()));
        for item in items {
            managed_block.push_str(item);
            managed_block.push('\n');
        }
    }
    managed_block.push_str(MANAGED_END);

    let changelog_path = workspace_root.join("CHANGELOG.md");
    let existing = if changelog_path.exists() {
        fs::read_to_string(&changelog_path)?
    } else {
        "# Changelog\n\n## [Unreleased]\n".to_string()
    };

    let updated = if let (Some(start_idx), Some(end_idx)) = (existing.find(MANAGED_START), existing.find(MANAGED_END)) {
        let after_end = end_idx + MANAGED_END.len();
        format!("{}{}{}", &existing[..start_idx], managed_block, &existing[after_end..])
    } else if let Some(unrel_idx) = existing.find("## [Unreleased]") {
        let insert_pos = unrel_idx + "## [Unreleased]".len();
        format!("{}\n\n{}{}", &existing[..insert_pos], managed_block, &existing[insert_pos..])
    } else {
        format!("{}\n\n## [Unreleased]\n\n{}\n", existing.trim_end(), managed_block)
    };

    let changed = updated != existing;
    if changed {
        atomic_write_str(&changelog_path, &updated)?;
    }

    Ok(ReconcileResult {
        changed,
        active_events,
        reverted_events,
        changelog_path: changelog_path.display().to_string(),
    })
}

fn atomic_write_str(path: &Path, content: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}
