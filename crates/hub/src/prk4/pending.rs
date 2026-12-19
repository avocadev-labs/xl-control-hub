//! Per-voice state that lives in PRK-4 and is changed by our link requests (mutes, LFO routes):
//! shows what we asked for at once, waits for PRK-4's report, and reverts a voice PRK-4 refuses or
//! never confirms (within `PRK4_MUTE_PENDING`) to the last reported value. No I/O, so it is unit tested.

use std::time::Instant;

use super::mapping::VOICES;
use crate::config::PRK4_MUTE_PENDING;

/// See the module documentation.
#[derive(Clone, Debug, Default)]
pub struct Reported<T> {
    /// Values shown: what we asked for, or PRK-4's last report.
    target: [T; VOICES],
    /// Values before our unconfirmed requests (valid while `pending` is set for that voice).
    before: [T; VOICES],
    /// Every value requested per voice while it is pending: PRK-4 echoes each of them in turn, so
    /// an echo of an earlier one (fast turns, fast pad hits) is ours, not an outside change.
    sent: [Vec<T>; VOICES],
    /// When each voice's unconfirmed request was sent.
    pending: [Option<Instant>; VOICES],
    /// PRK-4 reported at least once (an older PRK-4 never does: its controls stay dark).
    known: bool,
}

impl<T: Copy + PartialEq> Reported<T> {
    /// Whether PRK-4 supports this state (it reported it).
    pub fn known(&self) -> bool {
        self.known
    }

    /// Values shown, per voice.
    pub fn shown(&self) -> [T; VOICES] {
        self.target
    }

    /// Takes PRK-4's report; `true` when it is a change from elsewhere (taken as is). Echoes of our
    /// own requests (each voice at our target or, while pending, at its earlier value or one we
    /// sent since) keep the shown state.
    pub fn report(&mut self, on: [T; VOICES]) -> bool {
        let ours = (0..VOICES).all(|k| {
            on[k] == self.target[k]
                || (self.pending[k].is_some() && (on[k] == self.before[k] || self.sent[k].contains(&on[k])))
        });
        if self.known && ours {
            if on == self.target {
                self.settle();
            }
            return false;
        }
        self.known = true;
        self.target = on;
        self.settle();
        true
    }

    /// Ends every voice's pending state.
    fn settle(&mut self) {
        self.pending = [None; VOICES];
        self.sent.iter_mut().for_each(Vec::clear);
    }

    /// PRK-4 refused our request for voice `v`: shows its last reported value again; `true` if
    /// something was reverted.
    pub fn refused(&mut self, v: usize) -> bool {
        if v < VOICES && self.pending[v].is_some() {
            self.target[v] = self.before[v];
            self.pending[v] = None;
            self.sent[v].clear();
            return true;
        }
        false
    }

    /// Reverts requests PRK-4 has not confirmed within `PRK4_MUTE_PENDING` of `now`; `true` if any.
    pub fn expire(&mut self, now: Instant) -> bool {
        let mut reverted = false;
        for v in 0..VOICES {
            if self.pending[v].is_some_and(|at| now.duration_since(at) >= PRK4_MUTE_PENDING) {
                reverted |= self.refused(v);
            }
        }
        reverted
    }

    /// Shows `want` at once and returns the voices that change (to request).
    pub fn go(&mut self, want: [T; VOICES], now: Instant) -> Vec<usize> {
        let changed: Vec<usize> = (0..VOICES).filter(|&k| want[k] != self.target[k]).collect();
        for &k in &changed {
            if self.pending[k].is_none() {
                self.before[k] = self.target[k];
            }
            self.sent[k].push(want[k]);
            self.pending[k] = Some(now);
        }
        self.target = want;
        changed
    }
}
