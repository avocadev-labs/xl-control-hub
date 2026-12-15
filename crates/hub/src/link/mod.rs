//! PRK-4 link (docs/LINK_PROTOCOL.md): finds PRK-4 plugin instances by their Unix sockets, keeps
//! the picked one connected and reconnects when it comes back. Controller mapping is H3+.

mod client;
mod manager;

pub use client::{Instance, LinkClient, PROTOCOL_VERSION, read_frame, write_frame};
pub use manager::LinkManager;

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
