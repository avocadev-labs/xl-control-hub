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
    /// Per param base: each voice's shadow origin. Rebased when the value changes outside the Hub.
    start: HashMap<String, [Option<f64>; VOICES]>,
    /// Per param base: each voice's value when the gesture started (Shift+Mute/Select restores).
    origin: HashMap<String, [Option<f64>; VOICES]>,
    /// Per param base: the values last sent, to spot outside changes (PRK-4 mouse, automation).
    sent: HashMap<String, [Option<f64>; VOICES]>,
}

/// Values closer than this count as equal (link round-trips are not bit exact).
const SAME: f64 = 1e-6;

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
        self.forget();
        Press::Hold
    }

    /// Unlatches if latched; `true` if it was.
    pub fn unlatch(&mut self) -> bool {
        std::mem::take(&mut self.latched)
    }

    /// Mute/Select released.
    pub fn release(&mut self) {
        self.held = false;
    }

    /// Everything off and forgotten (new connection).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Starts tracking `base` from `current` if new; if any voice's value differs from what was
    /// last sent (moved outside the Hub), the shadows start again from `current` so nothing jumps.
    /// A voice that becomes known mid-gesture (its ENGINE control lit up) joins at its current value.
    pub fn sync(&mut self, base: &str, current: [Option<f64>; VOICES]) {
        let origin = self.origin.entry(base.to_owned()).or_insert(current);
        for (o, c) in origin.iter_mut().zip(current) {
            if o.is_none() {
                *o = c;
            }
        }
        if let Some(start) = self.start.get_mut(base) {
            let moved = self.moved.get(base).copied().unwrap_or(0.0);
            for (s, c) in start.iter_mut().zip(current) {
                if s.is_none() {
                    *s = c.map(|c| c - moved);
                }
            }
        }
        let outside = self.sent.get(base).is_some_and(|sent| {
            (0..VOICES).any(|v| matches!((sent[v], current[v]), (Some(s), Some(c)) if (s - c).abs() > SAME))
        });
        if outside || !self.start.contains_key(base) {
            self.start.insert(base.to_owned(), current);
            self.moved.insert(base.to_owned(), 0.0);
            self.sent.remove(base);
        }
    }

    /// Voice `voice`'s unclamped shadow of `base` (start + moved), if tracked.
    pub fn shadow(&self, base: &str, voice: usize) -> Option<f64> {
        let start = self.start.get(base)?.get(voice).copied().flatten()?;
        Some(start + self.moved.get(base).copied().unwrap_or(0.0))
    }

    /// Rebases voice `voice`'s shadow of `base` onto `value` (a fader catching a pinned voice), so
    /// the catch itself moves no other voice.
    pub fn rebase(&mut self, base: &str, voice: usize, value: f64) {
        let moved = self.moved.get(base).copied().unwrap_or(0.0);
        if let Some(slot) = self.start.get_mut(base).and_then(|s| s.get_mut(voice)) {
            *slot = Some(value - moved);
        }
    }

    /// Moves param `base` by `delta` on every voice from `current` (each voice's known value, `None`
    /// = skip). The summed change is held to the range where at least one voice still moves.
    /// Returns the clamped values to set and how far the shadows are from the start.
    pub fn apply(&mut self, base: &str, current: [Option<f64>; VOICES], delta: f64) -> ([Option<f64>; VOICES], f64) {
        self.sync(base, current);
        let start = self.start[base];
        let known = || start.iter().zip(current).filter_map(|(s, c)| c.and(*s));
        let low = -known().fold(0.0, f64::max);
        let high = 1.0 - known().fold(1.0, f64::min);
        let moved = self.moved.entry(base.to_owned()).or_insert(0.0);
        *moved = (*moved + delta).clamp(low, high);
        let moved = *moved;
        let out = std::array::from_fn(|v| current[v].and(start[v]).map(|s| (s + moved).clamp(0.0, 1.0)));
        self.sent.insert(base.to_owned(), out);
        (out, moved)
    }

    /// The start values of every param moved in the last gesture (base, per-voice value).
    pub fn snapshot(&self) -> Vec<(String, [Option<f64>; VOICES])> {
        let mut list: Vec<_> = self.origin.iter().map(|(k, v)| (k.clone(), *v)).collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list
    }

    /// After a restore the shadows start again from the start values.
    pub fn restored(&mut self) {
        let origin = std::mem::take(&mut self.origin);
        self.forget();
        self.origin = origin;
    }

    fn forget(&mut self) {
        self.moved.clear();
        self.start.clear();
        self.origin.clear();
        self.sent.clear();
    }
}

/// `+24%` / `-5%` / `0%`: how far the gesture moved, in percent of the range.
pub fn percent(moved: f64) -> String {
    #[allow(clippy::cast_possible_truncation)]
    let p = (moved * 100.0).round() as i32;
    if p > 0 { format!("+{p}%") } else { format!("{p}%") }
}
