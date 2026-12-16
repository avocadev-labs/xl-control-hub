//! Pure SOUND, MIXER and MOD page mapping: which control drives which PRK-4 parameter, and the value math
//! (relative encoders, stepped switches, fader soft takeover). No I/O, so it is unit tested.

use avocado_hal::{ControlId, Rgb};

/// Voices on the page; voice `v` owns columns `2v` (A) and `2v + 1` (B).
pub const VOICES: usize = 4;

/// Voice colours V1..V4 (approved mock-up).
pub const VOICE_COLOURS: [Rgb; VOICES] =
    [Rgb(0xff, 0x7a, 0x1a), Rgb(0xf2, 0xc1, 0x4e), Rgb(0x35, 0xc4, 0xb5), Rgb(0x5b, 0x8c, 0xff)];

/// Page index of SOUND.
pub const SOUND: usize = 0;
/// Page index of MIXER.
pub const MIXER: usize = 1;
/// Page index of MOD.
pub const MOD: usize = 2;
/// Page index of SEQ (steps of one voice, `seq_page`).
pub const SEQ: usize = 3;
/// Page index of PERFORM (temporary offsets, `perform`).
pub const PERFORM: usize = 4;
/// Page index of MASTER FX (global BBD, send, compressor, volume; not split per voice).
pub const MASTER: usize = 5;
/// Page names, by index.
pub const PAGES: [&str; 6] = ["SOUND", "MIXER", "MOD", "SEQ", "PERFORM", "MASTER FX"];

/// Colour of the MASTER FX page (approved mock-up).
pub const MASTER_COLOUR: Rgb = Rgb(0x5b, 0xc8, 0xff);

/// MASTER FX encoders, row 1 then row 2 (row 3 dark). `bbd_dark`/`bbd_long` are switches: turn
/// right = on, left = off.
const MASTER_ENCODERS: [[Option<&str>; 8]; 2] = [
    [
        Some("bbd_time"),
        Some("bbd_feedback"),
        Some("bbd_rate"),
        Some("bbd_depth"),
        Some("bbd_dark"),
        Some("bbd_long"),
        Some("master_send"),
        Some("master_threshold"),
    ],
    [Some("master_amount"), Some("master_volume"), None, None, None, None, None, None],
];

/// MASTER FX faders 1-8 (`None` = dark).
const MASTER_FADERS: [Option<&str>; 8] = [
    Some("bbd_time"),
    Some("bbd_feedback"),
    Some("master_send"),
    Some("master_threshold"),
    Some("master_amount"),
    None,
    None,
    Some("master_volume"),
];

/// Whether `param` is a two-position switch (encoder: right = on, left = off; button toggles).
pub fn is_switch(param: &str) -> bool {
    matches!(param, "lfo_on" | "lfo_sync" | "bbd_long" | "bbd_dark")
}

/// MASTER FX buttons that are not parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterButton {
    /// Mute all four voices (ends solo).
    MuteAll,
    /// Unmute all four voices (ends solo).
    UnmuteAll,
}

/// The MASTER FX mute button at `id` on `page`, if any (row 2, columns 1-2). Tap, Stop and Play
/// are dark: PRK-4 has no link request for tempo or transport.
pub fn master_button(page: usize, id: ControlId) -> Option<MasterButton> {
    match (page, id) {
        (MASTER, ControlId::Button { row: 1, col: 0 }) => Some(MasterButton::MuteAll),
        (MASTER, ControlId::Button { row: 1, col: 1 }) => Some(MasterButton::UnmuteAll),
        _ => None,
    }
}

/// What `id` drives on MASTER FX.
fn master_target(id: ControlId) -> Option<Target> {
    let param = match id {
        ControlId::Encoder { row, col } => (*MASTER_ENCODERS.get(usize::from(row))?.get(usize::from(col))?)?,
        ControlId::Fader(col) => (*MASTER_FADERS.get(usize::from(col))?)?,
        ControlId::Button { row: 0, col: 0 } => "bbd_long",
        ControlId::Button { row: 0, col: 1 } => "bbd_dark",
        _ => return None,
    };
    Some(if is_switch(param) { Target::Step(param.to_owned(), 1) } else { Target::Knob(param.to_owned()) })
}

/// Colour of the global LFO controls (MOD menu colour).
pub const LFO_COLOUR: Rgb = Rgb(0xb0, 0x7c, 0xff);

/// Per page: encoder rows 1-3 of column A, then of column B (PRK-4 ids without the `_<voice>`
/// suffix). `None` = dark: MIXER's LFO depth slot, because PRK-4 has only a global `lfo_level`;
/// on MOD, row 1 is DEST/DEPTH ([`route_control`]).
const ENCODERS: [[[Option<&str>; 3]; 2]; 3] = [
    [[Some("tune"), Some("decay"), Some("p1")], [Some("p2"), Some("drive"), Some("send")]],
    [[Some("drive"), Some("cut"), Some("decay")], [Some("send"), None, Some("tune")]],
    [[None, Some("p1"), Some("cut")], [None, Some("p2"), Some("decay")]],
];

/// MOD faders 1-2 (global; faders 3-8 are dark).
const MOD_FADERS: [&str; 2] = ["lfo_rate", "lfo_level"];

/// SOUND and MIXER: fader of column A, column B.
const FADERS: [[&str; 2]; 2] = [["cut", "level"], ["send", "level"]];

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

/// Voice buttons that are not parameters (link `mute` / `trig`, Hub-side SOLO).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceButton {
    /// Toggle the voice's mute.
    Mute,
    /// Hit the voice.
    Trig,
    /// Solo the voice (Hub-side).
    Solo,
    /// MIXER SHIFT: mute all four, or unmute all if all are muted (ends solo).
    MuteAll,
    /// MIXER SHIFT: end solo and restore the earlier mutes.
    SoloClear,
}

/// Voice (0-based) and job of a voice button on `page`, `None` for any other control.
/// SOUND: row 2 B = MUTE, SHIFT row 2 A/B = TRIG/SOLO. MIXER: row 1 A/B = MUTE/SOLO (SHIFT:
/// MUTE all / SOLO clear), row 2 A = TRIG with or without SHIFT. MOD: row 1 B = MUTE (SHIFT SOLO),
/// row 2 columns 5-8 = TRIG V1..V4. PERFORM: row 1 A/B = TRIG/MUTE (SHIFT: SOLO/MUTE).
pub fn voice_button(page: usize, id: ControlId, shift: bool) -> Option<(usize, VoiceButton)> {
    let ControlId::Button { row, col } = id else {
        return None;
    };
    if page == MOD && row == 1 {
        let voice = usize::from(col.checked_sub(4)?);
        return (voice < VOICES).then_some((voice, VoiceButton::Trig));
    }
    let (voice, side) = voice_side(col)?;
    let button = match (page, row, side, shift) {
        (SOUND, 1, 1, false) | (MIXER, 0, 0, false) | (MOD, 0, 1, false) | (PERFORM, 0, 1, _) => VoiceButton::Mute,
        (SOUND, 1, 0, true) | (MIXER, 1, 0, _) | (PERFORM, 0, 0, false) => VoiceButton::Trig,
        (SOUND, 1, 1, true) | (MIXER, 0, 1, false) | (MOD, 0, 1, true) | (PERFORM, 0, 0, true) => VoiceButton::Solo,
        (MIXER, 0, 0, true) => VoiceButton::MuteAll,
        (MIXER, 0, 1, true) => VoiceButton::SoloClear,
        _ => return None,
    };
    Some((voice, button))
}

/// MOD page route controls: DEST (encoder row 1 A, button row 1 A) and DEPTH (encoder row 1 B).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteControl {
    Dest,
    Depth,
}

/// Voice (0-based) and route control of `id` on `page`, `None` for any other control.
pub fn route_control(page: usize, id: ControlId) -> Option<(usize, RouteControl)> {
    if page != MOD {
        return None;
    }
    let (voice, side) = match id {
        ControlId::Encoder { row: 0, col } => voice_side(col)?,
        ControlId::Button { row: 0, col } => voice_side(col).filter(|&(_, side)| side == 0)?,
        _ => return None,
    };
    Some((voice, if side == 0 { RouteControl::Dest } else { RouteControl::Depth }))
}

/// Whether `param` is one of PRK-4's global params (LFO, BBD, master; no voice).
pub fn is_global(param: &str) -> bool {
    param.starts_with("lfo_") || param.starts_with("bbd_") || param.starts_with("master_")
}

/// What `id` drives on `page` with Shift held or not; `None` = not a parameter (MUTE, TRIG, SOLO
/// are [`voice_button`]s) or a dark slot (MIXER LFO depth, SHIFT VCF off: PRK-4 has neither).
pub fn target(page: usize, id: ControlId, shift: bool) -> Option<Target> {
    if page == SEQ {
        // SEQ: faders 1-4 = voice levels; encoders and buttons are `seq_page`'s.
        let ControlId::Fader(col) = id else { return None };
        return (usize::from(col) < VOICES).then(|| Target::Knob(param_id("level", usize::from(col))));
    }
    if page == MASTER {
        return master_target(id);
    }
    if page == PERFORM {
        // PERFORM: only SHIFT + row 2 A (VCF ▸) is a parameter; offsets are `perform`'s.
        let ControlId::Button { row: 1, col } = id else { return None };
        let (voice, side) = voice_side(col)?;
        return (side == 0 && shift).then(|| Target::Step(param_id("filter", voice), 1));
    }
    let encoders = ENCODERS.get(page)?;
    match id {
        ControlId::Encoder { row, col } => {
            let (voice, side) = voice_side(col)?;
            let base = (*encoders[side].get(usize::from(row))?)?;
            Some(Target::Knob(param_id(base, voice)))
        }
        ControlId::Fader(col) if page == MOD => {
            MOD_FADERS.get(usize::from(col)).map(|id| Target::Knob((*id).to_owned()))
        }
        ControlId::Fader(col) => {
            let (voice, side) = voice_side(col)?;
            Some(Target::Knob(param_id(FADERS[page][side], voice)))
        }
        ControlId::Button { row: 1, col } if page == MOD => {
            let (id, dir) = match col {
                0 => ("lfo_on", 1),
                1 => ("lfo_sync", 1),
                2 => ("lfo_wave", if shift { -1 } else { 1 }),
                _ => return None,
            };
            Some(Target::Step(id.to_owned(), dir))
        }
        ControlId::Button { row: 0, .. } if page == MOD => None,
        ControlId::Button { row: 0, col } if page == SOUND => {
            let (voice, side) = voice_side(col)?;
            let base = if side == 0 { "algo" } else { "mode" };
            Some(Target::Step(param_id(base, voice), if shift { -1 } else { 1 }))
        }
        ControlId::Button { row: 1, col } => {
            let (voice, side) = voice_side(col)?;
            let filter_side = if page == SOUND { 0 } else { 1 };
            (side == filter_side && !shift).then(|| Target::Step(param_id("filter", voice), 1))
        }
        _ => None,
    }
}

/// Short OLED label of a parameter id (`p1_3` -> `PARAM 1`).
pub fn label(param: &str) -> &'static str {
    let base = if is_global(param) { param } else { param.rsplit_once('_').map_or(param, |(base, _)| base) };
    match base {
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
        "lfo_rate" => "LFO RATE",
        "lfo_level" => "MOD LEVEL",
        "lfo_on" => "LFO",
        "lfo_sync" => "LFO SYNC",
        "lfo_wave" => "LFO WAVE",
        "bbd_time" => "BBD TIME",
        "bbd_feedback" => "BBD FEEDBACK",
        "bbd_rate" => "BBD RATE",
        "bbd_depth" => "BBD DEPTH",
        "bbd_dark" => "BBD DARK",
        "bbd_long" => "BBD LONG",
        "master_send" => "SEND",
        "master_threshold" => "COMP THR",
        "master_amount" => "COMP AMOUNT",
        "master_volume" => "VOLUME",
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
