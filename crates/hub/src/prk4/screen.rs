//! What the PRK-4 profile shows on the 128x64 OLED (H12): home screen, page pop-up, a touched
//! control, a short message. Pure text decisions plus one renderer, so tests check the words.

use avocado_display::canvas::{Canvas, Ink};

use super::mapping::{PAGES, VOICES};

/// PRK-4 voice names, V1..V4.
pub const VOICE_NAMES: [&str; VOICES] = ["KICK", "TOM", "SNARE", "HAT"];

/// One OLED picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Screen {
    /// A centred message, e.g. `V2 MUTE ON`.
    Message(String),
    /// A touched or moved control: `V1 KICK`, the parameter name, its value, a takeover arrow.
    Control { title: String, param: String, value: String, hint: Option<bool> },
    /// The page pop-up, e.g. `PAGE 2/6`.
    Banner(String),
    /// `PRK-4`, `01 SOUND`, and an info line built only from what the Hub knows.
    Home { title: String, info: String },
}

impl Screen {
    /// The text lines, top to bottom.
    pub fn lines(&self) -> Vec<String> {
        match self {
            Self::Message(text) | Self::Banner(text) => vec![text.clone()],
            Self::Control { title, param, value, .. } => vec![title.clone(), param.clone(), value.clone()],
            Self::Home { title, info } => vec!["PRK-4".to_owned(), title.clone(), info.clone()],
        }
    }

    /// Draws the screen.
    pub fn draw(&self, canvas: &mut Canvas<'_>) {
        match self {
            Self::Message(text) => {
                // Scale 2 fits 10 characters across the 128 px OLED.
                let scale = if text.chars().count() <= 10 { 2 } else { 1 };
                canvas.text_centered(24, text, scale, Ink::On);
            }
            Self::Control { title, param, value, hint } => {
                canvas.text(0, 0, title, 1, Ink::On);
                canvas.text(0, 10, param, 1, Ink::On);
                canvas.text_centered(26, value, 2, Ink::On);
                if let Some(up) = hint {
                    draw_arrow(canvas, 64, 54, *up);
                }
            }
            Self::Banner(text) => canvas.text_centered(24, text, 2, Ink::On),
            Self::Home { title, info } => {
                canvas.text(0, 0, "PRK-4", 1, Ink::On);
                canvas.text_centered(22, title, 2, Ink::On);
                canvas.text_centered(48, info, 1, Ink::On);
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
