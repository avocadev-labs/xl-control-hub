//! DFAM PANEL and STEPS layout (approved mock-up, docs/MIDI_CHART.md): which DFAM Companion
//! control each XL 3 control drives, and the section colours. Pure, so tests check the layout.

use avocado_hal::{ControlId, Rgb};

/// Page 1: the whole front panel.
pub const PANEL: usize = 0;
/// Page 2: melody work (pitch and velocity on the encoders, pitch on the faders).
pub const STEPS: usize = 1;
/// Page names.
pub const PAGES: [&str; 2] = ["PANEL", "STEPS"];
/// DFAM sequencer steps, one per column.
pub const STEP_COUNT: usize = 8;

const PANEL_ROW1: [&str; 8] =
    ["vco_decay", "vco1_eg_amount", "vco1_freq", "fm_amount", "vco2_eg_amount", "vco2_freq", "noise_vcf_mod", "tempo"];
const PANEL_ROW2: [&str; 8] =
    ["mix_vco1", "mix_noise", "mix_vco2", "vcf_cutoff", "vcf_resonance", "vcf_eg_amount", "vcf_decay", "vca_decay"];
const SWITCHES: [&str; 6] = ["vco1_wave", "hard_sync", "vco2_wave", "seq_pitch_mod", "vcf_mode", "vca_eg_speed"];

/// What a grid button does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Button {
    /// Top row: a sequencer step (0-based).
    Step(usize),
    /// Bottom row: a panel switch, stepped to its next position.
    Switch(&'static str),
    /// TRIGGER / ADVANCE: the Companion has no link request for them yet (dark).
    Trigger,
    Advance,
}

/// `pitch_<n>` / `velocity_<n>` for 0-based `step`.
pub fn step_param(row: &str, step: usize) -> String {
    format!("{row}_{}", step + 1)
}

/// The step row (`pitch` or `velocity`) and 0-based step of a sequencer param.
pub fn step_of(id: &str) -> Option<(&str, usize)> {
    let (row, n) = id.split_once('_')?;
    let n: usize = n.parse().ok()?;
    (matches!(row, "pitch" | "velocity") && (1..=STEP_COUNT).contains(&n)).then_some((row, n - 1))
}

/// The param an encoder or fader drives on `page`. Page 2's PITCH ROW and SCALE (row 3, columns 1-2)
/// are not on the link yet, so they map to nothing.
pub fn param(page: usize, id: ControlId) -> Option<String> {
    let col = |c: u8| usize::from(c);
    match (page, id) {
        (PANEL, ControlId::Encoder { row: 0, col: c }) => PANEL_ROW1.get(col(c)).map(|s| (*s).to_owned()),
        (PANEL, ControlId::Encoder { row: 1, col: c }) => PANEL_ROW2.get(col(c)).map(|s| (*s).to_owned()),
        (PANEL, ControlId::Encoder { row: 2, col: c }) | (STEPS, ControlId::Encoder { row: 0, col: c }) => {
            Some(step_param("pitch", col(c)))
        }
        (STEPS, ControlId::Encoder { row: 1, col: c }) | (PANEL, ControlId::Fader(c)) => {
            Some(step_param("velocity", col(c)))
        }
        (STEPS, ControlId::Encoder { row: 2, col: 7 }) => Some("volume".to_owned()),
        (STEPS, ControlId::Fader(c)) => Some(step_param("pitch", col(c))),
        _ => None,
    }
    .filter(|_| matches!(id, ControlId::Fader(c) | ControlId::Encoder { col: c, .. } if col(c) < STEP_COUNT))
}

/// The grid button at `id` (same on both pages).
pub fn button(id: ControlId) -> Option<Button> {
    match id {
        ControlId::Button { row: 0, col } if usize::from(col) < STEP_COUNT => Some(Button::Step(col.into())),
        ControlId::Button { row: 1, col: 6 } => Some(Button::Trigger),
        ControlId::Button { row: 1, col: 7 } => Some(Button::Advance),
        ControlId::Button { row: 1, col } => SWITCHES.get(usize::from(col)).map(|s| Button::Switch(s)),
        _ => None,
    }
}

/// Section colour of a param: VCO orange, MIX green, VCF blue, VCA pink, SEQ white.
pub fn colour(id: &str) -> Rgb {
    if id.starts_with("mix_") {
        Rgb(0x2b, 0xd4, 0x6a)
    } else if id.starts_with("vcf") || id == "noise_vcf_mod" {
        Rgb(0x5b, 0xc8, 0xff)
    } else if id.starts_with("vca") || id == "volume" {
        Rgb(0xff, 0x5d, 0x8b)
    } else if id.starts_with("vco") || id == "fm_amount" || id == "hard_sync" {
        Rgb(0xff, 0xb0, 0x2e)
    } else {
        Rgb(0xe8, 0xee, 0xf6)
    }
}

/// True if the DFAM knob is set by hand in EXTERNAL mode: every control except TEMPO (the clock
/// goes to the D-Thing), as the mock-up marks them.
pub fn hand_set(id: &str) -> bool {
    id != "tempo"
}
