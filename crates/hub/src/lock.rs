//! The hub-running signal: an advisory lock (flock) on `hub.lock` in the hub's support folder,
//! held for the hub's lifetime. The kernel drops it when the process dies, so a crash never leaves
//! a stale "hub running". AVOCADO DRUMS probes it before opening the controller (DECISIONS #7).

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::HUB_LOCK_FILE;

/// How often and how long acquiring retries: AVOCADO DRUMS' probe holds a shared lock for a moment.
const RETRIES: u32 = 20;
const RETRY_GAP: Duration = Duration::from_millis(10);

/// The hub's support folder (`~/Library/Application Support/XLControlHub`).
pub fn support_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/XLControlHub"))
}

/// The held lock; dropping it (or the process ending) releases it.
#[derive(Debug)]
pub struct HubLock {
    _file: File,
}

impl HubLock {
    /// Takes the exclusive lock on `dir/hub.lock`, creating both if needed.
    /// Errors if another hub holds it or the file cannot be opened.
    pub fn acquire(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(HUB_LOCK_FILE);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for _ in 0..RETRIES {
            match file.try_lock() {
                Ok(()) => return Ok(Self { _file: file }),
                Err(TryLockError::WouldBlock) => std::thread::sleep(RETRY_GAP),
                Err(TryLockError::Error(e)) => return Err(format!("{}: {e}", path.display())),
            }
        }
        Err("another XL Control Hub is running".into())
    }
}
