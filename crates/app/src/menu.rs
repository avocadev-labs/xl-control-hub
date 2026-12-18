//! The status item menu as plain data (built from the latest snapshot), so it is tested without
//! AppKit. `main.rs` turns it into a native menu and rebuilds it only when it changes.

use std::collections::HashSet;

use serde_json::Value;

use crate::prk4_app;

/// Menu id of "Open Hub window…".
pub const OPEN: &str = "open";
/// Menu id of "Quit".
pub const QUIT: &str = "quit";
/// Prefix of instrument ids; the rest is a `--pick` argument, validated again on click.
pub const PICK_PREFIX: &str = "pick:";
/// Menu id of the always-present "PRK-4" entry while no standalone PRK-4 is linked: launch it.
pub const LAUNCH_PRK4: &str = "launch:prk4";
/// Label of the standalone PRK-4 entry (linked or not).
pub const PRK4_LABEL: &str = "PRK-4";

/// One menu line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Greyed-out information line.
    Info(String),
    /// An instrument; `id` = [`PICK_PREFIX`] + `--pick` argument.
    Pick { id: String, label: String, checked: bool },
    /// Separator.
    Separator,
    /// A command (`OPEN`, `QUIT`).
    Command { id: &'static str, label: &'static str },
}

/// The menu for `snapshot` (`None` before the session started); `stopped` = why the session ended.
/// `standalone(pid)` says which linked PRK-4 is the standalone app: it is listed as "PRK-4"; when
/// none is linked a "PRK-4" entry that launches it takes its place. Plugin instances stay as they are.
pub fn entries(snapshot: Option<&Value>, stopped: Option<&str>, standalone: &dyn Fn(u32) -> bool) -> Vec<Entry> {
    let first = stopped.map_or_else(|| device_line(snapshot), |reason| format!("Hub stopped: {reason}"));
    let mut entries = vec![Entry::Info(first)];
    if let Some(snapshot) = snapshot {
        entries.push(Entry::Separator);
        entries.push(Entry::Info("Instrument".into()));
        entries.extend(instrument_entries(snapshot, standalone));
    }
    entries.push(Entry::Separator);
    entries.push(Entry::Command { id: OPEN, label: "Open Hub window…" });
    entries.push(Entry::Command { id: QUIT, label: "Quit" });
    entries
}

/// The link keys of the PRK-4 instances `snapshot` lists.
pub fn prk4_keys(snapshot: Option<&Value>) -> Vec<String> {
    choice_ids(snapshot).filter_map(prk4_key).map(str::to_owned).collect()
}

/// `snapshot` without the PRK-4 instances of `pids` (held back while their process lookup runs).
pub fn without_pids(snapshot: &Value, pids: &HashSet<u32>) -> Value {
    let mut snapshot = snapshot.clone();
    if let Some(choices) = snapshot.get_mut("choices").and_then(Value::as_array_mut) {
        choices.retain(|c| {
            let pid = c.get("id").and_then(Value::as_str).and_then(prk4_key).and_then(prk4_app::key_pid);
            !pid.is_some_and(|pid| pids.contains(&pid))
        });
    }
    snapshot
}

/// The pids of the PRK-4 instances `snapshot` lists.
pub fn prk4_pids(snapshot: Option<&Value>) -> Vec<u32> {
    choice_ids(snapshot).filter_map(prk4_key).filter_map(prk4_app::key_pid).collect()
}

fn instrument_entries(snapshot: &Value, standalone: &dyn Fn(u32) -> bool) -> Vec<Entry> {
    let current = snapshot.get("choice").and_then(Value::as_str).unwrap_or("auto");
    let mut picks = Vec::new();
    let mut standalone_listed = false;
    for choice in snapshot.get("choices").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
        let (Some(id), Some(label)) =
            (choice.get("id").and_then(Value::as_str), choice.get("label").and_then(Value::as_str))
        else {
            continue;
        };
        let is_standalone = !standalone_listed && prk4_key(id).and_then(prk4_app::key_pid).is_some_and(standalone);
        standalone_listed |= is_standalone;
        let label = if is_standalone { PRK4_LABEL } else { label };
        picks.push(Entry::Pick { id: format!("{PICK_PREFIX}{id}"), label: label.to_owned(), checked: id == current });
    }
    if !standalone_listed {
        let at = picks.iter().position(|e| !matches!(e, Entry::Pick { id, .. } if id == "pick:auto"));
        let launch = Entry::Pick { id: LAUNCH_PRK4.into(), label: PRK4_LABEL.into(), checked: false };
        picks.insert(at.unwrap_or(picks.len()), launch);
    }
    picks
}

fn choice_ids(snapshot: Option<&Value>) -> impl Iterator<Item = &str> {
    snapshot
        .and_then(|s| s.get("choices"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| c.get("id").and_then(Value::as_str))
}

/// The link key of a `prk4:<key>` choice id.
pub fn prk4_key(id: &str) -> Option<&str> {
    id.strip_prefix("prk4:")
}

/// `Launch Control XL 3: connected · PRK-4` and similar.
pub fn device_line(snapshot: Option<&Value>) -> String {
    let Some(snapshot) = snapshot else { return "Launch Control XL 3: starting…".into() };
    let profile = snapshot.get("profile").and_then(Value::as_str).unwrap_or("?");
    if let Some(to) = snapshot.get("handedBack").and_then(Value::as_str) {
        return format!("Launch Control XL 3: handed back to {to}");
    }
    if snapshot.get("connected").and_then(Value::as_bool) == Some(true) {
        format!("Launch Control XL 3: connected · {profile}")
    } else {
        "Launch Control XL 3: not connected".into()
    }
}

/// Status item icon size in pixels (the mock-up's XL glyph at 2x: a frame with three faders).
pub const ICON_SIZE: (u32, u32) = (32, 24);

/// The icon as RGBA, black on transparent (a template image: macOS tints it for the menu bar).
pub fn icon_rgba() -> Vec<u8> {
    let (width, height) = ICON_SIZE;
    (0..height)
        .flat_map(|y| (0..width).map(move |x| icon_pixel(x, y)))
        .flat_map(|on| if on { [0, 0, 0, 255] } else { [0, 0, 0, 0] })
        .collect()
}

fn icon_pixel(x: u32, y: u32) -> bool {
    let (width, height) = ICON_SIZE;
    let corner = (x < 3 || x > width - 4) && (y < 3 || y > height - 4);
    let frame = (x <= 1 || x >= width - 2 || y <= 1 || y >= height - 2) && !corner;
    let fader = [8, 16, 24].iter().any(|c| x == *c || x == c - 1) && (6..18).contains(&y);
    frame || fader
}
