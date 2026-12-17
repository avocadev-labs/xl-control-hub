//! PRK-4 OLED graphics (H17): pixel checks of each primitive, no resend of an unchanged frame,
//! and the text-only fallback.

use std::time::{Duration, Instant};

use avocado_display::DisplayCommand;
use avocado_display::canvas::{Canvas, Ink};
use avocado_hal::Bitmap;
use xl_control_hub::config::OLED_TEXT_FALLBACK_LOST;
use xl_control_hub::oled::OledRenderer;
use xl_control_hub::prk4::gfx::{self, FilterKind};
use xl_control_hub::prk4::screen::{Gauge, Screen};

fn draw(f: impl FnOnce(&mut Canvas<'_>)) -> Bitmap {
    let mut bitmap = Bitmap::new(128, 64);
    f(&mut Canvas::new(&mut bitmap));
    bitmap
}

fn lit(b: &Bitmap) -> usize {
    (0..64).flat_map(|y| (0..128).map(move |x| (x, y))).filter(|&(x, y)| b.get(x, y)).count()
}

#[test]
fn value_bar_fills_from_the_left() {
    let b = draw(|c| gfx::value_bar(c, 10, 0.5));
    assert!(b.get(2, 10) && b.get(125, 16), "frame corners");
    assert!(b.get(3, 12) && b.get(63, 12), "filled half");
    assert!(!b.get(66, 12), "empty half");
    let empty = draw(|c| gfx::value_bar(c, 10, 0.0));
    assert!(!empty.get(3, 12));
}

#[test]
fn bipolar_bar_fills_from_the_centre_with_a_mark() {
    let b = draw(|c| gfx::bipolar_bar(c, 10, -0.5));
    assert!(b.get(64, 9) && b.get(64, 17), "centre mark sticks out above and below");
    assert!(b.get(40, 12) && !b.get(20, 12), "negative fill left of centre only part way");
    assert!(!b.get(80, 12), "nothing right of centre");
    let up = draw(|c| gfx::bipolar_bar(c, 10, 1.0));
    assert!(up.get(124, 12) && !up.get(40, 12));
}

#[test]
fn filter_icons_differ_by_slope() {
    let lp = draw(|c| gfx::filter_icon(c, 0, 0, FilterKind::Lp));
    let bp = draw(|c| gfx::filter_icon(c, 0, 0, FilterKind::Bp));
    let hp = draw(|c| gfx::filter_icon(c, 0, 0, FilterKind::Hp));
    assert!(lp.get(0, 0) && lp.get(14, 7) && !lp.get(0, 7), "LP: flat left, falls right");
    assert!(hp.get(0, 7) && hp.get(14, 0) && !hp.get(0, 0), "HP: rises left, flat right");
    assert!(bp.get(0, 7) && bp.get(7, 0) && bp.get(14, 7), "BP: hump");
    assert_eq!(FilterKind::from_text("hp 12"), Some(FilterKind::Hp));
    assert_eq!(FilterKind::from_text("RES"), None);
}

#[test]
fn page_indicator_fills_only_the_current_page() {
    let b = draw(|c| gfx::page_indicator(c, 40, 7, 2));
    // 7 squares of 4 px, 3 px apart: left edge (128 - 46) / 2 = 41.
    assert!(b.get(41, 40) && !b.get(42, 41), "page 1 outlined");
    assert!(b.get(56, 41) && b.get(57, 42), "page 3 filled");
    assert!(b.get(83, 40) && !b.get(84, 41), "page 7 outlined");
}

#[test]
fn voice_strip_and_step_grid() {
    let b = draw(|c| gfx::voice_strip(c, 0, 0, [false, true, false, false], Some(2)));
    assert!(b.get(5, 3), "V1 playing: filled");
    assert!(b.get(16, 0) && !b.get(21, 3), "V2 muted: outline");
    assert!(b.get(32, 9) && !b.get(0, 9), "V3 solo: underlined");
    let mut trigs = [false; 16];
    trigs[0] = true;
    let g = draw(|c| gfx::step_grid(c, 1, 10, trigs, Some(1), &[2]));
    assert!(g.get(3, 12), "trig filled");
    assert!(!g.get(11, 12) && g.get(9, 10), "empty step outlined");
    assert!(g.get(9, 18) && !g.get(1, 18), "playhead underlined");
    assert!(g.get(16, 9), "held step boxed");
}

#[test]
fn logo_draws_something_centred() {
    let b = draw(gfx::logo);
    assert!(lit(&b) > 100);
    assert!(b.get(14, 8) && b.get(113, 41));
}

#[test]
fn text_only_draw_ignores_the_gauge() {
    let control = |gauge| Screen::Control {
        title: "V1 KICK".into(),
        param: "TUNE".into(),
        value: "50%".into(),
        hint: None,
        gauge,
    };
    let text = draw(|c| control(None).draw(c, false));
    let fallback = draw(|c| control(Some(Gauge::Bar(0.5))).draw(c, false));
    let graphic = draw(|c| control(Some(Gauge::Bar(0.5))).draw(c, true));
    assert_eq!(text, fallback);
    assert!(graphic.get(3, 46), "bar under the value");
}

fn frames(commands: &[DisplayCommand]) -> usize {
    commands.iter().filter(|c| matches!(c, DisplayCommand::Frame(_))).count()
}

fn letter(b: &mut Bitmap, text: &str) {
    Canvas::new(b).text(0, 0, text, 1, Ink::On);
}

#[test]
fn unchanged_frame_is_not_resent() {
    let mut oled = OledRenderer::default();
    let _ = oled.connected();
    let t0 = Instant::now();
    let picture = |b: &mut Bitmap, _: bool| letter(b, "X");
    assert_eq!(frames(&oled.render(t0, picture)), 1);
    oled.on_frame_ack();
    assert_eq!(frames(&oled.render(t0 + Duration::from_millis(100), picture)), 0);
    let other = |b: &mut Bitmap, _: bool| letter(b, "Y");
    assert_eq!(frames(&oled.render(t0 + Duration::from_millis(200), other)), 1);
}

#[test]
fn lost_acks_fall_back_to_text_until_reconnect() {
    let mut oled = OledRenderer::default();
    let _ = oled.connected();
    assert!(oled.graphics());
    let mut now = Instant::now();
    let mut seen = Vec::new();
    for k in 0..=OLED_TEXT_FALLBACK_LOST + 1 {
        let _ = oled.render(now, |b, graphics| {
            seen.push(graphics);
            letter(b, &k.to_string());
        });
        now += Duration::from_millis(400);
    }
    assert!(!oled.graphics(), "no acks: text only");
    assert_eq!(seen.last(), Some(&false), "the text path is what gets drawn");
    let _ = oled.connected();
    assert!(oled.graphics(), "a reconnect tries graphics again");
}

fn same_pixels(a: &Bitmap, b: &Bitmap) -> bool {
    (0..64).all(|y| (0..128).all(|x| a.get(x, y) == b.get(x, y)))
}

fn text_only(f: impl FnOnce(&mut Canvas<'_>)) -> Bitmap {
    draw(f)
}

#[test]
fn text_mode_keeps_the_h12_layout_of_main() {
    use xl_control_hub::prk4::screen::{Grid, Strip};
    let on = Ink::On;
    let control = |hint, gauge| Screen::Control {
        title: "V1 KICK".into(),
        param: "TUNE".into(),
        value: "64".into(),
        hint,
        gauge,
    };
    let text = |s: &Screen| text_only(|c| s.draw(c, false));

    let expected = text_only(|c| {
        c.text(0, 0, "V1 KICK", 1, on);
        c.text(0, 10, "TUNE", 1, on);
        c.text_centered(26, "64", 2, on);
    });
    assert!(same_pixels(&text(&control(None, Some(Gauge::Bar(0.5)))), &expected), "Control: value y 26, no gauge");
    let with_arrow = text(&control(Some(true), Some(Gauge::Bar(0.5))));
    assert!((0..64).all(|y| (0..128).all(|x| expected.get(x, y) == with_arrow.get(x, y) || (52..58).contains(&y))));
    assert!(with_arrow.get(64, 52), "arrow tip at y 54 +-2");

    let banner = Screen::Banner { text: "PAGE 2/6".into(), page: 1 };
    assert!(
        same_pixels(&text(&banner), &text_only(|c| c.text_centered(24, "PAGE 2/6", 2, on))),
        "Banner y 24, no indicator"
    );

    let message = Screen::Message("V2 MUTE ON".into());
    assert!(same_pixels(&text(&message), &text_only(|c| c.text_centered(24, "V2 MUTE ON", 2, on))));

    let home_expected = text_only(|c| {
        c.text(0, 0, "PRK-4", 1, on);
        c.text_centered(22, "01 SOUND", 2, on);
        c.text_centered(48, "V1  V2", 1, on);
    });
    let strip = Some(Strip { muted: [false; 4], solo: None });
    let grid = Some(Grid { trigs: [true; 16], playhead: Some(3), held: vec![1] });
    for (strip, grid, linked) in
        [(None, None, true), (strip, None, true), (None, grid.clone(), true), (strip, grid, true), (None, None, false)]
    {
        let home = Screen::Home { title: "01 SOUND".into(), info: "V1  V2".into(), tempo: None, strip, grid, linked };
        assert!(same_pixels(&text(&home), &home_expected), "Home y 22/48; no logo, strip or grid");
    }
}
