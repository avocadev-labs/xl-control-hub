//! PERFORM offsets as PRK-4 holds them, per voice and param. Offsets are continuous and PRK-4
//! reports them ~30 times a second, so during a fast encoder turn or fader sweep a report may still
//! carry an older value of ours. Like the SOUND page's pending sets, each cell keeps the latest value
//! we asked for: while it is pending, differing reports are stale echoes and ignored, the matching
//! one confirms it. A refused or unconfirmed (`PRK4_MUTE_PENDING`) cell falls back to what PRK-4
//! last reported. No I/O, so it is unit tested.

use std::time::Instant;

use super::mapping::VOICES;
use super::perform::Offsets;
use super::routes::DESTS;
use crate::config::PRK4_MUTE_PENDING;

/// See the module documentation.
#[derive(Clone, Debug, Default)]
pub struct OffsetState {
    /// Values shown: our latest wanted value while pending, else PRK-4's last report.
    shown: [Offsets; VOICES],
    /// PRK-4's last report.
    reported: [Offsets; VOICES],
    /// When each cell's latest unconfirmed request was sent.
    pending: [[Option<Instant>; DESTS.len()]; VOICES],
    /// PRK-4 reported at least once (an older PRK-4 never does: PERFORM stays dark).
    known: bool,
}

impl OffsetState {
    /// Whether PRK-4 supports offsets (it reported them).
    pub fn known(&self) -> bool {
        self.known
    }

    /// Values shown, per voice.
    pub fn shown(&self) -> [Offsets; VOICES] {
        self.shown
    }

    /// Takes PRK-4's report; `true` when a cell that was not pending changed (an outside change,
    /// taken as is). Pending cells ignore differing (stale) values and are confirmed by a match.
    pub fn report(&mut self, values: [Offsets; VOICES]) -> bool {
        self.reported = values;
        if !self.known {
            self.known = true;
            self.shown = values;
            return true;
        }
        let mut moved = false;
        for v in 0..VOICES {
            for p in 0..DESTS.len() {
                let value = values[v][p];
                if self.pending[v][p].is_some() {
                    if value == self.shown[v][p] {
                        self.pending[v][p] = None;
                    }
                } else if value != self.shown[v][p] {
                    self.shown[v][p] = value;
                    moved = true;
                }
            }
        }
        moved
    }

    /// PRK-4 refused our request for voice `v`: its pending cells show the last report again;
    /// `true` if something was reverted.
    pub fn refused(&mut self, v: usize) -> bool {
        let Some(cells) = self.pending.get_mut(v) else {
            return false;
        };
        let mut reverted = false;
        for (p, cell) in cells.iter_mut().enumerate() {
            if cell.take().is_some() {
                self.shown[v][p] = self.reported[v][p];
                reverted = true;
            }
        }
        reverted
    }

    /// Cells PRK-4 has not confirmed within `PRK4_MUTE_PENDING` of `now` take its last report;
    /// `true` if any.
    pub fn expire(&mut self, now: Instant) -> bool {
        let mut reverted = false;
        for v in 0..VOICES {
            for p in 0..DESTS.len() {
                if self.pending[v][p].is_some_and(|at| now.duration_since(at) >= PRK4_MUTE_PENDING) {
                    self.pending[v][p] = None;
                    reverted |= self.shown[v][p] != self.reported[v][p];
                    self.shown[v][p] = self.reported[v][p];
                }
            }
        }
        reverted
    }

    /// Shows `want` at once, marks changed cells pending and returns whether any changed (to request).
    pub fn go(&mut self, want: [Offsets; VOICES], now: Instant) -> bool {
        let mut changed = false;
        for v in 0..VOICES {
            for p in 0..DESTS.len() {
                if want[v][p] != self.shown[v][p] {
                    self.shown[v][p] = want[v][p];
                    self.pending[v][p] = Some(now);
                    changed = true;
                }
            }
        }
        changed
    }
}
