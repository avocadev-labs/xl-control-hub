//! The stale-socket rule shared with PRK-4 (docs/LINK_PROTOCOL.md "Stale sockets"): a `.sock`
//! file is removed only when connecting is refused AND the pid in its name is not running, and
//! never when the pid is this process.

use nix::errno::Errno;
use nix::sys::signal::kill;
use nix::unistd::Pid;
use std::io::ErrorKind;
use std::os::unix::net::UnixStream;
use std::path::Path;

/// The pid of a `<pid>-<instance>.sock` file name; `None` for anything else.
pub fn socket_pid(path: &Path) -> Option<u32> {
    if path.extension()? != "sock" {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    stem.split_once('-')?.0.parse().ok()
}

/// Whether a process with this pid exists (`kill(pid, 0)`; `EPERM` still means it exists).
pub fn pid_alive(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    if raw <= 0 {
        return false;
    }
    matches!(kill(Pid::from_raw(raw), None), Ok(()) | Err(Errno::EPERM))
}

/// Whether `path` is a socket left by a crashed instance and may be deleted.
pub fn is_stale(path: &Path) -> bool {
    let Some(pid) = socket_pid(path) else {
        return false;
    };
    if pid == std::process::id() || pid_alive(pid) {
        return false;
    }
    matches!(UnixStream::connect(path), Err(e) if e.kind() == ErrorKind::ConnectionRefused)
}
