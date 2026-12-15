//! Diff-only LED renderer.

use avocado_hal::{ControlId, Rgb};
use xl_control_hub::leds::LedRenderer;

const A: ControlId = ControlId::Encoder { row: 0, col: 0 };
const B: ControlId = ControlId::Button { row: 0, col: 0 };

#[test]
fn first_render_sends_all_then_only_changes() {
    let mut leds = LedRenderer::default();
    assert_eq!(leds.diff(&[A, B], &[(A, Rgb::RED)]), vec![(A, Rgb::RED), (B, Rgb::OFF)]);
    assert!(leds.diff(&[A, B], &[(A, Rgb::RED)]).is_empty());
    assert_eq!(leds.diff(&[A, B], &[(B, Rgb::GREEN)]), vec![(A, Rgb::OFF), (B, Rgb::GREEN)]);
}

#[test]
fn reset_resends_everything() {
    let mut leds = LedRenderer::default();
    leds.diff(&[A], &[]);
    leds.reset();
    assert_eq!(leds.diff(&[A], &[]), vec![(A, Rgb::OFF)]);
}
