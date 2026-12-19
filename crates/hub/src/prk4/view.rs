//! Pure description of what each control does on each PRK-4 page, for the menu bar window's
//! controller view. Built from the same mapping functions the profile uses, so the window cannot
//! drift from the controller. No I/O.

use avocado_hal::{ControlId, Rgb};

use super::macros;
use super::mapping::{
    self, LFO_COLOUR, MASTER, MASTER_COLOUR, MOD, MasterButton, PAGES, PERFORM, RouteControl, SEQ, VOICE_COLOURS,
    VOICES, VoiceButton,
};
use super::perform::{self, FaderControl, PerformControl};
use super::routes::DESTS;
use super::seq;

/// Encoder rows, button rows and columns of the Launch Control XL 3.
pub const ENCODER_ROWS: u8 = 3;
/// See [`ENCODER_ROWS`].
pub const BUTTON_ROWS: u8 = 2;
/// See [`ENCODER_ROWS`].
pub const COLUMNS: u8 = 8;

/// SEQ page colour (the menu colour in MIDI_CHART.md).
pub const SEQ_COLOUR: Rgb = Rgb(0x5f, 0xd3, 0x8a);

/// What one control does: a short label and the colour it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlView {
    /// Upper-case label, e.g. `TUNE`, `ALGO ▸`, `STEP 9`.
    pub label: String,
    /// Voice colour, or the page's global colour.
    pub colour: Rgb,
}

/// What `id` does on `page` (with SHIFT held or not); `None` if it does nothing there.
pub fn control(page: usize, id: ControlId, shift: bool) -> Option<ControlView> {
    let colour = colour(page, id);
    let label = match page {
        SEQ => seq_label(id, shift),
        PERFORM => perform_label(id, shift),
        _ => None,
    }
    .or_else(|| voice_button_label(page, id, shift))
    .or_else(|| route_label(page, id))
    .or_else(|| master_button_label(page, id))
    .or_else(|| mapping::target(page, id, shift).map(|t| target_label(&t)))?;
    Some(ControlView { label, colour })
}

/// Every encoder, fader and grid button of `page`, keyed like the window's LED map.
pub fn page_controls(page: usize, shift: bool) -> Vec<(ControlId, ControlView)> {
    controls().filter_map(|id| control(page, id, shift).map(|v| (id, v))).collect()
}

/// Page names in order.
pub fn page_names() -> &'static [&'static str] {
    &PAGES
}

fn controls() -> impl Iterator<Item = ControlId> {
    let encoders = (0..ENCODER_ROWS).flat_map(|row| (0..COLUMNS).map(move |col| ControlId::Encoder { row, col }));
    let buttons = (0..BUTTON_ROWS).flat_map(|row| (0..COLUMNS).map(move |col| ControlId::Button { row, col }));
    encoders.chain((0..COLUMNS).map(ControlId::Fader)).chain(buttons)
}

fn colour(page: usize, id: ControlId) -> Rgb {
    match page {
        MASTER => mapping::target(page, id, false)
            .and_then(|t| mapping::voice_of_param(t.param()))
            .map_or(MASTER_COLOUR, |v| VOICE_COLOURS[v]),
        SEQ if !matches!(id, ControlId::Fader(_)) => SEQ_COLOUR,
        MOD if matches!(id, ControlId::Fader(_) | ControlId::Button { row: 1, col: 0..=2 }) => LFO_COLOUR,
        _ => mapping::voice_of(id).filter(|v| *v < VOICES).map_or(Rgb::WHITE, |v| VOICE_COLOURS[v]),
    }
}

/// A parameter: `ALGO ▸` / `◂ ALGO` for stepped lists, the plain name otherwise.
fn target_label(target: &mapping::Target) -> String {
    let name = mapping::label(target.param());
    match target {
        mapping::Target::Step(param, dir) if !mapping::is_switch(param) && !param.starts_with("filter") => {
            if *dir < 0 {
                format!("◂ {name}")
            } else {
                format!("{name} ▸")
            }
        }
        _ => name.to_owned(),
    }
}

fn voice_button_label(page: usize, id: ControlId, shift: bool) -> Option<String> {
    let (_, button) = mapping::voice_button(page, id, shift)?;
    Some(
        match button {
            VoiceButton::Mute => "MUTE",
            VoiceButton::Trig => "TRIG",
            VoiceButton::Solo => "SOLO",
            VoiceButton::MuteAll => "MUTE ALL",
            VoiceButton::SoloClear => "SOLO CLEAR",
        }
        .to_owned(),
    )
}

fn route_label(page: usize, id: ControlId) -> Option<String> {
    let (_, control) = mapping::route_control(page, id)?;
    Some(
        match (control, id) {
            (RouteControl::Dest, ControlId::Button { .. }) => "LFO DEST OFF",
            (RouteControl::Dest, _) => "LFO DEST",
            (RouteControl::Depth, _) => "LFO DEPTH",
        }
        .to_owned(),
    )
}

fn master_button_label(page: usize, id: ControlId) -> Option<String> {
    Some(
        match mapping::master_button(page, id)? {
            MasterButton::MuteAll => "MUTE ALL",
            MasterButton::UnmuteAll => "UNMUTE",
        }
        .to_owned(),
    )
}

fn seq_label(id: ControlId, shift: bool) -> Option<String> {
    match id {
        ControlId::Button { row, col } => {
            let step = usize::from(row) * usize::from(COLUMNS) + usize::from(col) + 1;
            Some(if shift { format!("ACCENT {step}") } else { format!("STEP {step}") })
        }
        ControlId::Encoder { row: 0, col } => DESTS.get(usize::from(col)).map(|d| mapping::label(d).to_owned()),
        ControlId::Encoder { row: 1, col } => seq::SETTINGS.get(usize::from(col)).map(|s| s.name().to_owned()),
        _ => None,
    }
}

fn perform_label(id: ControlId, shift: bool) -> Option<String> {
    match perform::fader(id, shift) {
        Some(FaderControl::Macro(m)) => return Some(format!("M{} {}", m + 1, macros::NAMES[m])),
        Some(FaderControl::Scene) => return Some("M8 SCENE MORPH".into()),
        None => {}
    }
    let (_, control) = perform::control(id, shift)?;
    Some(match control {
        PerformControl::Offset(param) => format!("{} OFS", mapping::label(DESTS[param])),
        PerformControl::Reset => "RESET".into(),
        PerformControl::ResetAll => "RESET ALL".into(),
        PerformControl::HoldFx => "HOLD FX".into(),
    })
}
