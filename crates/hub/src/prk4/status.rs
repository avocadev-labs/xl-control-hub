//! PRK-4's `status` event (tempo, playing, loaded kit) and the `transport` / `tap` requests (H18b,
//! PRK-4 DECISIONS §51/§52). An older PRK-4 sends no `kit`; the home line then shows tempo and play
//! only. No I/O, so it is unit tested.

use serde_json::{Value, json};

/// What the `status` event carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// Host or internal tempo; `None` when the host reports none.
    pub bpm: Option<f64>,
    pub playing: bool,
    /// PRK-4 follows a host clock (plugin) rather than its own (standalone).
    pub host_clock: bool,
    /// The loaded kit; `None` when PRK-4 sends `null` (unknown) or is too old to send `kit`.
    pub kit: Option<Kit>,
}

/// PRK-4's loaded kit (DECISIONS §52 there).
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    pub name: String,
    /// Panel slot 1..=16; `None` for library presets and imports.
    pub number: Option<u8>,
    /// The sound differs from the loaded kit.
    pub modified: bool,
}

/// Characters that fit one scale-1 line on the 128 px OLED (6 px advance).
pub const LINE_CHARS: usize = 21;

/// A `status` frame; `None` when `playing` is missing.
pub fn parse(frame: &Value) -> Option<Status> {
    Some(Status {
        bpm: frame["bpm"].as_f64().filter(|b| b.is_finite() && *b > 0.0),
        playing: frame["playing"].as_bool()?,
        host_clock: frame["clock"] == "host",
        kit: parse_kit(&frame["kit"]),
    })
}

/// The `kit` object; `None` for null, a missing field or a malformed one (the line just omits it).
fn parse_kit(kit: &Value) -> Option<Kit> {
    let number = kit["number"].as_u64().filter(|n| (1..=16).contains(n)).and_then(|n| u8::try_from(n).ok());
    Some(Kit { name: kit["name"].as_str()?.to_owned(), number, modified: kit["modified"].as_bool().unwrap_or(false) })
}

/// The home info line: `138 BPM > | KIT 01*` (`>` playing, `*` modified, `--` without a tempo,
/// no kit part when the kit is unknown). A kit without a slot number shows its name, cut so the line
/// stays within `LINE_CHARS`; the play marker is kept because it matters more live than the name's
/// tail (a 3-digit tempo leaves 8 characters for the name).
pub fn info(status: &Status) -> String {
    let bpm = status.bpm.map_or_else(|| "--".to_owned(), |b| format!("{}", b.round()));
    let play = if status.playing { " >" } else { "" };
    let head = format!("{bpm} BPM{play}");
    let Some(kit) = &status.kit else { return head };
    let star = if kit.modified { "*" } else { "" };
    let label = match kit.number {
        Some(n) => format!("KIT {n:02}"),
        None => kit.name.trim().to_uppercase(),
    };
    let room = LINE_CHARS.saturating_sub(head.chars().count() + 3 + star.len());
    let label: String = label.chars().take(room).collect();
    if label.is_empty() { head } else { format!("{head} | {label}{star}") }
}

/// The link `transport` request.
pub fn transport_request(play: bool) -> Value {
    json!({"type": "transport", "play": play})
}

/// The link `tap` request.
pub fn tap_request() -> Value {
    json!({"type": "tap"})
}
