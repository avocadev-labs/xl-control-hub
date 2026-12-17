//! CONTROL ALL (H14): while Mute/Select is held (or latched by a double-tap), a voice control on
//! SOUND, ENGINE, MIXER or MOD moves the same param on all four voices by the same amount. Each
//! voice keeps an unclamped shadow from the gesture's start, so values pinned at 0 or 1 regain their
//! original spacing on the way back. Pure state, no I/O; the profile sends the sets.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::mapping::VOICES;

/// Second press within this time of the first latches CONTROL ALL.
pub const DOUBLE_TAP: Duration = Duration::from_millis(350);

/// What a Mute/Select press did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// A new held gesture: start values were cleared.
    Hold,
    /// Double-tap: stays on after release.
    Latched,
    /// Press while latched: off again.
    Unlatched,
}

/// See the module documentation.
#[derive(Debug, Default)]
pub struct ControlAll {
    held: bool,
    latched: bool,
    last_tap: Option<Instant>,
    /// Per param base (`decay`): the summed change since the gesture started. Each voice's unclamped
    /// shadow is its start value plus this, so returning to 0 gives the start values back exactly.
    moved: HashMap<String, f64>,
    /// Per param base: each voice's value when the gesture started (Shift+Mute/Select restores).
    start: HashMap<String, [Option<f64>; VOICES]>,
}

impl ControlAll {
    /// True while held or latched.
    pub fn active(&self) -> bool {
        self.held || self.latched
    }

    /// Mute/Select pressed at `now`.
    pub fn press(&mut self, now: Instant) -> Press {
        if self.latched {
            self.latched = false;
            return Press::Unlatched;
        }
        if self.last_tap.is_some_and(|t| now.duration_since(t) < DOUBLE_TAP) {
            self.latched = true;
            self.held = false;
            self.last_tap = None;
            return Press::Latched;
        }
        self.last_tap = Some(now);
        self.held = true;
        self.moved.clear();
        self.start.clear();
        Press::Hold
    }

    /// Mute/Select released.
    pub fn release(&mut self) {
        self.held = false;
    }

    /// Everything off and forgotten (new connection).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Moves param `base` by `delta` on every voice from `current` (each voice's known value, `None`
    /// = skip). Returns the clamped values to set and how far the shadows are from the start.
    pub fn apply(&mut self, base: &str, current: [Option<f64>; VOICES], delta: f64) -> ([Option<f64>; VOICES], f64) {
        let start = *self.start.entry(base.to_owned()).or_insert(current);
        let moved = self.moved.entry(base.to_owned()).or_insert(0.0);
        *moved += delta;
        let moved = *moved;
        let out = std::array::from_fn(|v| current[v].and(start[v]).map(|s| (s + moved).clamp(0.0, 1.0)));
        (out, moved)
    }

    /// The start values of every param moved in the last gesture (base, per-voice value).
    pub fn snapshot(&self) -> Vec<(String, [Option<f64>; VOICES])> {
        let mut list: Vec<_> = self.start.iter().map(|(k, v)| (k.clone(), *v)).collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list
    }

    /// After a restore the shadows start again from the start values.
    pub fn restored(&mut self) {
        self.moved.clear();
    }
}

/// `+24%` / `-5%` / `0%`: how far the gesture moved, in percent of the range.
pub fn percent(moved: f64) -> String {
    #[allow(clippy::cast_possible_truncation)]
    let p = (moved * 100.0).round() as i32;
    if p > 0 { format!("+{p}%") } else { format!("{p}%") }
}
