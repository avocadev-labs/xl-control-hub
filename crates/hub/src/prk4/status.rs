//! PRK-4's `status` event (tempo, playing) and the `transport` / `tap` requests (H18b, PRK-4
//! DECISIONS §51). PRK-4 sends no kit or preset name, so the home line shows only tempo and play.
//! No I/O, so it is unit tested.

use serde_json::{Value, json};

/// What the `status` event carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// Host or internal tempo; `None` when the host reports none.
    pub bpm: Option<f64>,
    pub playing: bool,
    /// PRK-4 follows a host clock (plugin) rather than its own (standalone).
    pub host_clock: bool,
}

/// A `status` frame; `None` when `playing` is missing.
pub fn parse(frame: &Value) -> Option<Status> {
    Some(Status {
        bpm: frame["bpm"].as_f64().filter(|b| b.is_finite() && *b > 0.0),
        playing: frame["playing"].as_bool()?,
        host_clock: frame["clock"] == "host",
    })
}

/// The home info line: `138 BPM >` while playing, `138 BPM` stopped, `-- BPM` without a tempo.
pub fn info(status: Status) -> String {
    let bpm = status.bpm.map_or_else(|| "--".to_owned(), |b| format!("{}", b.round()));
    let play = if status.playing { " >" } else { "" };
    format!("{bpm} BPM{play}")
}

/// The link `transport` request.
pub fn transport_request(play: bool) -> Value {
    json!({"type": "transport", "play": play})
}

/// The link `tap` request.
pub fn tap_request() -> Value {
    json!({"type": "tap"})
}
