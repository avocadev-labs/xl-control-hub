//! SEQ page glue (docs/MIDI_CHART.md): the 16 buttons are the selected voice's steps, encoders
//! edit its sound, track settings or the held steps' locks and options. Steps live in PRK-4's
//! saved pattern (link `step` / `track` requests, `pattern` / `playhead` events); everything stays
//! dark until PRK-4 reported its pattern (an older PRK-4 never does).

use avocado_hal::{ControlId, InputEvent, Nav, Rgb};
use serde_json::Value;

use super::mapping::{VOICE_COLOURS, VOICES, param_id};
use super::pending::Reported;
use super::routes::DESTS;
use super::seq::{self, Row, SETTINGS, STEP_OPTIONS};
use super::{MUTED_DIM, Prk4Profile};

/// SEQ menu colour (approved mock-up): row-2 track settings.
pub const SEQ_COLOUR: Rgb = Rgb(0x5f, 0xd3, 0x8a);
/// Brightness of a trig without accent.
const TRIG_DIM: f32 = 0.3;
/// Brightness of an empty step in the lit groups of four (steps 1-4, 9-12).
const GROUP_DIM: f32 = 0.04;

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
    voice: usize,
    /// Held step buttons, in press order.
    held: Vec<usize>,
    /// An encoder was turned while steps were held: their release does not toggle.
    used: bool,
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

    fn row(&self) -> Row {
        self.rows.shown()[self.voice]
    }
}

/// Step index of a step button.
fn step_of(control: ControlId) -> Option<usize> {
    match control {
        ControlId::Button { row, col } if row < 2 && col < 8 => Some(usize::from(row) * 8 + usize::from(col)),
        _ => None,
    }
}

impl Prk4Profile {
    /// Handles a SEQ page event; `false` when it is not the SEQ page's (faders, SHIFT).
    pub(super) fn seq_handle(&mut self, event: &InputEvent) -> bool {
        match *event {
            InputEvent::Pressed(ControlId::Nav(Nav::TrackPrev)) => self.select_voice(-1),
            InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)) => self.select_voice(1),
            InputEvent::Pressed(control) if step_of(control).is_some() => {
                let step = step_of(control).unwrap_or(0);
                if self.seq.held.is_empty() {
                    self.seq.used = false;
                }
                if !self.seq.held.contains(&step) {
                    self.seq.held.push(step);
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
        if self.seq.used || !self.seq.known() {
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
            self.seq.used = true;
        }
        match (row, held.is_empty()) {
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
        let voice = self.seq.voice;
        let old = self.seq.row();
        let mut want = old;
        for &s in steps {
            want.steps[s] = edit(old.steps[s]);
        }
        let requests: Vec<Value> = steps
            .iter()
            .filter(|&&s| want.steps[s] != old.steps[s])
            .map(|&s| want.steps[s].request(old.steps[s], voice, s))
            .collect();
        self.edit_row(want, requests);
        want
    }

    /// Shows `want` as the selected voice's row and queues `requests`.
    fn edit_row(&mut self, want: Row, requests: Vec<Value>) {
        let Some(now) = self.now else { return };
        let mut rows = self.seq.rows.shown();
        if rows[self.seq.voice] == want {
            return;
        }
        rows[self.seq.voice] = want;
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
                let level = self.value(&id).map_or(MUTED_DIM, |v| (0.15 + 0.85 * v) as f32);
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
        leds
    }

    /// OLED idle text on SEQ (`SEQ V2  LEN 16`).
    pub(super) fn seq_title(&self) -> String {
        if !self.seq.known() {
            return "SEQ  NO PATTERN".to_owned();
        }
        format!("SEQ V{}  LEN {}", self.seq.voice + 1, self.seq.row().len)
    }
}
