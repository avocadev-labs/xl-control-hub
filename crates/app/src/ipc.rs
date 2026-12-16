//! Messages from the webview, validated at the boundary: anything malformed, too long or unknown
//! is rejected before it reaches the Hub.

use serde_json::Value;
use xl_control_hub::choice::{self, Target};

/// Longest message the window may send (bytes).
pub const MAX_MESSAGE: usize = 512;

/// A validated request from the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Use this instrument (`None` = automatic).
    Pick(Option<Target>),
    /// Forget the remembered choice (the window asked for confirmation first).
    RestoreDefaults,
    /// Hide the window.
    Hide,
    /// Quit the app (hands the controller back).
    Quit,
}

/// Parses one IPC message body: `{"type":"pick","choice":"<--pick arg>"}`, `{"type":"restoreDefaults"}`,
/// `{"type":"hide"}` or `{"type":"quit"}`.
pub fn parse(body: &str) -> Result<Request, String> {
    if body.len() > MAX_MESSAGE {
        return Err(format!("message too long ({} bytes)", body.len()));
    }
    let value: Value = serde_json::from_str(body).map_err(|e| format!("not JSON: {e}"))?;
    let kind = value.get("type").and_then(Value::as_str).ok_or("missing \"type\"")?;
    match kind {
        "pick" => {
            let arg = value.get("choice").and_then(Value::as_str).ok_or("pick without \"choice\"")?;
            choice::parse_pick(arg).map(Request::Pick)
        }
        "restoreDefaults" => Ok(Request::RestoreDefaults),
        "hide" => Ok(Request::Hide),
        "quit" => Ok(Request::Quit),
        other => Err(format!("unknown message type {other:?}")),
    }
}
