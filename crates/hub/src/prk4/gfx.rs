//! Small 1-bit drawing primitives for the PRK-4 OLED (H17): value and bipolar bars, a filter
//! icon, a page indicator, the voice mute/solo strip, the SEQ step grid and the startup logo.
//! Sizes follow the approved mock-up (bars 124x7 at x 2, bipolar centre mark at x 64).

use avocado_display::canvas::{Canvas, Ink};

use super::mapping::VOICES;
use super::seq::STEPS;

/// A full-width bar's left edge, width and height.
pub const BAR_X: i32 = 2;
/// See [`BAR_X`].
pub const BAR_W: i32 = 124;
/// See [`BAR_X`].
pub const BAR_H: i32 = 7;
/// A step grid cell's size and pitch.
pub const CELL: i32 = 6;
/// See [`CELL`].
pub const PITCH: i32 = 8;

/// PRK-4 filter types, as the VCF param's text names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    /// Low pass.
    Lp,
    /// Band pass.
    Bp,
    /// High pass.
    Hp,
}

impl FilterKind {
    /// The kind PRK-4's display text names (`LP`, `BP`, `HP`, any case, extra words ignored).
    pub fn from_text(text: &str) -> Option<Self> {
        let upper = text.to_ascii_uppercase();
        [("LP", Self::Lp), ("BP", Self::Bp), ("HP", Self::Hp)]
            .into_iter()
            .find(|(k, _)| upper.contains(k))
            .map(|(_, f)| f)
    }
}

/// Frame plus a left-anchored fill for `value` in 0..=1.
pub fn value_bar(c: &mut Canvas<'_>, y: i32, value: f32) {
    c.hbar(BAR_X, y, BAR_W, BAR_H, value);
}

/// Frame, a centre mark one pixel taller on each side, and a fill from the centre for `value`
/// in -1..=1.
pub fn bipolar_bar(c: &mut Canvas<'_>, y: i32, value: f32) {
    c.frame(BAR_X, y, BAR_W, BAR_H, Ink::On);
    let mid = BAR_X + BAR_W / 2;
    #[allow(clippy::cast_possible_truncation)]
    let w = (value.clamp(-1.0, 1.0) * (BAR_W / 2 - 1) as f32).round() as i32;
    c.fill(if w < 0 { mid + w } else { mid }, y + 1, w.abs(), BAR_H - 2, Ink::On);
    c.fill(mid, y - 1, 1, BAR_H + 2, Ink::On);
}

/// A 15x8 filter response icon at (x, y): flat then falling (LP), a hump (BP), rising then flat (HP).
pub fn filter_icon(c: &mut Canvas<'_>, x: i32, y: i32, kind: FilterKind) {
    let (top, bottom) = (y, y + 7);
    match kind {
        FilterKind::Lp => {
            c.hline(x, x + 8, top, Ink::On);
            c.line(x + 8, top, x + 14, bottom, Ink::On);
        }
        FilterKind::Bp => {
            c.line(x, bottom, x + 5, top, Ink::On);
            c.hline(x + 5, x + 9, top, Ink::On);
            c.line(x + 9, top, x + 14, bottom, Ink::On);
        }
        FilterKind::Hp => {
            c.line(x, bottom, x + 6, top, Ink::On);
            c.hline(x + 6, x + 14, top, Ink::On);
        }
    }
}

/// `count` 4x4 page squares centred on the screen at row `y`, the current one filled.
pub fn page_indicator(c: &mut Canvas<'_>, y: i32, count: usize, current: usize) {
    let n = i32::try_from(count).unwrap_or(0);
    let left = (c.width() - (n * 7 - 3)) / 2;
    for k in 0..count {
        let x = left + i32::try_from(k).unwrap_or(0) * 7;
        if k == current {
            c.fill(x, y, 4, 4, Ink::On);
        } else {
            c.frame(x, y, 4, 4, Ink::On);
        }
    }
}

/// Four 12x7 voice boxes from (x, y): filled while playing, outlined when muted, the solo voice
/// underlined.
pub fn voice_strip(c: &mut Canvas<'_>, x: i32, y: i32, muted: [bool; VOICES], solo: Option<usize>) {
    for (v, m) in muted.iter().enumerate() {
        let bx = x + i32::try_from(v).unwrap_or(0) * 16;
        if *m {
            c.frame(bx, y, 12, 7, Ink::On);
        } else {
            c.fill(bx, y, 12, 7, Ink::On);
        }
        if solo == Some(v) {
            c.hline(bx, bx + 11, y + 9, Ink::On);
        }
    }
}

/// The 16-step grid from (x, y), one row: trigs filled, empty steps outlined, held steps boxed
/// one pixel out, the playhead underlined.
pub fn step_grid(c: &mut Canvas<'_>, x: i32, y: i32, trigs: [bool; STEPS], playhead: Option<usize>, held: &[usize]) {
    for (k, on) in trigs.iter().enumerate() {
        let cx = x + i32::try_from(k).unwrap_or(0) * PITCH;
        if *on {
            c.fill(cx, y, CELL, CELL, Ink::On);
        } else {
            c.frame(cx, y, CELL, CELL, Ink::On);
        }
        if held.contains(&k) {
            c.frame(cx - 1, y - 1, CELL + 2, CELL + 2, Ink::On);
        }
        if playhead == Some(k) {
            c.hline(cx, cx + CELL - 1, y + CELL + 2, Ink::On);
        }
    }
}

/// The startup logo: `PRK-4` large in a frame, four voice ticks under it.
pub fn logo(c: &mut Canvas<'_>) {
    c.frame(14, 8, 100, 34, Ink::On);
    c.text_centered(14, "PRK-4", 3, Ink::On);
    for v in 0..4 {
        c.fill(40 + v * 13, 46, 9, 3, Ink::On);
    }
}
