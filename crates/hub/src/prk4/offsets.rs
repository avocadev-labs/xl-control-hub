//! PERFORM offsets as PRK-4 holds them, per voice (and the global BBD/master row) and param. Offsets are continuous and PRK-4
//! reports them ~30 times a second, so during a fast encoder turn or fader sweep a report may still
//! carry an older value of ours. Like the SOUND page's pending sets, each cell keeps the latest value
//! we asked for: while it is pending, differing reports are stale echoes and ignored, the matching
//! one confirms it. A refused or unconfirmed (`PRK4_MUTE_PENDING`) cell falls back to what PRK-4
//! last reported. An expired send is remembered for `PRK4_LATE_REPORT` (last `LATE_SENDS` per
//! cell): a later report matching it is our send confirmed late, not an outside change (issue #13).
//! No I/O, so it is unit tested.

use std::time::Instant;

use super::perform::{ROWS, Table};
use super::routes::DESTS;
use crate::config::{LATE_SENDS, PRK4_LATE_REPORT, PRK4_MUTE_PENDING};

/// One flag per (row, param).
pub type Cells = [[bool; DESTS.len()]; ROWS];

/// What a report changed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reported {
    /// A cell that was not pending changed from outside (taken as is).
    pub moved: bool,
    /// Cells whose report matched one of our expired sends: our value, confirmed late.
    pub late: Option<Cells>,
}

/// Values sent but expired unconfirmed in one cell, newest last, with when they expired.
type LateSends = [Option<(i16, Instant)>; LATE_SENDS];

/// See the module documentation.
#[derive(Clone, Debug, Default)]
pub struct OffsetState {
    /// Values shown: our latest wanted value while pending, else PRK-4's last report.
    shown: Table,
    /// PRK-4's last report.
    reported: Table,
    /// When each cell's latest unconfirmed request was sent.
    pending: [[Option<Instant>; DESTS.len()]; ROWS],
    /// Per cell, recent sends that expired unconfirmed (bounded by `LATE_SENDS` and `PRK4_LATE_REPORT`).
    late: [[LateSends; DESTS.len()]; ROWS],
    /// PRK-4 reported at least once (an older PRK-4 never does: PERFORM stays dark).
    known: bool,
}

impl OffsetState {
    /// Whether PRK-4 supports offsets (it reported them).
    pub fn known(&self) -> bool {
        self.known
    }

    /// Values shown, per voice.
    pub fn shown(&self) -> Table {
        self.shown
    }

    /// Takes PRK-4's report. Pending cells ignore differing (stale) values and are confirmed by a
    /// match; other changed cells are a late confirmation of an expired send when they match one,
    /// else an outside change.
    pub fn report(&mut self, values: Table) -> Reported {
        self.reported = values;
        if !self.known {
            self.known = true;
            self.shown = values;
            return Reported { moved: true, late: None };
        }
        let mut out = Reported::default();
        for v in 0..ROWS {
            for p in 0..DESTS.len() {
                let value = values[v][p];
                if self.pending[v][p].is_some() {
                    if value == self.shown[v][p] {
                        self.pending[v][p] = None;
                    }
                } else if value != self.shown[v][p] {
                    self.shown[v][p] = value;
                    if let Some(at) = self.late[v][p].iter().position(|s| s.is_some_and(|(sent, _)| sent == value)) {
                        // Ours and older sends are settled; newer ones may still be confirmed.
                        self.late[v][p][..=at].fill(None);
                        out.late.get_or_insert([[false; DESTS.len()]; ROWS])[v][p] = true;
                    } else {
                        out.moved = true;
                    }
                }
            }
        }
        out
    }

    /// Forgets every expired send (reconnect, preset, leave): no later report is ours any more.
    pub fn forget_late(&mut self) {
        self.late = Default::default();
    }

    /// Remembers an expired send of `value` in cell (`v`, `p`), dropping the oldest when full.
    fn remember_late(&mut self, v: usize, p: usize, value: i16, now: Instant) {
        let sends = &mut self.late[v][p];
        sends.rotate_left(1);
        sends[LATE_SENDS - 1] = Some((value, now));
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

    /// PRK-4 refused our request for cell (`v`, `p`) only (issue #7): it shows the last report
    /// again, the voice's other pending cells stay; `true` if something was reverted.
    pub fn refused_cell(&mut self, v: usize, p: usize) -> bool {
        let Some(cell) = self.pending.get_mut(v).and_then(|cells| cells.get_mut(p)) else {
            return false;
        };
        if cell.take().is_none() {
            return false;
        }
        self.shown[v][p] = self.reported[v][p];
        true
    }

    /// Cells PRK-4 has not confirmed within `PRK4_MUTE_PENDING` of `now` take its last report;
    /// `true` if any.
    pub fn expire(&mut self, now: Instant) -> bool {
        let mut reverted = false;
        for v in 0..ROWS {
            for p in 0..DESTS.len() {
                for send in &mut self.late[v][p] {
                    if send.is_some_and(|(_, at)| now.duration_since(at) >= PRK4_LATE_REPORT) {
                        *send = None;
                    }
                }
                if self.pending[v][p].is_some_and(|at| now.duration_since(at) >= PRK4_MUTE_PENDING) {
                    self.pending[v][p] = None;
                    if self.shown[v][p] != self.reported[v][p] {
                        self.remember_late(v, p, self.shown[v][p], now);
                    }
                    reverted |= self.shown[v][p] != self.reported[v][p];
                    self.shown[v][p] = self.reported[v][p];
                }
            }
        }
        reverted
    }

    /// Shows `want` at once, marks changed cells pending and returns whether any changed (to request).
    pub fn go(&mut self, want: Table, now: Instant) -> bool {
        let mut changed = false;
        for v in 0..ROWS {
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
