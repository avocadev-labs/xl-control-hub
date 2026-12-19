//! XL Control Hub menu bar app: the Hub session on its own thread ([`hub_thread`]), a status item
//! menu ([`menu`]) and a webview window ([`window`]) that talk to it through a validated JSON
//! channel ([`ipc`]). `main.rs` only wires them together.

pub mod hub_thread;
pub mod instrument_app;
pub mod ipc;
pub mod menu;
pub mod quit;
pub mod registry;
pub mod settings_dialog;
pub mod view;
