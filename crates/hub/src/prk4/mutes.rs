//! Pure MUTE / SOLO state for the SOUND and MIXER pages. Mute lives in PRK-4 (link `mute` request, `mutes`
//! event); SOLO is Hub-side: soloing a voice mutes the other three and remembers their earlier
//! states, un-solo restores them, one solo at a time (another SOLO moves it), and a mute change
//! from anywhere else while soloed ends solo without restoring, and so does a preset load. A
//! request PRK-4 refuses or never confirms reverts to the last reported state ([`Reported`]).
//! No I/O, so it is unit tested.

use std::time::Instant;

use super::mapping::VOICES;
use super::pending::Reported;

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
    flags: Reported<bool>,
    solo: Option<Solo>,
}

impl MuteState {
    /// Whether PRK-4 supports mute (it sent a `mutes` event).
    pub fn known(&self) -> bool {
        self.flags.known()
    }

    /// Whether voice `v` is (or is being) muted.
    pub fn muted(&self, v: usize) -> bool {
        self.flags.shown().get(v).copied().unwrap_or(false)
    }

    /// The soloed voice, if any.
    pub fn solo(&self) -> Option<usize> {
        self.solo.map(|s| s.voice)
    }

    /// Takes PRK-4's `mutes` report. A change from elsewhere (not an echo of ours) ends solo
    /// without restoring.
    pub fn report(&mut self, on: Flags) {
        if self.flags.report(on) {
            self.solo = None;
        }
    }

    /// PRK-4 refused our `mute` for voice `v` (e.g. `busy`): show its last reported state again.
    /// Solo no longer matches what PRK-4 has, so it ends without restoring.
    pub fn refused(&mut self, v: usize) {
        if self.flags.refused(v) {
            self.solo = None;
        }
    }

    /// Reverts requests PRK-4 has not confirmed in time (ending solo, as `refused`).
    pub fn expire(&mut self, now: Instant) {
        if self.flags.expire(now) {
            self.solo = None;
        }
    }

    /// A preset was loaded: its mutes replace ours, so solo ends without restoring.
    pub fn end_solo(&mut self) {
        self.solo = None;
    }

    /// MUTE pressed on voice `v` at `now`: toggles it. Like any mute change it ends solo (no restore).
    pub fn toggle_mute(&mut self, v: usize, now: Instant) -> Vec<MuteRequest> {
        if !self.known() || v >= VOICES {
            return Vec::new();
        }
        self.solo = None;
        let mut want = self.flags.shown();
        want[v] = !want[v];
        self.go(want, now)
    }

    /// SOLO pressed on voice `v` at `now`: solo it, move the solo to it, or un-solo it (restore).
    pub fn toggle_solo(&mut self, v: usize, now: Instant) -> Vec<MuteRequest> {
        if !self.known() || v >= VOICES {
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
                self.solo = Some(Solo { voice: v, saved: self.flags.shown() });
                solo_flags(v)
            }
        };
        self.go(want, now)
    }

    /// Whether all four voices are (or are being) muted.
    pub fn all_muted(&self) -> bool {
        self.flags.shown().iter().all(|&m| m)
    }

    /// MUTE all (MIXER SHIFT) at `now`: mutes all four if any is unmuted, else unmutes all. Like
    /// any mute change it ends solo without restoring.
    pub fn toggle_all(&mut self, now: Instant) -> Vec<MuteRequest> {
        self.set_all(!self.all_muted(), now)
    }

    /// MUTE all / Unmute all (MASTER FX) at `now`: every voice muted (`on`) or unmuted. Like any
    /// mute change it ends solo without restoring.
    pub fn set_all(&mut self, on: bool, now: Instant) -> Vec<MuteRequest> {
        if !self.known() {
            return Vec::new();
        }
        self.solo = None;
        self.go([on; VOICES], now)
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
        self.flags.go(want, now).into_iter().map(|k| (k, want[k])).collect()
    }
}

/// Every voice muted except `v`.
fn solo_flags(v: usize) -> Flags {
    std::array::from_fn(|k| k != v)
}
