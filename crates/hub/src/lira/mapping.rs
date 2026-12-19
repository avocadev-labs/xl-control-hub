//! LIRA-8 VOICES/MOD layout (approved mock-up `LIRA8_XL3_mockup_v2.html`, DECISIONS #32): which
//! LIRA-8 param each XL 3 control drives, its label and its colour. Ids are LIRA-8's Pd keys as its
//! link `list` serves them (LIRA-8-rs `lira8-dsp/src/params.rs`). The encoders and faders are the same
//! on both pages; only the bottom button row changes. The top button row (voice triggers, L3) is dark.

use avocado_hal::{ControlId, Rgb};

/// Page names, in Page ◂ ▸ order.
pub const PAGES: [&str; 2] = ["VOICES", "MOD"];
/// Page indices.
pub const VOICES: usize = 0;
pub const MOD: usize = 1;

/// The control group, which sets the colour (mock-up legend).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Voice,
    Mod,
    Pitch,
    Dist,
    Delay,
    Out,
    Switch,
}

/// One mapped control: its label and the params it drives (the first is the one shown).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub label: &'static str,
    pub ids: &'static [&'static str],
    pub group: Group,
}

const fn c(label: &'static str, ids: &'static [&'static str], group: Group) -> Control {
    Control { label, ids, group }
}

use Group::{Delay, Dist, Mod, Out, Pitch, Switch, Voice};

const ENCODERS: [[Control; 8]; 3] = [
    [
        c("TUNE 1", &["tune-1"], Voice),
        c("TUNE 2", &["tune-2"], Voice),
        c("TUNE 3", &["tune-3"], Voice),
        c("TUNE 4", &["tune-4"], Voice),
        c("TUNE 5", &["tune-5"], Voice),
        c("TUNE 6", &["tune-6"], Voice),
        c("TUNE 7", &["tune-7"], Voice),
        c("TUNE 8", &["tune-8"], Voice),
    ],
    [
        c("SHARP 1-2", &["sharp-12"], Mod),
        c("MOD 1-2", &["mod-12"], Mod),
        c("SHARP 3-4", &["sharp-34"], Mod),
        c("MOD 3-4", &["mod-34"], Mod),
        c("SHARP 5-6", &["sharp-56"], Mod),
        c("MOD 5-6", &["mod-56"], Mod),
        c("SHARP 7-8", &["sharp-78"], Mod),
        c("MOD 7-8", &["mod-78"], Mod),
    ],
    [
        c("PITCH 1-4", &["pitch-1234"], Pitch),
        c("HOLD 1-4", &["hold-1234"], Pitch),
        c("PITCH 5-8", &["pitch-5678"], Pitch),
        c("HOLD 5-8", &["hold-5678"], Pitch),
        c("LFO F-A", &["f-a"], Dist),
        c("LFO F-B", &["f-b"], Dist),
        c("DRIVE", &["drv"], Dist),
        c("DIST MIX", &["dst-mix"], Dist),
    ],
];

/// Fader 7 (DRONE) moves both HOLDs together.
const FADERS: [Control; 8] = [
    c("TIME 1", &["time-1"], Delay),
    c("TIME 2", &["time-2"], Delay),
    c("MOD 1", &["mod-1"], Delay),
    c("MOD 2", &["mod-2"], Delay),
    c("FEEDBACK", &["feedback"], Delay),
    c("DELAY MIX", &["del-mix"], Delay),
    c("DRONE", &["hold-1234", "hold-5678"], Out),
    c("VOLUME", &["vol"], Out),
];

const SWITCHES: [[Control; 8]; 2] = [
    [
        c("FAST 1-2", &["fast-12"], Switch),
        c("FAST 3-4", &["fast-34"], Switch),
        c("FAST 5-6", &["fast-56"], Switch),
        c("FAST 7-8", &["fast-78"], Switch),
        c("TOTAL FB", &["total-fb"], Switch),
        c("VIBRATO", &["vibrato"], Switch),
        c("SWITCH", &["switch"], Switch),
        c("LINK", &["link"], Switch),
    ],
    [
        c("SOURCE 1-2", &["source-12"], Switch),
        c("SOURCE 3-4", &["source-34"], Switch),
        c("SOURCE 5-6", &["source-56"], Switch),
        c("SOURCE 7-8", &["source-78"], Switch),
        c("AND / OR", &["andor"], Switch),
        c("DELAY MOD", &["del-mod"], Switch),
        c("LFO WAVE", &["lfo-wav"], Switch),
        c("QUANTIZE", &["quantize"], Switch),
    ],
];

/// The control at `id` on `page`: encoders, faders and the bottom button row (switches, stepped to
/// their next position on press). The top button row and nav buttons map to nothing.
pub fn control(page: usize, id: ControlId) -> Option<Control> {
    match id {
        ControlId::Encoder { row, col } => ENCODERS.get(usize::from(row))?.get(usize::from(col)).copied(),
        ControlId::Fader(col) => FADERS.get(usize::from(col)).copied(),
        ControlId::Button { row: 1, col } => SWITCHES.get(page)?.get(usize::from(col)).copied(),
        _ => None,
    }
}

/// True for the top button row (voice triggers, plan L3: dark for now).
pub fn is_voice_button(id: ControlId) -> bool {
    matches!(id, ControlId::Button { row: 0, .. })
}

/// Mock-up legend colours.
pub fn colour(group: Group) -> Rgb {
    match group {
        Voice => Rgb(0xe8, 0xa3, 0x3d),
        Mod => Rgb(0x3f, 0xb6, 0xc9),
        Pitch => Rgb(0xa7, 0x7d, 0xe0),
        Dist => Rgb(0xe0, 0x53, 0x3f),
        Delay => Rgb(0x5c, 0xc4, 0x6a),
        Out => Rgb(0xf2, 0xf2, 0xf2),
        Switch => Rgb(0xff, 0x6f, 0xae),
    }
}
