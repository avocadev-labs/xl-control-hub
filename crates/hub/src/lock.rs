//! The hub-running signal: an advisory lock (flock) on `hub.lock` in the hub's support folder,
//! held for the hub's lifetime. The kernel drops it when the process dies, so a crash never leaves
//! a stale "hub running". AVOCADO DRUMS probes it before opening the controller (DECISIONS #7).
//!
//! The release acknowledgement is the mirror image: AVOCADO DRUMS holds `drums-device.lock` in the
//! same folder exactly while it has the controller open. The hub opens the controller only once
//! that lock is free, so a hung AVOCADO DRUMS that still holds the port keeps the hub off it, and a
//! crashed one frees it with its process (DECISIONS #8).

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::config::{DRUMS_DEVICE_LOCK_FILE, HUB_LOCK_FILE};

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

/// True while AVOCADO DRUMS holds `dir/drums-device.lock`, i.e. still has the controller open. Probes
/// with a shared, non-blocking lock released at once (no file = not holding).
pub fn drums_holds_device(dir: &Path) -> bool {
    let Ok(file) = File::open(dir.join(DRUMS_DEVICE_LOCK_FILE)) else { return false };
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

/// Waits until `holds_device` reports false, checking every `poll`, and returns true. After `warn_after`
/// it reports once through `status` and keeps waiting: the hub never opens the port while AVOCADO DRUMS
/// claims it. Returns false if `running` goes false first (Ctrl-C).
pub fn wait_for_release(
    mut holds_device: impl FnMut() -> bool,
    running: &AtomicBool,
    warn_after: Duration,
    poll: Duration,
    mut status: impl FnMut(&str),
) -> bool {
    let start = Instant::now();
    let mut warned = false;
    while running.load(Ordering::SeqCst) {
        if !holds_device() {
            return true;
        }
        if !warned && start.elapsed() >= warn_after {
            warned = true;
            status(
                "LAUNCHCONTROL DRUMS still holds the Launch Control XL 3 (not responding?); waiting for it to let go",
            );
        }
        std::thread::sleep(poll);
    }
    false
}
