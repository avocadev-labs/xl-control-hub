//! Pure PERFORM page mapping and offset values. Offsets are temporary per-voice amounts PRK-4 adds
//! on top of the saved sound (link `offset` / `offset_reset` / `offsets`, PRK-4 DECISIONS §43);
//! they are never host params and never saved. No I/O, so it is unit tested.

use avocado_hal::ControlId;
use serde_json::{Value, json};

use super::mapping::VOICES;
use super::routes::DESTS;

/// Offset resolution: units per 1.0. Values on this grid survive PRK-4's f32 round trip exactly,
/// so echoes compare equal.
pub const UNITS: i16 = 256;

/// Units per encoder detent (1/128, like the other pages).
pub const ENCODER_UNITS: i16 = 2;

/// Offset rows: the four voices, then [`GLOBAL`] (PRK-4 DECISIONS §51).
pub const ROWS: usize = VOICES + 1;
/// The row of the voice-less BBD/master offsets, in [`GLOBAL_PARAMS`] order.
pub const GLOBAL: usize = VOICES;
/// PRK-4's global offset targets, in the order of the `offsets` event's `global` array.
pub const GLOBAL_PARAMS: [&str; DESTS.len()] = [
    "bbd_time",
    "bbd_feedback",
    "bbd_rate",
    "bbd_depth",
    "master_volume",
    "master_send",
    "master_threshold",
    "master_amount",
];

/// Every offset row, voices then [`GLOBAL`].
pub type Table = [Offsets; ROWS];

/// Link name of `param` in `row` ([`DESTS`] for a voice, [`GLOBAL_PARAMS`] for [`GLOBAL`]).
pub fn param_name(row: usize, param: usize) -> &'static str {
    if row == GLOBAL { GLOBAL_PARAMS[param] } else { DESTS[param] }
}

/// One voice's offsets in [`DESTS`] order, in 1/[`UNITS`] steps (-UNITS..=UNITS).
pub type Offsets = [i16; DESTS.len()];

/// Encoder rows 1-3 of column A, then of column B (approved mock-up).
const ENCODERS: [[&str; 3]; 2] = [["cut", "drive", "p1"], ["p2", "send", "level"]];

/// SHIFT + fader of column A, column B (H15 moved them under SHIFT).
const FADERS: [&str; 2] = ["tune", "decay"];

/// PERFORM controls that are not voice buttons (MUTE/TRIG/SOLO are `mapping::voice_button`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerformControl {
    /// Offset of [`DESTS`]`[param]` (encoders relative, faders absolute).
    Offset(usize),
    /// Clear this voice's offsets (row 2 B).
    Reset,
    /// SHIFT row 2 B: clear every voice's offsets.
    ResetAll,
    /// Row 2 A: HOLD fx. PRK-4 has no FX hold/freeze, so it stays dark and does nothing.
    HoldFx,
}

/// Voice (0-based) and control of `id` on PERFORM; `None` for voice buttons, the SHIFT VCF ▸ step
/// (`mapping::target`), unshifted faders ([`fader`]) and anything else.
pub fn control(id: ControlId, shift: bool) -> Option<(usize, PerformControl)> {
    let (col, name) = match id {
        ControlId::Encoder { row, col } => (col, *ENCODERS.get(usize::from(col % 2))?.get(usize::from(row))?),
        ControlId::Fader(col) if shift => (col, FADERS[usize::from(col % 2)]),
        ControlId::Button { row: 1, col } => {
            let control = match (col % 2, shift) {
                (0, false) => PerformControl::HoldFx,
                (1, false) => PerformControl::Reset,
                (1, true) => PerformControl::ResetAll,
                _ => return None,
            };
            return voice(col).map(|v| (v, control));
        }
        _ => return None,
    };
    let param = DESTS.iter().position(|d| *d == name)?;
    voice(col).map(|v| (v, PerformControl::Offset(param)))
}

/// An unshifted PERFORM fader (H15): faders 1-7 are macros M1-M7, fader 8 is SCENE MORPH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaderControl {
    Macro(usize),
    Scene,
}

/// What fader `id` does on PERFORM without SHIFT (SHIFT: TUNE/DECAY offsets, [`control`]).
pub fn fader(id: ControlId, shift: bool) -> Option<FaderControl> {
    match id {
        ControlId::Fader(col) if !shift && col < 7 => Some(FaderControl::Macro(usize::from(col))),
        ControlId::Fader(7) if !shift => Some(FaderControl::Scene),
        _ => None,
    }
}

fn voice(col: u8) -> Option<usize> {
    let v = usize::from(col / 2);
    (v < VOICES).then_some(v)
}

/// `units` moved by `delta` detents, clamped.
pub fn relative(units: i16, delta: i16) -> i16 {
    units.saturating_add(delta.saturating_mul(ENCODER_UNITS)).clamp(-UNITS, UNITS)
}

/// Offset units of a fader at `pos` (0..1): centre = no offset.
pub fn from_fader(pos: f64) -> i16 {
    #[allow(clippy::cast_possible_truncation)]
    let units = ((pos.clamp(0.0, 1.0) * 2.0 - 1.0) * f64::from(UNITS)).round() as i16;
    units
}

/// Fader position (0..1) of an offset, for soft takeover.
pub fn to_fader(units: i16) -> f64 {
    (f64::from(units) / f64::from(UNITS) + 1.0) / 2.0
}

/// Offset as a value -1..1.
pub fn value(units: i16) -> f64 {
    f64::from(units) / f64::from(UNITS)
}

/// OLED text of an offset (`+0.15`, `-1.00`).
pub fn text(units: i16) -> String {
    format!("{:+.2}", value(units))
}

/// The link `offset` request for row `row` (voice 0-based, or [`GLOBAL`] without a voice).
pub fn request(row: usize, param: usize, units: i16) -> Value {
    let name = param_name(row, param);
    if row == GLOBAL {
        return json!({"type": "offset", "param": name, "value": value(units)});
    }
    json!({"type": "offset", "voice": row + 1, "param": name, "value": value(units)})
}

/// The link `offset_reset` request for one voice (0-based) or all.
pub fn reset_request(voice: Option<usize>) -> Value {
    json!({"type": "offset_reset", "voice": voice.map(|v| v + 1)})
}

/// An `offsets` event as rows: `values` plus `global` (all zero from a PRK-4 without it).
pub fn parse_frame(frame: &Value) -> Option<Table> {
    let voices = parse(&frame["values"])?;
    let global = if frame["global"].is_null() { Offsets::default() } else { snap_row(&frame["global"])? };
    let mut out = [Offsets::default(); ROWS];
    out[..VOICES].copy_from_slice(&voices);
    out[GLOBAL] = global;
    Some(out)
}

/// The four voices of an `offsets` event's `values`, snapped to the grid; `None` if malformed.
pub fn parse(values: &Value) -> Option<[Offsets; VOICES]> {
    let list = values.as_array()?;
    if list.len() != VOICES {
        return None;
    }
    let mut out = [Offsets::default(); VOICES];
    for (slot, row) in out.iter_mut().zip(list) {
        *slot = snap_row(row)?;
    }
    Some(out)
}

/// One row of eight values -1..1 snapped to the grid.
fn snap_row(row: &Value) -> Option<Offsets> {
    let row = row.as_array().filter(|r| r.len() == DESTS.len())?;
    let mut out = Offsets::default();
    for (unit, v) in out.iter_mut().zip(row) {
        let v = v.as_f64().filter(|v| v.is_finite())?.clamp(-1.0, 1.0);
        #[allow(clippy::cast_possible_truncation)]
        let snapped = (v * f64::from(UNITS)).round() as i16;
        *unit = snapped;
    }
    Some(out)
}
