//! QUASAR-23 MIX/BD/BASS/SD/HHT/MOD layout (approved mock-up `docs/mockups/quasar-profile.html`):
//! which QUASAR param each XL 3 control drives, and the voice colours. Ids only: names, ranges and
//! choice counts come from QUASAR's `list`, which it builds from its `q23-params` table (DECISIONS #30).
//! `""` marks a mock-up control with no QUASAR param yet (dark).

use avocado_hal::{ControlId, Rgb};

/// Page names, in Page ◂ ▸ order.
pub const PAGES: [&str; 6] = ["MIX", "BD", "BASS", "SD", "HHT", "MOD"];
/// Voice param prefixes; `trig` voice n+1 is `VOICES[n]`.
pub const VOICES: [&str; 4] = ["bd", "bass", "sd", "hht"];
/// Page index of MIX and MOD (voice pages are 1..=4).
pub const MIX: usize = 0;
pub const MOD: usize = 5;

/// `*.recplay` positions in `q23-params` order (REC, MUTE, PLAY).
pub const MUTE: usize = 1;
pub const PLAY: usize = 2;

const FADERS: [&str; 8] =
    ["bd.vol", "bass.vol", "sd.vol", "hht.vol", "dist.drive", "fx.dlylvl", "fx.revlvl", "master.volume"];

const MIX_ROWS: [[&str; 8]; 3] = [
    ["bd.fx", "bass.fx", "sd.fx", "hht.fx", "fx.time", "fx.fb", "fx.dlylvl", "fx.revlvl"],
    ["bd.att", "bass.att", "sd.att", "hht.att", "lfo.freq", "lfo.amt", "clk.temp", "clk.amt"],
    ["bd.rel", "bass.rel", "sd.rel", "hht.rel", "dist.drive", "dist.mix", "shaos.freq", "master.volume"],
];

const MOD_ROWS: [[&str; 8]; 3] = [
    ["lfo.freq", "lfo.amt", "att1.knob", "att2.knob", "att3.knob", "att4.knob", "shaos.freq", "clk.temp"],
    ["fx.time", "fx.fb", "fx.tune", "fx.clkmod", "fx.dlylvl", "fx.revlvl", "dist.drive", "dist.mix"],
    ["clk.amt", "", "", "", "", "", "", "master.volume"],
];

/// Voice page rows 2-3 and row 1's columns 1-4 and 7-8 are the same for every voice.
const VOICE_ROW1: [&str; 8] = ["k2a", "k2b", "k3a", "k3b", "", "", "fx", "vol"];
const VOICE_ROW2: [&str; 8] = ["att", "rel", "att1.knob", "att2.knob", "lfo.freq", "lfo.amt", "dist.drive", "dist.mix"];
const VOICE_ROW3: [&str; 8] =
    ["fx.time", "fx.fb", "fx.tune", "fx.clkmod", "att3.knob", "att4.knob", "clk.temp", "clk.amt"];
/// Row 1 columns 5-6 per voice (BD and HHT: `k2b ext`/`k3b ext` are jacks, not params).
const VOICE_EXTRA: [[&str; 2]; 4] = [["", ""], ["bass.shape", "bass.warp"], ["sd.tune", "sd.amt"], ["", ""]];

/// What a grid button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Button {
    /// Row 2: `trig` voice (0-based, BD BASS SD HHT).
    Trig(usize),
    /// Row 2, last: SHIFT (finer encoders, switches step back).
    Shift,
    /// A switch param stepped to its next position (REC/MUTE/PLAY, S&H len, FX route...).
    Cycle(&'static str),
    /// MIX: a voice's `recplay` toggled between MUTE and PLAY.
    Mute(&'static str),
    /// A switch param set to one position (MOD: LFO LOW / MID / HI).
    Select(&'static str, usize),
}

/// The param an encoder or fader drives on `page`.
pub fn param(page: usize, id: ControlId) -> Option<String> {
    let id = match id {
        ControlId::Fader(c) => FADERS.get(usize::from(c)).map(|s| (*s).to_owned()),
        ControlId::Encoder { row, col } => knob(page, usize::from(row), usize::from(col)),
        _ => None,
    }?;
    (!id.is_empty()).then_some(id)
}

fn knob(page: usize, row: usize, col: usize) -> Option<String> {
    let fixed = |rows: &[[&str; 8]; 3]| rows.get(row).and_then(|r| r.get(col)).map(|s| (*s).to_owned());
    match page {
        MIX => fixed(&MIX_ROWS),
        MOD => fixed(&MOD_ROWS),
        _ => {
            let voice = *VOICES.get(page.checked_sub(1)?)?;
            let short = [VOICE_ROW1, VOICE_ROW2, VOICE_ROW3].get(row)?.get(col)?;
            Some(match (row, col) {
                (0, 4 | 5) => VOICE_EXTRA[page - 1][col - 4].to_owned(),
                (0, _) | (1, 0 | 1) => format!("{voice}.{short}"),
                _ => (*short).to_owned(),
            })
        }
    }
}

/// The grid button at `id` on `page`. Dark mock-up buttons (BD Add/Del, Rec/Play, Bank,
/// Clk reset on row 2, LFO wave) have no QUASAR param and map to nothing.
pub fn button(page: usize, id: ControlId) -> Option<Button> {
    let ControlId::Button { row, col } = id else { return None };
    let col = usize::from(col);
    match (row, page, col) {
        (1, _, 0..=3) => Some(Button::Trig(col)),
        (1, _, 7) => Some(Button::Shift),
        (0, MIX, 0..=3) => Some(Button::Mute(recplay(col))),
        (0, 2, 0..=2) => Some(Button::Select("bass.mode", col)),
        (0, 1 | 3 | 4, 0) | (0, 2, 3) => Some(Button::Cycle(recplay(page - 1))),
        (0, MOD, 1) => Some(Button::Select("lfo.range", 0)),
        (0, MOD, 2) => Some(Button::Select("lfo.range", 2)),
        (0, MOD, 3) => Some(Button::Select("lfo.range", 1)),
        (0, MOD, 4..=7) => Some(Button::Cycle(["shaos.len", "fx.route", "fx.mode", "clk.source"][col - 4])),
        _ => None,
    }
}

fn recplay(voice: usize) -> &'static str {
    ["bd.recplay", "bass.recplay", "sd.recplay", "hht.recplay"][voice]
}

/// Voice colours: BD red, BASS orange, SD teal, HHT yellow, FX purple, MOD cyan, else MIX white.
pub fn colour(id: &str) -> Rgb {
    match id.split('.').next().unwrap_or_default() {
        "bd" => Rgb(0xe4, 0x00, 0x2b),
        "bass" => Rgb(0xff, 0x9f, 0x1c),
        "sd" => Rgb(0x2e, 0xc4, 0xb6),
        "hht" => Rgb(0xff, 0xe6, 0x00),
        "fx" | "dist" => Rgb(0x9b, 0x5d, 0xe5),
        "lfo" | "shaos" | "att1" | "att2" | "att3" | "att4" => Rgb(0x4c, 0xc9, 0xf0),
        _ => Rgb(0xdd, 0xdd, 0xdd),
    }
}
