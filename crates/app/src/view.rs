//! The PRK-4 mapping as the window's JSON: for every page, with and without SHIFT, the label and
//! colour of each control keyed like the snapshot's LEDs. Static, sent once at start.

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use xl_control_hub::prk4::mapping::VOICE_COLOURS;
use xl_control_hub::prk4::view;
use xl_control_hub::snapshot::{control_key, hex};

/// `{"pages": [{"name", "controls": {key: {label, colour}}, "shift": {...}}], "voices": [hex; 4]}`;
/// `voices` = the LED voice colours, so the window cannot drift from the controller.
pub fn mapping_json() -> Value {
    let pages: Vec<Value> = view::page_names()
        .iter()
        .enumerate()
        .map(|(page, name)| json!({"name": name, "controls": controls(page, false), "shift": controls(page, true)}))
        .collect();
    let voices: Vec<String> = VOICE_COLOURS.iter().map(|c| hex(*c)).collect();
    json!({ "pages": pages, "voices": voices })
}

fn controls(page: usize, shift: bool) -> Map<String, Value> {
    view::page_controls(page, shift)
        .into_iter()
        .map(|(id, v)| (control_key(id), json!({"label": v.label, "colour": hex(v.colour)})))
        .collect()
}

/// An unchanged window update is pushed again at most this often (covers a page that was still
/// loading when the last one arrived).
pub const REPUSH: Duration = Duration::from_secs(1);

/// Skips window updates identical to the last one pushed, re-sending one at most every [`REPUSH`].
#[derive(Debug, Default)]
pub struct UpdateFilter {
    last: Option<(String, Instant)>,
}

impl UpdateFilter {
    /// True if `update` should be pushed now; records it as pushed.
    pub fn should_push(&mut self, update: &str, now: Instant) -> bool {
        let fresh =
            self.last.as_ref().is_some_and(|(last, at)| last == update && now.saturating_duration_since(*at) < REPUSH);
        if !fresh {
            self.last = Some((update.to_owned(), now));
        }
        !fresh
    }

    /// Forgets the last update, so the next one is pushed (a new or reopened window).
    pub fn reset(&mut self) {
        self.last = None;
    }
}
