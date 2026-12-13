use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{SecondsFormat, Utc};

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
    let dir = workspace.join(".ontogen");
    fs::create_dir_all(&dir)?;
    let lock_path = dir.join("foreground.lock");
    let pid = std::process::id();
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false);
    fs::write(&lock_path, format!("pid={pid}\nacquired_at={now}\n"))?;
    Ok(ForegroundLease { lock_path })
}

pub fn is_foreground_active(workspace: &Path) -> bool {
    let lock_path = workspace.join(".ontogen").join("foreground.lock");
    let Ok(meta) = fs::metadata(&lock_path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    let age = SystemTime::now()
        .duration_since(modified)
        .unwrap_or(Duration::ZERO);
    age < Duration::from_secs(300)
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
