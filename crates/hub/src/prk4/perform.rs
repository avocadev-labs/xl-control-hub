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

/// The link `offset` request for voice `voice` (0-based), param index `param`.
pub fn request(voice: usize, param: usize, units: i16) -> Value {
    json!({"type": "offset", "voice": voice + 1, "param": DESTS[param], "value": value(units)})
}

/// The link `offset_reset` request for one voice (0-based) or all.
pub fn reset_request(voice: Option<usize>) -> Value {
    json!({"type": "offset_reset", "voice": voice.map(|v| v + 1)})
}

/// The four voices of an `offsets` event's `values`, snapped to the grid; `None` if malformed.
pub fn parse(values: &Value) -> Option<[Offsets; VOICES]> {
    let list = values.as_array()?;
    if list.len() != VOICES {
        return None;
    }
    let mut out = [Offsets::default(); VOICES];
    for (slot, row) in out.iter_mut().zip(list) {
        let row = row.as_array().filter(|r| r.len() == DESTS.len())?;
        for (unit, v) in slot.iter_mut().zip(row) {
            let v = v.as_f64().filter(|v| v.is_finite())?.clamp(-1.0, 1.0);
            #[allow(clippy::cast_possible_truncation)]
            let snapped = (v * f64::from(UNITS)).round() as i16;
            *unit = snapped;
        }
    }
    Some(out)
}
