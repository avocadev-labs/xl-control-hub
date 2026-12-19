//! What the PRK-4 profile shows on the 128x64 OLED (H12): home screen, page pop-up, a touched
//! control, a short message. Pure text decisions plus one renderer, so tests check the words.
//! H17 adds graphics ([`Gauge`], [`Strip`], [`Grid`]); `draw(.., false)` is the text-only path.

use avocado_display::canvas::{Canvas, Ink};

use super::gfx::{self, FilterKind};
use super::mapping::{PAGES, VOICES};
use super::seq::STEPS;

/// PRK-4 voice names, V1..V4.
pub const VOICE_NAMES: [&str; VOICES] = ["KICK", "TOM", "SNARE", "HAT"];

/// One OLED picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    /// A centred message, e.g. `V2 MUTE ON`.
    Message(String),
    /// A touched or moved control: `V1 KICK`, the parameter name, its value, a takeover arrow.
    /// `gauge` is drawn under the value when graphics are on.
    Control { title: String, param: String, value: String, hint: Option<bool>, gauge: Option<Gauge> },
    /// The page pop-up, e.g. `PAGE 2/6`, with the page index for the indicator.
    Banner { text: String, page: usize },
    /// `PRK-4`, `01 SOUND`, and an info line built only from what the Hub knows; with graphics,
    /// the voice strip (voice pages), the step grid (SEQ), or the logo before the link is up.
    /// `tempo` is PRK-4's `status` line (`138 BPM >`, H18b) on the voice pages.
    Home { title: String, info: String, tempo: Option<String>, strip: Option<Strip>, grid: Option<Grid>, linked: bool },
}

/// The graphic under a control's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gauge {
    /// 0..=1 from the left.
    Bar(f32),
    /// -1..=1 from the centre (offsets, depths, CONTROL ALL deltas, scene A-B).
    Bipolar(f32),
    /// A filter type icon.
    Filter(FilterKind),
}

/// Home screen voice strip: mutes and the solo voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    /// Muted voices.
    pub muted: [bool; VOICES],
    /// The soloed voice, if any.
    pub solo: Option<usize>,
}

/// SEQ home grid: the selected voice's trigs, its playhead and the held steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Trig on per step.
    pub trigs: [bool; STEPS],
    /// Playing step, `None` while stopped.
    pub playhead: Option<usize>,
    /// Held step buttons.
    pub held: Vec<usize>,
}

impl Screen {
    /// The text lines, top to bottom.
    pub fn lines(&self) -> Vec<String> {
        match self {
            Self::Message(text) | Self::Banner { text, .. } => vec![text.clone()],
            Self::Control { title, param, value, .. } => vec![title.clone(), param.clone(), value.clone()],
            Self::Home { title, info, tempo, .. } => {
                vec!["PRK-4".to_owned(), title.clone(), tempo.clone().unwrap_or_else(|| info.clone())]
            }
        }
    }

    /// Draws the screen; `graphics` false draws only the text (the H12 picture).
    pub fn draw(&self, canvas: &mut Canvas<'_>, graphics: bool) {
        match self {
            Self::Message(text) => {
                // Scale 2 fits 10 characters across the 128 px OLED.
                let scale = if text.chars().count() <= 10 { 2 } else { 1 };
                canvas.text_centered(24, text, scale, Ink::On);
            }
            Self::Control { title, param, value, hint, gauge } => {
                canvas.text(0, 0, title, 1, Ink::On);
                canvas.text(0, 10, param, 1, Ink::On);
                let gauge = gauge.filter(|_| graphics);
                canvas.text_centered(if gauge.is_some() { 22 } else { 26 }, value, 2, Ink::On);
                match gauge {
                    Some(Gauge::Bar(v)) => gfx::value_bar(canvas, 44, v),
                    Some(Gauge::Bipolar(v)) => gfx::bipolar_bar(canvas, 44, v),
                    Some(Gauge::Filter(kind)) => gfx::filter_icon(canvas, 56, 42, kind),
                    None => {}
                }
                if let Some(up) = hint {
                    draw_arrow(canvas, 64, if gauge.is_some() { 58 } else { 54 }, *up);
                }
            }
            Self::Banner { text, page } => {
                canvas.text_centered(if graphics { 18 } else { 24 }, text, 2, Ink::On);
                if graphics {
                    gfx::page_indicator(canvas, 42, PAGES.len(), *page);
                }
            }
            Self::Home { title, info, tempo, strip, grid, linked } => {
                if graphics && !linked {
                    gfx::logo(canvas);
                    canvas.text_centered(54, info, 1, Ink::On);
                    return;
                }
                canvas.text(0, 0, "PRK-4", 1, Ink::On);
                let grid = grid.as_ref().filter(|_| graphics);
                let high = grid.is_some() || tempo.is_some();
                canvas.text_centered(if high { 12 } else { 22 }, title, 2, Ink::On);
                if let Some(tempo) = tempo {
                    canvas.text_centered(30, tempo, 1, Ink::On);
                }
                match (graphics, strip, grid) {
                    (true, _, Some(g)) => {
                        canvas.text_centered(30, info, 1, Ink::On);
                        gfx::step_grid(canvas, 1, 46, g.trigs, g.playhead, &g.held);
                    }
                    (true, Some(s), None) => gfx::voice_strip(canvas, 34, 44, s.muted, s.solo),
                    _ => canvas.text_centered(48, info, 1, Ink::On),
                }
            }
        }
    }
}

/// `PAGE n/6` for page index `page`.
pub fn page_banner(page: usize) -> String {
    format!("PAGE {}/{}", page + 1, PAGES.len())
}

/// `01 SOUND` for page index `page`.
pub fn page_title(page: usize) -> String {
    format!("{:02} {}", page + 1, PAGES.get(page).copied().unwrap_or("?"))
}

/// `V1 KICK` for voice index `voice`.
pub fn voice_title(voice: usize) -> String {
    format!("V{} {}", voice + 1, VOICE_NAMES.get(voice).copied().unwrap_or("?"))
}

/// The home info line: `NO LINK` before PRK-4 sent its params, otherwise the voices with muted
/// ones shown as `--` (empty while mutes are unknown).
pub fn home_info(linked: bool, muted: Option<[bool; VOICES]>) -> String {
    if !linked {
        return "NO LINK".to_owned();
    }
    let Some(muted) = muted else {
        return String::new();
    };
    (0..VOICES).map(|v| if muted[v] { "--".to_owned() } else { format!("V{}", v + 1) }).collect::<Vec<_>>().join("  ")
}

fn draw_arrow(canvas: &mut Canvas<'_>, cx: i32, cy: i32, up: bool) {
    for row in 0..5 {
        let y = if up { cy - 2 + row } else { cy + 2 - row };
        canvas.hline(cx - row, cx + row, y, Ink::On);
    }
}
