//! Pure SOUND page mapping: which control drives which PRK-4 parameter, and the value math
//! (relative encoders, stepped switches, fader soft takeover). No I/O, so it is unit tested.

use avocado_hal::{ControlId, Rgb};

/// Voices on the page; voice `v` owns columns `2v` (A) and `2v + 1` (B).
pub const VOICES: usize = 4;

/// Voice colours V1..V4 (approved mock-up).
pub const VOICE_COLOURS: [Rgb; VOICES] =
    [Rgb(0xff, 0x7a, 0x1a), Rgb(0xf2, 0xc1, 0x4e), Rgb(0x35, 0xc4, 0xb5), Rgb(0x5b, 0x8c, 0xff)];

/// Encoder rows 1-3 of column A, then of column B (PRK-4 ids without the `_<voice>` suffix).
const ENCODERS: [[&str; 3]; 2] = [["tune", "decay", "p1"], ["p2", "drive", "send"]];

/// Fader of column A, column B.
const FADERS: [&str; 2] = ["cut", "level"];

/// Normalized change per encoder detent (128 detents end to end).
pub const ENCODER_STEP: f64 = 1.0 / 128.0;

/// A fader within this distance of its parameter catches it.
pub const TAKEOVER_WINDOW: f64 = 0.02;

/// What a control does on the SOUND page.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Continuous parameter: encoders move it relatively, faders absolutely (soft takeover).
    Knob(String),
    /// Stepped parameter: one step up (`1`) or down (`-1`), wrapping.
    Step(String, i32),
}

impl Target {
    /// The PRK-4 parameter id this target changes.
    pub fn param(&self) -> &str {
        match self {
            Target::Knob(id) | Target::Step(id, _) => id,
        }
    }
}

/// PRK-4 parameter id of `base` (e.g. `tune`) on voice `voice` (0-based): `tune_1`.
pub fn param_id(base: &str, voice: usize) -> String {
    format!("{base}_{}", voice + 1)
}

/// Voice (0-based) and side (0 = A, 1 = B) of a column 0..8.
fn voice_side(col: u8) -> Option<(usize, usize)> {
    let col = usize::from(col);
    (col < VOICES * 2).then_some((col / 2, col % 2))
}

/// Voice (0-based) of a page control, if it belongs to one.
pub fn voice_of(id: ControlId) -> Option<usize> {
    match id {
        ControlId::Encoder { col, .. } | ControlId::Button { col, .. } | ControlId::Fader(col) => {
            voice_side(col).map(|(v, _)| v)
        }
        ControlId::Nav(_) => None,
    }
}

/// Row-2 voice buttons that are not parameters (link `mute` / `trig`, Hub-side SOLO).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceButton {
    /// Column B: toggle the voice's mute.
    Mute,
    /// SHIFT + column A: hit the voice.
    Trig,
    /// SHIFT + column B: solo the voice (Hub-side).
    Solo,
}

/// Voice (0-based) and job of a row-2 voice button, `None` for any other control.
pub fn voice_button(id: ControlId, shift: bool) -> Option<(usize, VoiceButton)> {
    let ControlId::Button { row: 1, col } = id else {
        return None;
    };
    let (voice, side) = voice_side(col)?;
    match (side, shift) {
        (1, false) => Some((voice, VoiceButton::Mute)),
        (0, true) => Some((voice, VoiceButton::Trig)),
        (1, true) => Some((voice, VoiceButton::Solo)),
        _ => None,
    }
}

/// What `id` drives with Shift held or not; `None` = not a parameter (MUTE, TRIG, SOLO are
/// [`voice_button`]s).
pub fn target(id: ControlId, shift: bool) -> Option<Target> {
    match id {
        ControlId::Encoder { row, col } => {
            let (voice, side) = voice_side(col)?;
            let base = ENCODERS[side].get(usize::from(row))?;
            Some(Target::Knob(param_id(base, voice)))
        }
        ControlId::Fader(col) => {
            let (voice, side) = voice_side(col)?;
            Some(Target::Knob(param_id(FADERS[side], voice)))
        }
        ControlId::Button { row: 0, col } => {
            let (voice, side) = voice_side(col)?;
            let base = if side == 0 { "algo" } else { "mode" };
            Some(Target::Step(param_id(base, voice), if shift { -1 } else { 1 }))
        }
        ControlId::Button { row: 1, col } => {
            let (voice, side) = voice_side(col)?;
            (side == 0 && !shift).then(|| Target::Step(param_id("filter", voice), 1))
        }
        _ => None,
    }
}

/// Short OLED label of a parameter id (`p1_3` -> `PARAM 1`).
pub fn label(param: &str) -> &'static str {
    match param.rsplit_once('_').map_or(param, |(base, _)| base) {
        "tune" => "TUNE",
        "decay" => "DECAY",
        "p1" => "PARAM 1",
        "p2" => "PARAM 2",
        "drive" => "DRIVE",
        "send" => "FX SEND",
        "cut" => "VCF CUT",
        "level" => "LEVEL",
        "algo" => "ALGO",
        "mode" => "MODE",
        "filter" => "VCF",
        _ => "?",
    }
}

/// `value` moved by `delta` encoder detents, clamped to 0..1.
pub fn relative(value: f64, delta: i16) -> f64 {
    (value + f64::from(delta) * ENCODER_STEP).clamp(0.0, 1.0)
}

/// Next position of a switch with `steps` steps (`steps + 1` positions, nih-plug `step_count`),
/// moved by `dir` and wrapping; returns the normalized value.
pub fn step(value: f64, steps: usize, dir: i32) -> f64 {
    if steps == 0 {
        return value;
    }
    let positions = i64::try_from(steps).unwrap_or(1) + 1;
    // Positions are small (<= a few dozen), so the f64 round trip is exact.
    #[allow(clippy::cast_possible_truncation)]
    let current = (value.clamp(0.0, 1.0) * (positions - 1) as f64).round() as i64;
    let next = (current + i64::from(dir)).rem_euclid(positions);
    next as f64 / (positions - 1) as f64
}

/// Fader soft takeover: a fader only drives its parameter once it reached (or crossed) the
/// parameter's value, so a jump never happens on page entry or after a preset change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Takeover {
    caught: bool,
    last: Option<f64>,
}

impl Takeover {
    /// True once the fader drives its parameter.
    pub fn caught(&self) -> bool {
        self.caught
    }

    /// The fader moved to `pos` while the parameter is at `target`; true if `pos` should be sent.
    pub fn feed(&mut self, pos: f64, target: f64) -> bool {
        let crossed = self.last.is_some_and(|last| (last - target) * (pos - target) <= 0.0);
        if !self.caught && ((pos - target).abs() <= TAKEOVER_WINDOW || crossed) {
            self.caught = true;
        }
        self.last = Some(pos);
        self.caught
    }

    /// The parameter moved elsewhere (mouse, automation, preset): release unless the fader is
    /// still on it (our own echo).
    pub fn param_moved(&mut self, target: f64) {
        if self.last.is_none_or(|last| (last - target).abs() > TAKEOVER_WINDOW) {
            self.caught = false;
        }
    }

    /// Page entry: the fader must catch again (its position is unknown until it moves).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Which way to move the fader to catch: `Some(true)` up, `Some(false)` down, `None` caught
    /// or position unknown.
    pub fn hint(&self, target: f64) -> Option<bool> {
        let last = self.last.filter(|_| !self.caught)?;
        Some(target > last)
    }
}
