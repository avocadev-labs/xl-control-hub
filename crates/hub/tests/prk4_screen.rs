//! PRK-4 OLED (H12): home screen, page pop-up, touch info held 1.5 s after release.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use avocado_hal::{ControlId, InputEvent};
use serde_json::json;
use xl_control_hub::Profile;
use xl_control_hub::config::{OLED_OVERLAY_HOLD, PAGE_BANNER_HOLD, TOUCH_STALE};
use xl_control_hub::prk4::screen::{self, Screen};
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn linked_profile() -> (Prk4Profile, SharedBridge, std::time::Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "tune_1", "name": "Tune", "value": 0.5, "text": "0.50", "steps": null},
    ]}));
    let now = std::time::Instant::now();
    profile.tick(now);
    (profile, bridge, now)
}

#[test]
fn text_helpers() {
    assert_eq!(screen::page_banner(1), "PAGE 2/7");
    assert_eq!(screen::page_title(0), "01 SOUND");
    assert_eq!(screen::voice_title(3), "V4 HAT");
    assert_eq!(screen::home_info(false, None), "NO LINK");
    assert_eq!(screen::home_info(true, None), "");
    assert_eq!(screen::home_info(true, Some([false, true, false, false])), "V1  --  V3  V4");
}

#[test]
fn banner_then_home_without_invented_values() {
    let (mut profile, _bridge, now) = linked_profile();
    assert_eq!(profile.screen(0), Screen::Banner { text: "PAGE 1/7".into(), page: 0 });
    let later = now + PAGE_BANNER_HOLD;
    profile.tick(later);
    assert_eq!(profile.screen(0).lines(), vec!["PRK-4", "01 SOUND", ""]);
    profile.enter(1);
    assert_eq!(profile.screen(1), Screen::Banner { text: "PAGE 2/7".into(), page: 1 });
}

#[test]
fn touch_shows_voice_param_value_until_hold_after_release() {
    let (mut profile, _bridge, now) = linked_profile();
    let knob = ControlId::Encoder { row: 0, col: 0 };
    profile.handle(0, &InputEvent::Touched { id: knob, on: true });
    assert_eq!(profile.screen(0).lines(), vec!["V1 KICK", "TUNE", "0.50"]);
    let t = now + Duration::from_secs(5);
    profile.tick(t);
    assert_eq!(profile.screen(0).lines()[0], "V1 KICK", "held while touched");
    profile.handle(0, &InputEvent::Touched { id: knob, on: false });
    profile.tick(t + OLED_OVERLAY_HOLD - Duration::from_millis(1));
    assert_eq!(profile.screen(0).lines()[0], "V1 KICK");
    profile.tick(t + OLED_OVERLAY_HOLD);
    assert!(matches!(profile.screen(0), Screen::Home { .. }));
}

#[test]
fn lost_touch_off_expires_and_page_enter_clears_touch() {
    let (mut profile, _bridge, now) = linked_profile();
    let knob = ControlId::Encoder { row: 0, col: 0 };
    profile.handle(0, &InputEvent::Touched { id: knob, on: true });
    profile.tick(now + TOUCH_STALE - Duration::from_millis(1));
    assert_eq!(profile.screen(0).lines()[0], "V1 KICK", "still held before the cap");
    profile.tick(now + TOUCH_STALE);
    assert!(matches!(profile.screen(0), Screen::Home { .. }), "expired without touch-off");

    profile.handle(0, &InputEvent::Touched { id: knob, on: true });
    profile.enter(1);
    profile.handle(1, &InputEvent::Touched { id: ControlId::Encoder { row: 0, col: 1 }, on: false });
    profile.handle(0, &InputEvent::Touched { id: knob, on: true });
    profile.enter(0);
    profile.handle(0, &InputEvent::Relative { id: knob, delta: 1 });
    let t = now + TOUCH_STALE;
    profile.tick(t + OLED_OVERLAY_HOLD);
    assert!(matches!(profile.screen(0), Screen::Home { .. }), "page enter cleared the stuck touch");
}
