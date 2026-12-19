//! The status item menu as plain data (built from the latest snapshot), so it is tested without
//! AppKit. `main.rs` turns it into a native menu and rebuilds it only when it changes.

use std::collections::HashSet;

use serde_json::Value;

use crate::instrument_app;
use crate::registry::{InstrumentApp, Link};

/// Menu id of "Open Hub window…".
pub const OPEN: &str = "open";
/// Menu id of "Quit".
pub const QUIT: &str = "quit";
/// Prefix of instrument ids; the rest is a `--pick` argument, validated again on click.
pub const PICK_PREFIX: &str = "pick:";
/// Prefix of the always-present entry of an instrument app whose standalone is not linked; the
/// rest is its bundle id (launch it). Looked up again in the app list on click.
pub const LAUNCH_PREFIX: &str = "launch:";
/// The picker label of a QUASAR-23 instance (its `hello` plugin name).
const QUASAR_LABEL: &str = "QUASAR-23";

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
/// `apps` are the always-present instrument apps; `standalone(pid)` gives the bundle id of the app
/// whose standalone runs as `pid`. A linked standalone is listed under its app's name (once per
/// app); an app with none linked gets a launch entry instead. Plugin instances stay as they are.
pub fn entries(
    snapshot: Option<&Value>,
    stopped: Option<&str>,
    apps: &[InstrumentApp],
    standalone: &dyn Fn(u32) -> Option<String>,
) -> Vec<Entry> {
    let first = stopped.map_or_else(|| device_line(snapshot), |reason| format!("Hub stopped: {reason}"));
    let mut entries = vec![Entry::Info(first)];
    if let Some(snapshot) = snapshot {
        entries.push(Entry::Separator);
        entries.push(Entry::Info("Instrument".into()));
        entries.extend(instrument_entries(snapshot, apps, standalone));
    }
    entries.push(Entry::Separator);
    entries.push(Entry::Command { id: OPEN, label: "Open Hub window…" });
    entries.push(Entry::Command { id: QUIT, label: "Quit" });
    entries
}

/// The choice ids `snapshot` lists (`auto`, `drums`, `prk4:<key>`…).
pub fn choice_id_list(snapshot: Option<&Value>) -> Vec<String> {
    choice_ids(snapshot).map(str::to_owned).collect()
}

/// The marked app that is the `drums` choice, if one was discovered (else the built-in entry stays).
pub fn drums_app(apps: &[InstrumentApp]) -> Option<&InstrumentApp> {
    apps.iter().find(|a| a.link == Link::DrumsTcp)
}

/// `snapshot` without the PRK-4 instances of `pids` (held back while their process lookup runs).
pub fn without_pids(snapshot: &Value, pids: &HashSet<u32>) -> Value {
    let mut snapshot = snapshot.clone();
    if let Some(choices) = snapshot.get_mut("choices").and_then(Value::as_array_mut) {
        choices.retain(|c| {
            let pid = c.get("id").and_then(Value::as_str).and_then(prk4_key).and_then(instrument_app::key_pid);
            !pid.is_some_and(|pid| pids.contains(&pid))
        });
    }
    snapshot
}

/// The pids of the PRK-4 instances `snapshot` lists.
pub fn prk4_pids(snapshot: Option<&Value>) -> Vec<u32> {
    choice_ids(snapshot).filter_map(prk4_key).filter_map(instrument_app::key_pid).collect()
}

fn instrument_entries(
    snapshot: &Value,
    apps: &[InstrumentApp],
    standalone: &dyn Fn(u32) -> Option<String>,
) -> Vec<Entry> {
    let current = snapshot.get("choice").and_then(Value::as_str).unwrap_or("auto");
    let mut picks = Vec::new();
    let mut listed: Vec<&str> = Vec::new();
    for choice in snapshot.get("choices").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
        let (Some(id), Some(label)) =
            (choice.get("id").and_then(Value::as_str), choice.get("label").and_then(Value::as_str))
        else {
            continue;
        };
        let app = if id == "drums" {
            drums_app(apps)
        } else {
            prk4_key(id)
                .and_then(instrument_app::key_pid)
                .and_then(standalone)
                .and_then(|bundle_id| apps.iter().find(|a| a.bundle_id == bundle_id))
        }
        .filter(|a| !listed.contains(&a.bundle_id.as_str()));
        let label = match app {
            Some(app) => {
                listed.push(&app.bundle_id);
                app.name.as_str()
            }
            None => label,
        };
        picks.push(Entry::Pick { id: format!("{PICK_PREFIX}{id}"), label: label.to_owned(), checked: id == current });
    }
    let at =
        picks.iter().position(|e| !matches!(e, Entry::Pick { id, .. } if id == "pick:auto")).unwrap_or(picks.len());
    let launches = apps.iter().filter(|a| !listed.contains(&a.bundle_id.as_str())).map(|a| Entry::Pick {
        id: format!("{LAUNCH_PREFIX}{}", a.bundle_id),
        label: a.name.clone(),
        checked: false,
    });
    picks.splice(at..at, launches.collect::<Vec<_>>());
    place_quasar(&mut picks, at);
    picks
}

/// Moves the QUASAR-23 picks directly under the DFAM entry (approved design H20a; right after
/// Automatic, at `first`, when DFAM is not listed), or puts a greyed-out "not running" line there
/// while no QUASAR-23 instance is linked.
fn place_quasar(picks: &mut Vec<Entry>, first: usize) {
    let is_quasar = |e: &Entry| matches!(e, Entry::Pick { label, .. } if label == QUASAR_LABEL);
    let quasar: Vec<Entry> = picks.iter().filter(|e| is_quasar(e)).cloned().collect();
    picks.retain(|e| !is_quasar(e));
    let dfam = picks.iter().rposition(|e| matches!(e, Entry::Pick { label, .. } if label.starts_with("DFAM")));
    let at = dfam.map_or(first, |i| i + 1).min(picks.len());
    if quasar.is_empty() {
        picks.insert(at, Entry::Info(format!("{QUASAR_LABEL} not running")));
    } else {
        picks.splice(at..at, quasar);
    }
}

/// The app a launch entry id names, if it is still in `apps`.
pub fn launch_target<'a>(id: &str, apps: &'a [InstrumentApp]) -> Option<&'a InstrumentApp> {
    let bundle_id = id.strip_prefix(LAUNCH_PREFIX)?;
    apps.iter().find(|a| a.bundle_id == bundle_id)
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
