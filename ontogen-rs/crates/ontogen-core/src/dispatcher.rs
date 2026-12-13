use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{SecondsFormat, Utc};
use uuid::Uuid;

use crate::error::Result;

pub struct ForegroundLease {
    lock_path: PathBuf,
}

impl Drop for ForegroundLease {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock_path);
    }
}

pub fn acquire_foreground_lease(workspace: &Path) -> Result<ForegroundLease> {
    let dir = workspace.join(".ontogen").join("leases");
    fs::create_dir_all(&dir)?;
    let lock_path = dir.join(format!("fg-{}.lock", Uuid::new_v4().simple()));
    let pid = std::process::id();
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    fs::write(&lock_path, format!("pid={pid}\nacquired_at={now}\n"))?;
    Ok(ForegroundLease { lock_path })
}

pub fn is_foreground_active(workspace: &Path) -> bool {
    let dir = workspace.join(".ontogen").join("leases");
    let Ok(entries) = fs::read_dir(&dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Ok(meta) = fs::metadata(&p) else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            return true;
        };
        let age = SystemTime::now()
            .duration_since(modified)
            .unwrap_or(Duration::ZERO);
        if age < Duration::from_secs(300) {
            return true;
        }
    }
    false
}

pub fn wait_for_background_slot(workspace: &Path, max_wait_ms: u64) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_millis(max_wait_ms);
    while is_foreground_active(workspace) {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn overlapping_foreground_leases_stay_active_until_last_drop() {
        let d = tempdir().unwrap();
        let l1 = acquire_foreground_lease(d.path()).unwrap();
        let l2 = acquire_foreground_lease(d.path()).unwrap();
        assert!(is_foreground_active(d.path()));
        drop(l1);
        assert!(is_foreground_active(d.path()));
        drop(l2);
        assert!(!is_foreground_active(d.path()));
    }
}
