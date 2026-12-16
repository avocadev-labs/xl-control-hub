//! Pure MUTE / SOLO state for the SOUND and MIXER pages. Mute lives in PRK-4 (link `mute` request, `mutes`
//! event); SOLO is Hub-side: soloing a voice mutes the other three and remembers their earlier
//! states, un-solo restores them, one solo at a time (another SOLO moves it), and a mute change
//! from anywhere else while soloed ends solo without restoring, and so does a preset load. A
//! request PRK-4 refuses or never confirms (within `PRK4_MUTE_PENDING`) reverts to the last
//! reported state. No I/O, so it is unit tested.

use std::time::Instant;

use super::mapping::VOICES;
use crate::config::PRK4_MUTE_PENDING;

/// Mute flags per voice.
pub type Flags = [bool; VOICES];

/// A mute request to send: voice (0-based) and the wanted state.
pub type MuteRequest = (usize, bool);

#[derive(Clone, Copy, Debug)]
struct Solo {
    voice: usize,
    saved: Flags,
}

/// See the module documentation.
#[derive(Clone, Debug, Default)]
pub struct MuteState {
    /// Flags shown: what we asked for, or PRK-4's last report.
    target: Flags,
    /// Flags before our unconfirmed requests (valid while `pending` is set for that voice).
    before: Flags,
    /// When each voice's unconfirmed request was sent.
    pending: [Option<Instant>; VOICES],
    /// PRK-4 sent `mutes` at least once (an older PRK-4 never does: buttons stay dark).
    known: bool,
    solo: Option<Solo>,
}

impl MuteState {
    /// Whether PRK-4 supports mute (it sent a `mutes` event).
    pub fn known(&self) -> bool {
        self.known
    }

    /// Whether voice `v` is (or is being) muted.
    pub fn muted(&self, v: usize) -> bool {
        self.target.get(v).copied().unwrap_or(false)
    }

    /// The soloed voice, if any.
    pub fn solo(&self) -> Option<usize> {
        self.solo.map(|s| s.voice)
    }

    /// Takes PRK-4's `mutes` report. Echoes of our own requests (each voice either at our target
    /// or, while pending, still at its earlier value) keep the shown state; anything else is a
    /// change from elsewhere: it is taken as is and ends solo without restoring.
    pub fn report(&mut self, on: Flags) {
        let ours =
            (0..VOICES).all(|k| on[k] == self.target[k] || (self.pending[k].is_some() && on[k] == self.before[k]));
        if self.known && ours {
            if on == self.target {
                self.pending = [None; VOICES];
            }
            return;
        }
        self.known = true;
        self.solo = None;
        self.target = on;
        self.pending = [None; VOICES];
    }

    /// PRK-4 refused our `mute` for voice `v` (e.g. `busy`): show its last reported state again.
    /// Solo no longer matches what PRK-4 has, so it ends without restoring.
    pub fn refused(&mut self, v: usize) {
        if v < VOICES && self.pending[v].is_some() {
            self.target[v] = self.before[v];
            self.pending[v] = None;
            self.solo = None;
        }
    }

    /// Reverts requests PRK-4 has not confirmed within `PRK4_MUTE_PENDING` of `now`.
    pub fn expire(&mut self, now: Instant) {
        for v in 0..VOICES {
            if self.pending[v].is_some_and(|at| now.duration_since(at) >= PRK4_MUTE_PENDING) {
                self.refused(v);
            }
        }
    }

    /// A preset was loaded: its mutes replace ours, so solo ends without restoring.
    pub fn end_solo(&mut self) {
        self.solo = None;
    }

    /// MUTE pressed on voice `v` at `now`: toggles it. Like any mute change it ends solo (no restore).
    pub fn toggle_mute(&mut self, v: usize, now: Instant) -> Vec<MuteRequest> {
        if !self.known || v >= VOICES {
            return Vec::new();
        }
        self.solo = None;
        let mut want = self.target;
        want[v] = !want[v];
        self.go(want, now)
    }

    /// SOLO pressed on voice `v` at `now`: solo it, move the solo to it, or un-solo it (restore).
    pub fn toggle_solo(&mut self, v: usize, now: Instant) -> Vec<MuteRequest> {
        if !self.known || v >= VOICES {
            return Vec::new();
        }
        let want = match self.solo {
            Some(s) if s.voice == v => {
                self.solo = None;
                s.saved
            }
            Some(s) => {
                self.solo = Some(Solo { voice: v, saved: s.saved });
                solo_flags(v)
            }
            None => {
                self.solo = Some(Solo { voice: v, saved: self.target });
                solo_flags(v)
            }
        };
        self.go(want, now)
    }

    /// Whether all four voices are (or are being) muted.
    pub fn all_muted(&self) -> bool {
        self.target.iter().all(|&m| m)
    }

    /// MUTE all (MIXER SHIFT) at `now`: mutes all four if any is unmuted, else unmutes all. Like
    /// any mute change it ends solo without restoring.
    pub fn toggle_all(&mut self, now: Instant) -> Vec<MuteRequest> {
        if !self.known {
            return Vec::new();
        }
        self.solo = None;
        let want = [!self.all_muted(); VOICES];
        self.go(want, now)
    }

    /// SOLO clear (MIXER SHIFT) at `now`: ends solo and restores the earlier mutes; nothing
    /// without a solo.
    pub fn clear_solo(&mut self, now: Instant) -> Vec<MuteRequest> {
        match self.solo.take() {
            Some(s) => self.go(s.saved, now),
            None => Vec::new(),
        }
    }

    /// Shows `want` at once and returns the requests for the voices that change.
    fn go(&mut self, want: Flags, now: Instant) -> Vec<MuteRequest> {
        let requests: Vec<MuteRequest> =
            (0..VOICES).filter(|&k| want[k] != self.target[k]).map(|k| (k, want[k])).collect();
        for &(k, _) in &requests {
            if self.pending[k].is_none() {
                self.before[k] = self.target[k];
            }
            self.pending[k] = Some(now);
        }
        self.target = want;
        requests
    }
}

/// Every voice muted except `v`.
fn solo_flags(v: usize) -> Flags {
    std::array::from_fn(|k| k != v)
}
