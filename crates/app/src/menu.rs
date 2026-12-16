//! The status item menu as plain data (built from the latest snapshot), so it is tested without
//! AppKit. `main.rs` turns it into a native menu and rebuilds it only when it changes.

use serde_json::Value;

/// Menu id of "Open Hub window…".
pub const OPEN: &str = "open";
/// Menu id of "Quit".
pub const QUIT: &str = "quit";
/// Prefix of instrument ids; the rest is a `--pick` argument, validated again on click.
pub const PICK_PREFIX: &str = "pick:";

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
pub fn entries(snapshot: Option<&Value>, stopped: Option<&str>) -> Vec<Entry> {
    let first = stopped.map_or_else(|| device_line(snapshot), |reason| format!("Hub stopped: {reason}"));
    let mut entries = vec![Entry::Info(first)];
    if let Some(snapshot) = snapshot {
        let current = snapshot.get("choice").and_then(Value::as_str).unwrap_or("auto");
        entries.push(Entry::Separator);
        entries.push(Entry::Info("Instrument".into()));
        let choices = snapshot.get("choices").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for choice in choices {
            let (Some(id), Some(label)) =
                (choice.get("id").and_then(Value::as_str), choice.get("label").and_then(Value::as_str))
            else {
                continue;
            };
            entries.push(Entry::Pick {
                id: format!("{PICK_PREFIX}{id}"),
                label: label.to_owned(),
                checked: id == current,
            });
        }
    }
    entries.push(Entry::Separator);
    entries.push(Entry::Command { id: OPEN, label: "Open Hub window…" });
    entries.push(Entry::Command { id: QUIT, label: "Quit" });
    entries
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
