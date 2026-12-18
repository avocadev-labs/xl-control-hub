//! SEQ page glue (docs/MIDI_CHART.md): the 16 buttons are the selected voice's steps, encoders
//! edit its sound, track settings or the held steps' locks and options. Steps live in PRK-4's
//! saved pattern (link `step` / `track` requests, `pattern` / `playhead` events); everything stays
//! dark until PRK-4 reported its pattern (an older PRK-4 never does).
//! RECORD turns the 16 buttons into hit pads that also write onto the playing step (PRK-4's REC rule).

use avocado_hal::{ControlId, InputEvent, Nav, Rgb};
use serde_json::{Value, json};

use super::mapping::{ENGINE, SEQ, SOUND, VOICE_COLOURS, VOICES, param_id};
use super::pending::Reported;
use super::routes::DESTS;
use super::screen::Grid;
use super::seq::{self, Row, SETTINGS, STEP_OPTIONS};
use super::{MUTED_DIM, Prk4Profile};
use crate::config::{KNOB_LED_FLOOR, TRIG_FLASH};

/// SEQ menu colour (approved mock-up): row-2 track settings.
pub const SEQ_COLOUR: Rgb = Rgb(0x5f, 0xd3, 0x8a);
/// Brightness of a trig without accent.
const TRIG_DIM: f32 = 0.3;
/// Brightness of an empty step in the lit groups of four (steps 1-4, 9-12).
const GROUP_DIM: f32 = 0.04;
/// `trig` velocity of a hit pad: below PRK-4's accent threshold (`ACCENT_VELOCITY` 0.75).
pub const HIT_VELOCITY: f64 = 0.7;
/// `trig` velocity of an accent pad.
pub const ACCENT_VELOCITY: f64 = 1.0;

/// SEQ page state.
#[derive(Debug, Default)]
pub struct SeqPage {
    /// Rows per voice, shown and pending (our requests).
    rows: Reported<Row>,
    /// Rows PRK-4 reported so far; reported to `rows` once all four arrived.
    reported: [Option<Row>; VOICES],
    /// Playhead step per voice, `None` stopped.
    playhead: [Option<usize>; VOICES],
    /// Selected voice (Track ◂ ▸).
    pub(super) voice: usize,
    /// Held step buttons, in press order.
    pub(super) held: Vec<usize>,
    /// Held steps that saw a gesture (turn, copy, page change...) during their hold: their
    /// release does not toggle. Tracked per hold, so a step pressed after the gesture still
    /// toggles (#5, DECISIONS).
    used: Vec<usize>,
    /// RECORD armed: the buttons are pads (off on leaving the page and on reconnect).
    rec: bool,
    /// Until when each pad flashes white after a hit.
    pad_until: [Option<std::time::Instant>; seq::STEPS],
    /// Step and track clipboards, and the one-level undo snapshot (H16, `seq_clip`).
    pub(super) clip: super::seq_clip::Clipboard,
}

impl SeqPage {
    /// Whether PRK-4 reported its pattern.
    pub fn known(&self) -> bool {
        self.rows.known()
    }

    /// Takes a `pattern` event.
    pub fn report_row(&mut self, frame: &Value) {
        let Some((voice, row)) = seq::parse(frame) else { return };
        let Some(slot) = self.reported.get_mut(voice) else { return };
        *slot = Some(row);
        if let [Some(a), Some(b), Some(c), Some(d)] = self.reported {
            self.rows.report([a, b, c, d]);
        }
    }

    /// Takes a `playhead` event.
    pub fn report_playhead(&mut self, frame: &Value) {
        let Some(list) = frame["pos"].as_array().filter(|l| l.len() == VOICES) else { return };
        for (slot, p) in self.playhead.iter_mut().zip(list) {
            *slot = p.as_u64().and_then(|p| usize::try_from(p).ok());
        }
    }

    /// PRK-4 refused a `step` / `track` request for voice `v`.
    pub fn refused(&mut self, v: usize) {
        self.rows.refused(v);
    }

    /// Expires unconfirmed edits.
    pub fn expire(&mut self, now: std::time::Instant) {
        self.rows.expire(now);
    }

    pub(super) fn row(&self) -> Row {
        self.rows.shown()[self.voice]
    }

    /// Turns RECORD off (page left).
    pub fn disarm(&mut self) {
        self.rec = false;
        self.pad_until = [None; seq::STEPS];
    }

    /// The page changed to `page`: held steps stay on SEQ, SOUND and ENGINE (their controls then
    /// write locks), and are dropped elsewhere. Their later release never toggles the trig.
    pub fn page_changed(&mut self, page: usize) {
        self.mark_used();
        if !matches!(page, SEQ | SOUND | ENGINE) {
            self.held.clear();
        }
    }

    /// A held step button released on another page: the hold ends without a toggle.
    pub fn release_elsewhere(&mut self, control: ControlId) {
        if let Some(step) = step_of(control) {
            self.held.retain(|s| *s != step);
            self.used.retain(|s| *s != step);
        }
    }

    /// A gesture happened: every step held now ends its hold without a toggle.
    pub(super) fn mark_used(&mut self) {
        for &step in &self.held {
            if !self.used.contains(&step) {
                self.used.push(step);
            }
        }
    }

    /// Voice and held steps (press order) whose locks SOUND/ENGINE controls write.
    pub fn held(&self) -> Option<(usize, &[usize])> {
        (self.known() && !self.held.is_empty()).then_some((self.voice, self.held.as_slice()))
    }

    /// Lock `index` ([`seq::LOCK_PARAMS`]) of voice `voice`'s first held step.
    pub fn held_lock(&self, voice: usize, index: usize) -> Option<f64> {
        let (v, held) = self.held().filter(|(v, _)| *v == voice)?;
        self.rows.shown()[v].steps[held[0]].locks.get(index).copied().flatten()
    }

    /// Whether any of voice `voice`'s held steps has lock `index` (E3, issue #9).
    pub fn held_has_lock(&self, voice: usize, index: usize) -> bool {
        self.held().filter(|(v, _)| *v == voice).is_some_and(|(v, held)| {
            held.iter().any(|&s| self.rows.shown()[v].steps[s].locks.get(index).copied().flatten().is_some())
        })
    }

    /// Whether RECORD is armed.
    pub fn recording(&self) -> bool {
        self.rec
    }

    /// The step under voice `v`'s playhead while PRK-4 plays.
    fn playing_step(&self, v: usize) -> Option<usize> {
        self.playhead[v].filter(|p| *p < seq::STEPS)
    }
}

/// The link `step` requests turning `old`'s steps into `want`'s on `voice` (0-based).
pub(super) fn step_requests(old: &Row, want: &Row, voice: usize) -> Vec<Value> {
    (0..seq::STEPS).flat_map(|s| want.steps[s].requests(old.steps[s], voice, s)).collect()
}

/// Step index of a step button.
fn step_of(control: ControlId) -> Option<usize> {
    match control {
        ControlId::Button { row, col } if row < 2 && col < 8 => Some(usize::from(row) * 8 + usize::from(col)),
        _ => None,
    }
}

/// Voice (0-based) and accent of a RECORD pad: a column pair per voice, bottom row accented.
fn pad_of(control: ControlId) -> Option<(usize, bool)> {
    match control {
        ControlId::Button { row, col } if row < 2 && col < 8 => Some((usize::from(col / 2), row == 1)),
        _ => None,
    }
}

impl Prk4Profile {
    /// Handles a SEQ page event; `false` when it is not the SEQ page's (faders, SHIFT).
    pub(super) fn seq_handle(&mut self, event: &InputEvent) -> bool {
        match *event {
            InputEvent::Pressed(ControlId::Nav(Nav::Record)) if self.shift => self.undo_steps(),
            InputEvent::Pressed(ControlId::Nav(Nav::Record)) => self.toggle_record(),
            InputEvent::Released(ControlId::Nav(Nav::Record)) => {}
            InputEvent::Pressed(control) if self.seq.rec && pad_of(control).is_some() => self.pad_hit(control),
            InputEvent::Pressed(ControlId::Nav(Nav::TrackPrev)) if self.shift => self.copy_track(),
            InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)) if self.shift => self.paste_track(),
            InputEvent::Pressed(ControlId::Nav(Nav::TrackPrev)) if !self.seq.held.is_empty() => self.copy_step(),
            InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)) if !self.seq.held.is_empty() => self.paste_steps(),
            InputEvent::Pressed(ControlId::Nav(Nav::PageUp)) if !self.seq.held.is_empty() => self.clear_locks(),
            InputEvent::Pressed(ControlId::Nav(Nav::TrackPrev)) => self.select_voice(-1),
            InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)) => self.select_voice(1),
            InputEvent::Pressed(control) if step_of(control).is_some() => {
                let step = step_of(control).unwrap_or(0);
                if !self.seq.held.contains(&step) {
                    self.seq.held.push(step);
                    self.seq.used.retain(|s| *s != step);
                }
            }
            InputEvent::Released(control) if step_of(control).is_some() => {
                self.release_step(step_of(control).unwrap_or(0));
            }
            InputEvent::Relative { id: ControlId::Encoder { row, col }, delta } => self.seq_turn(row, col, delta),
            InputEvent::Pressed(ControlId::Encoder { .. })
            | InputEvent::Released(ControlId::Encoder { .. } | ControlId::Button { .. })
            | InputEvent::Released(ControlId::Nav(Nav::TrackPrev | Nav::TrackNext)) => {}
            _ => return false,
        }
        true
    }

    fn toggle_record(&mut self) {
        if !self.seq.known() {
            return;
        }
        let rec = !self.seq.rec;
        self.seq.disarm();
        self.seq.rec = rec;
        self.seq.held.clear();
        self.say(if rec { "REC ON" } else { "REC OFF" }.to_owned());
    }

    /// A RECORD pad: always a `trig`; while PRK-4 plays also a trig on the step under the voice's
    /// playhead, unless that step is already on (panel `recordHit`: no rounding, no micro).
    fn pad_hit(&mut self, control: ControlId) {
        let (Some((voice, accent)), Some(step)) = (pad_of(control), step_of(control)) else { return };
        let velocity = if accent { ACCENT_VELOCITY } else { HIT_VELOCITY };
        self.bridge.borrow_mut().requests.push(json!({"type": "trig", "voice": voice + 1, "velocity": velocity}));
        self.seq.pad_until[step] = self.now.map(|now| now + TRIG_FLASH);
        if let Some(at) = self.seq.playing_step(voice) {
            self.edit_voice_steps(voice, &[at], |s| if s.on { s } else { seq::Step { on: true, accent, ..s } });
        }
    }

    fn select_voice(&mut self, dir: i32) {
        let next = (i32::try_from(self.seq.voice).unwrap_or(0) + dir).clamp(0, 3);
        self.seq.voice = usize::try_from(next).unwrap_or(0);
        self.seq.held.clear();
        self.say(format!("SEQ V{}", self.seq.voice + 1));
    }

    /// A step released: a tap toggles the trig (SHIFT: accent); after a turn it only ends the hold.
    fn release_step(&mut self, step: usize) {
        let Some(at) = self.seq.held.iter().position(|s| *s == step) else { return };
        self.seq.held.remove(at);
        let used = self.seq.used.contains(&step);
        self.seq.used.retain(|s| *s != step);
        if used || !self.seq.known() {
            return;
        }
        let shift = self.shift;
        self.edit_steps(&[step], |s| if shift { s.accent_toggled() } else { s.toggled() });
    }

    fn seq_turn(&mut self, row: u8, col: u8, delta: i16) {
        if !self.seq.known() || delta == 0 {
            return;
        }
        let dir = i32::from(delta.signum());
        let col = usize::from(col);
        let held = self.seq.held.clone();
        let voice = self.seq.voice;
        if !held.is_empty() {
            self.seq.mark_used();
        }
        let rec_step = self.seq.playing_step(voice).filter(|&p| self.seq.rec && self.seq.row().steps[p].on);
        match (row, held.is_empty()) {
            (0, true) if rec_step.is_some() => {
                // Recording over a playing trig: lock it, like the panel's REC (panel.html voiceSet).
                let at = rec_step.unwrap_or(0);
                let base = self.value(&param_id(DESTS[col], voice)).unwrap_or(0.0);
                let row = self.edit_steps(&[at], |s| s.with_lock_turned(col, delta, base));
                let value = row.steps[at].locks[col].unwrap_or(base);
                self.say(format!("V{} STEP {} {} {value:.2}", voice + 1, at + 1, DESTS[col].to_uppercase()));
            }
            (0, true) => {
                let id = param_id(DESTS[col], voice);
                if let Some(current) = self.value(&id) {
                    let value = super::mapping::relative(current, delta);
                    self.set(&id, value);
                    self.fader_param_moved(&id, value);
                    self.say(format!("V{} {} {:.2}", voice + 1, DESTS[col].to_uppercase(), value));
                }
            }
            (0, false) => {
                let base = self.value(&param_id(DESTS[col], voice)).unwrap_or(0.0);
                let shift = self.shift;
                let row = self.edit_steps(&held, |s| {
                    if shift { s.without_lock(col) } else { s.with_lock_turned(col, delta, base) }
                });
                let lock = row.steps[held[0]].locks[col];
                let value = lock.map_or_else(|| "OFF".to_owned(), |v| format!("{v:.2}"));
                self.say(format!("V{} STEP {} {} {value}", voice + 1, held[0] + 1, DESTS[col].to_uppercase()));
            }
            (1, true) => {
                let Some(&setting) = SETTINGS.get(col) else { return };
                let old = self.seq.row();
                let want = old.with_setting(setting, dir);
                self.edit_row(want, vec![want.track_request(&old, voice)]);
                self.say(format!("V{} {}", voice + 1, want.setting_label(setting)));
            }
            (1, false) => {
                let Some(&option) = STEP_OPTIONS.get(col) else { return };
                let row = self.edit_steps(&held, |s| s.with_option(option, dir));
                self.say(format!("V{} STEP {} {}", voice + 1, held[0] + 1, row.steps[held[0]].option_label(option)));
            }
            _ => {}
        }
    }

    /// Applies `edit` to `steps` of the selected voice, shows it at once and queues one `step`
    /// request per changed step; returns the new row.
    fn edit_steps(&mut self, steps: &[usize], edit: impl Fn(seq::Step) -> seq::Step) -> Row {
        self.edit_voice_steps(self.seq.voice, steps, edit)
    }

    /// Shows `want` as the selected voice's row, queuing the `step` requests that get there.
    pub(super) fn edit_steps_to(&mut self, want: Row) {
        let old = self.seq.row();
        let requests = step_requests(&old, &want, self.seq.voice);
        self.edit_row(want, requests);
    }

    /// [`Self::edit_steps`] on voice `voice` (0-based).
    pub(super) fn edit_voice_steps(
        &mut self,
        voice: usize,
        steps: &[usize],
        edit: impl Fn(seq::Step) -> seq::Step,
    ) -> Row {
        let old = self.seq.rows.shown()[voice];
        let mut want = old;
        for &s in steps {
            want.steps[s] = edit(old.steps[s]);
        }
        let requests = step_requests(&old, &want, voice);
        self.edit_voice_row(voice, want, requests);
        want
    }

    /// Shows `want` as the selected voice's row and queues `requests`.
    fn edit_row(&mut self, want: Row, requests: Vec<Value>) {
        self.edit_voice_row(self.seq.voice, want, requests);
    }

    /// Shows `want` as voice `voice`'s row and queues `requests`.
    fn edit_voice_row(&mut self, voice: usize, want: Row, requests: Vec<Value>) {
        let Some(now) = self.now else { return };
        let mut rows = self.seq.rows.shown();
        if rows[voice] == want {
            return;
        }
        rows[voice] = want;
        self.seq.rows.go(rows, now);
        self.bridge.borrow_mut().requests.extend(requests);
    }

    /// SEQ LED of `control`; `None` when not a SEQ control (faders are handled by the page map).
    pub(super) fn seq_led(&self, control: ControlId) -> Option<Option<Rgb>> {
        if !self.seq.known() {
            return matches!(control, ControlId::Encoder { .. } | ControlId::Button { .. }).then_some(None);
        }
        let row = self.seq.row();
        let colour = VOICE_COLOURS[self.seq.voice];
        let held = !self.seq.held.is_empty();
        Some(match control {
            ControlId::Button { .. } if self.seq.rec => {
                let (voice, accent) = pad_of(control)?;
                let flashing = self.seq.pad_until[step_of(control)?].zip(self.now).is_some_and(|(u, now)| now < u);
                Some(if flashing {
                    Rgb::WHITE
                } else if accent {
                    VOICE_COLOURS[voice]
                } else {
                    VOICE_COLOURS[voice].scaled(TRIG_DIM)
                })
            }
            ControlId::Button { .. } => {
                let step = step_of(control)?;
                let s = row.steps[step];
                let playing = self.seq.playhead[self.seq.voice] == Some(step);
                if playing || self.seq.held.contains(&step) {
                    Some(Rgb::WHITE)
                } else if s.accent {
                    Some(colour)
                } else if s.on {
                    Some(colour.scaled(TRIG_DIM))
                } else {
                    (step / 4 % 2 == 0 && step < row.len).then(|| Rgb::WHITE.scaled(GROUP_DIM))
                }
            }
            ControlId::Encoder { row: 0, col } => {
                let id = param_id(DESTS[usize::from(col)], self.seq.voice);
                let locked = held && self.seq.held.iter().any(|&s| row.steps[s].locks[usize::from(col)].is_some());
                #[allow(clippy::cast_possible_truncation)]
                let level = self.value(&id).map_or(MUTED_DIM, |v| (KNOB_LED_FLOOR + (1.0 - KNOB_LED_FLOOR) * v) as f32);
                Some(if locked { Rgb::WHITE } else { colour.scaled(level) })
            }
            ControlId::Encoder { row: 1, col } if held => STEP_OPTIONS.get(usize::from(col)).map(|_| SEQ_COLOUR),
            ControlId::Encoder { row: 1, col } => SETTINGS
                .get(usize::from(col))
                .map(|&s| if row.setting_active(s) { SEQ_COLOUR } else { SEQ_COLOUR.scaled(MUTED_DIM) }),
            ControlId::Encoder { .. } => None,
            _ => return None,
        })
    }

    /// Track ◂ ▸ LEDs on SEQ: lit where another voice exists.
    pub(super) fn seq_nav_leds(&self) -> Vec<(ControlId, Rgb)> {
        if !self.seq.known() {
            return Vec::new();
        }
        let mut leds = Vec::new();
        if self.seq.voice > 0 {
            leds.push((ControlId::Nav(Nav::TrackPrev), Rgb::WHITE));
        }
        if self.seq.voice + 1 < VOICES {
            leds.push((ControlId::Nav(Nav::TrackNext), Rgb::WHITE));
        }
        if self.seq.rec {
            leds.push((ControlId::Nav(Nav::Record), Rgb::RED));
        }
        leds
    }

    /// Whether RECORD is armed on the SEQ page. Public only so the integration tests in
    /// `tests/prk4_seq.rs` can observe it; the hub itself reads the LED instead.
    pub fn seq_recording(&self) -> bool {
        self.seq.recording()
    }

    /// OLED idle text on SEQ (`SEQ V2  LEN 16`).
    /// The SEQ home grid of the selected voice, once PRK-4 reported its pattern.
    pub(super) fn seq_grid(&self) -> Option<Grid> {
        let seq = &self.seq;
        seq.known().then(|| Grid {
            trigs: seq.row().steps.map(|s| s.on),
            playhead: seq.playing_step(seq.voice),
            held: seq.held.clone(),
        })
    }

    pub(super) fn seq_title(&self) -> String {
        if !self.seq.known() {
            return "SEQ  NO PATTERN".to_owned();
        }
        let voice = self.seq.voice;
        if self.seq.rec {
            return self
                .seq
                .playing_step(voice)
                .map_or_else(|| format!("REC V{}", voice + 1), |p| format!("REC V{}  STEP {}", voice + 1, p + 1));
        }
        format!("SEQ V{}  LEN {}", voice + 1, self.seq.row().len)
    }
}
