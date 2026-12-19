//! PRK-4 link (docs/LINK_PROTOCOL.md; design, limits and security: PRK-4 `docs/DECISIONS.md` §33):
//! finds PRK-4 plugin instances by their Unix sockets, keeps the picked one connected and
//! reconnects when it comes back, on its own thread (`LinkService`). Events (`changed`/`preset`) are subscribed on every connect.

mod client;
mod manager;
mod service;
mod stale;

pub use client::{
    DFAM_PLUGIN, Instance, LIRA_PLUGIN, LinkClient, PRK4_PLUGIN, PROTOCOL_VERSION, QUASAR_PLUGIN, read_frame,
    write_frame,
};
pub use manager::LinkManager;
pub use service::{Command, LinkService, LinkUpdate, coalesce};
pub use stale::{is_stale, pid_alive, socket_pid};

use std::path::PathBuf;

/// Environment override of the socket folder (tests); PRK-4 reads the same variable.
pub const SOCK_DIR_ENV: &str = "XLCH_SOCK_DIR";

/// `~/Library/Application Support/XLControlHub/sock`, or `$XLCH_SOCK_DIR`.
pub fn socket_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(SOCK_DIR_ENV) {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/XLControlHub/sock"))
}
