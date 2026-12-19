//! PRK-4 ENGINE page (E3): mapping, ALGO/MODE within three positions, names from `labels`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::prk4::mapping::{
    ENGINE, MIXER, PAGES, SOUND, Target, VoiceButton, step_param, target, voice_button,
};
use xl_control_hub::prk4::screen::Screen;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn enc(row: u8, col: u8) -> ControlId {
    ControlId::Encoder { row, col }
}

fn btn(row: u8, col: u8) -> ControlId {
    ControlId::Button { row, col }
}

fn knob(id: &str) -> Option<Target> {
    Some(Target::Knob(id.into()))
}

#[test]
fn engine_is_page_two_of_seven() {
    assert_eq!(PAGES, ["SOUND", "ENGINE", "MIXER", "MOD", "SEQ", "PERFORM", "MASTER FX"]);
    assert_eq!((SOUND, ENGINE, MIXER), (0, 1, 2));
}

#[test]
fn engine_columns_map_to_voice_params() {
    let rows = [("p1", "p2"), ("e", "f"), ("g", "h")];
    for (row, (a, b)) in rows.iter().enumerate() {
        let row = u8::try_from(row).unwrap();
        assert_eq!(target(ENGINE, enc(row, 0), false), knob(&format!("{a}_1")));
        assert_eq!(target(ENGINE, enc(row, 7), false), knob(&format!("{b}_4")));
    }
    assert_eq!(target(ENGINE, ControlId::Fader(2), false), knob("crush_2"));
    assert_eq!(target(ENGINE, ControlId::Fader(3), false), knob("ring_2"));
    assert_eq!(target(ENGINE, btn(0, 4), false), Some(Target::Step("algo_3".into(), 1)));
    assert_eq!(target(ENGINE, btn(0, 5), true), Some(Target::Step("mode_3".into(), -1)));
    assert_eq!(target(ENGINE, btn(1, 0), false), None);
    assert_eq!(voice_button(ENGINE, btn(1, 0), false), Some((0, VoiceButton::Trig)));
    assert_eq!(voice_button(ENGINE, btn(1, 1), false), Some((0, VoiceButton::Mute)));
    assert_eq!(voice_button(ENGINE, btn(1, 3), true), Some((1, VoiceButton::Solo)));
}

#[test]
fn algo_and_mode_skip_the_fourth_position() {
    let third = 2.0 / 3.0;
    assert!((step_param("algo_1", third, 3, 1) - 0.0).abs() < 1e-9, "3rd wraps to 1st");
    assert!((step_param("mode_2", 0.0, 3, -1) - third).abs() < 1e-9, "1st back to 3rd");
    assert!((step_param("algo_1", 1.0, 3, 1) - 0.0).abs() < 1e-9, "a 4th set elsewhere moves on as 3rd");
    assert!((step_param("filter_1", 0.5, 2, 1) - 1.0).abs() < 1e-9, "other switches unchanged");
}

pub fn profile_with(params: &[(&str, f64, Option<u64>)]) -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let list: Vec<Value> =
        params.iter().map(|(id, value, steps)| json!({"id": id, "value": value, "steps": steps})).collect();
    bridge.borrow_mut().push(json!({"type": "params", "params": list}));
    let now = Instant::now();
    profile.tick(now);
    profile.enter(ENGINE);
    (profile, bridge, now)
}

fn names(first: &str) -> Value {
    json!([{"long": first, "short": first}, {"long": "P.ENV", "short": "PENV"}, null, null, null, null])
}

fn control_param(profile: &Prk4Profile) -> String {
    match profile.screen(ENGINE) {
        Screen::Control { param, .. } => param,
        other => panic!("not a control screen: {other:?}"),
    }
}

#[test]
fn names_come_from_labels_and_null_is_dark() {
    let (mut profile, bridge, now) = profile_with(&[("p1_1", 0.5, None), ("e_1", 0.0, None), ("algo_1", 0.0, Some(3))]);
    profile.handle(ENGINE, &InputEvent::Touched { id: enc(0, 0), on: true });
    assert_eq!(control_param(&profile), "PARAM 1", "generic before labels");
    assert!(profile.leds(ENGINE).iter().any(|(c, _)| *c == enc(1, 0)), "E lit before labels");

    let voices: Vec<Value> = (0..4).map(|_| json!({"algo": 0, "mode": 0, "labels": names("FOLD")})).collect();
    bridge.borrow_mut().push(json!({"type": "labels", "voices": voices}));
    profile.tick(now);
    assert_eq!(control_param(&profile), "FOLD");
    assert!(profile.leds(ENGINE).iter().all(|(c, _)| *c != enc(1, 0)), "null E is dark");
    profile.handle(ENGINE, &InputEvent::Relative { id: enc(1, 0), delta: 5 });
    assert!(bridge.borrow_mut().take_sets().is_empty(), "a dark control sends nothing");
}

#[test]
fn algo_button_steps_three_positions_on_engine() {
    let (mut profile, bridge, _) = profile_with(&[("algo_1", 2.0 / 3.0, Some(3))]);
    profile.handle(ENGINE, &InputEvent::Pressed(btn(0, 0)));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("algo_1".to_owned(), 0.0)]);
    profile.handle(ENGINE, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(ENGINE, &InputEvent::Pressed(btn(0, 0)));
    let sets = bridge.borrow_mut().take_sets();
    assert!((sets[0].1 - 2.0 / 3.0).abs() < 1e-9, "Shift goes back to the 3rd: {sets:?}");
}
