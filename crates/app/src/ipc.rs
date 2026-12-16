//! Messages from the webview, validated at the boundary: anything malformed, too long or unknown
//! is rejected before it reaches the Hub.

use std::time::{Duration, Instant};

use serde_json::Value;
use xl_control_hub::choice::{self, Target};

/// Longest message the window may send (bytes).
pub const MAX_MESSAGE: usize = 512;

/// A validated request from the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Use this instrument (`None` = automatic).
    Pick(Option<Target>),
    /// Step 1 of restore defaults: the window shows its confirm buttons; nothing changes yet.
    RestoreDefaultsRequest,
    /// Step 2: the user confirmed. Applied only through [`RestoreGate`] after step 1.
    RestoreDefaults,
    /// Open the save panel and export the settings.
    ExportSettings,
    /// Open the open panel and validate a settings file (nothing is applied yet).
    ImportSettings,
    /// The user confirmed the listed import changes. Applied only if an import is pending.
    ImportApply,
    /// The user dismissed the pending import.
    ImportCancel,
    /// Hide the window.
    Hide,
    /// Quit the app (hands the controller back).
    Quit,
}

/// Parses one IPC message body: `{"type":"pick","choice":"<--pick arg>"}`,
/// `{"type":"restoreDefaultsRequest"}`, `{"type":"restoreDefaults","confirm":true}`,
/// `{"type":"exportSettings"}`, `{"type":"importSettings"}`, `{"type":"importApply","confirm":true}`,
/// `{"type":"importCancel"}`, `{"type":"hide"}` or `{"type":"quit"}`.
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
        "restoreDefaultsRequest" => Ok(Request::RestoreDefaultsRequest),
        "restoreDefaults" => match value.get("confirm").and_then(Value::as_bool) {
            Some(true) => Ok(Request::RestoreDefaults),
            _ => Err("restoreDefaults without \"confirm\":true".into()),
        },
        "exportSettings" => Ok(Request::ExportSettings),
        "importSettings" => Ok(Request::ImportSettings),
        "importApply" => match value.get("confirm").and_then(Value::as_bool) {
            Some(true) => Ok(Request::ImportApply),
            _ => Err("importApply without \"confirm\":true".into()),
        },
        "importCancel" => Ok(Request::ImportCancel),
        "hide" => Ok(Request::Hide),
        "quit" => Ok(Request::Quit),
        other => Err(format!("unknown message type {other:?}")),
    }
}

/// How long a restore-defaults request waits for its confirmation.
pub const RESTORE_CONFIRM_WINDOW: Duration = Duration::from_secs(60);

/// Two-step restore defaults on the Rust side: a confirmation counts only right after a request,
/// so a single stray message cannot wipe the remembered choice.
#[derive(Debug, Default)]
pub struct RestoreGate {
    requested_at: Option<Instant>,
}

impl RestoreGate {
    /// Step 1: remember when the window asked.
    pub fn request(&mut self, now: Instant) {
        self.requested_at = Some(now);
    }

    /// Step 2: true if a request came within [`RESTORE_CONFIRM_WINDOW`]; either way the request is used up.
    pub fn confirm(&mut self, now: Instant) -> bool {
        self.requested_at.take().is_some_and(|at| now.saturating_duration_since(at) <= RESTORE_CONFIRM_WINDOW)
    }
}

/// True for the only page the window may show: the inline HTML (`about:blank`, wry loads it with no
/// base URL). Everything else (network, files, `data:`, `javascript:`) is blocked.
pub fn navigation_allowed(url: &str) -> bool {
    url == "about:blank" || url.starts_with("about:blank#")
}
