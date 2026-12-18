//! PRK-4 MOD page: LFO route mapping, DEST/DEPTH stepping, and route requests against a fake bridge.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::json;
use xl_control_hub::Profile;
use xl_control_hub::config::PRK4_MUTE_PENDING;
use xl_control_hub::prk4::mapping::{
    LFO_COLOUR, MOD, RouteControl, Target, VOICE_COLOURS, VoiceButton, route_control, target, voice_button,
};
use xl_control_hub::prk4::routes::{Route, parse};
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

fn turn(control: ControlId, delta: i16) -> InputEvent {
    InputEvent::Relative { id: control, delta }
}

const OFF: serde_json::Value = serde_json::Value::Null;

fn routes_event() -> serde_json::Value {
    let off = json!({"dest": OFF, "depth": 0});
    json!({"type": "routes", "routes": [off, {"dest": "cut", "depth": 3}, off, off]})
}

fn profile() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "lfo_rate", "name": "Rate", "value": 0.5, "text": "2.0 Hz", "steps": null},
        {"id": "lfo_on", "name": "LFO", "value": 0.0, "text": "Off", "steps": 1},
        {"id": "lfo_wave", "name": "Wave", "value": 0.0, "text": "SIN", "steps": 4},
    ]}));
    let now = Instant::now();
    profile.tick(now);
    (profile, bridge, now)
}

#[test]
fn mod_page_maps_routes_params_lfo_and_voice_buttons() {
    assert_eq!(route_control(MOD, enc(0, 2)), Some((1, RouteControl::Dest)));
    assert_eq!(route_control(MOD, enc(0, 7)), Some((3, RouteControl::Depth)));
    assert_eq!(route_control(MOD, btn(0, 4)), Some((2, RouteControl::Dest)));
    assert_eq!(route_control(MOD, btn(0, 5)), None, "row 1 B is MUTE");
    assert_eq!(route_control(0, enc(0, 0)), None);
    assert_eq!(target(MOD, enc(0, 0), false), None);
    assert_eq!(target(MOD, enc(1, 2), false), knob("p1_2"));
    assert_eq!(target(MOD, enc(1, 3), false), knob("p2_2"));
    assert_eq!(target(MOD, enc(2, 6), false), knob("cut_4"));
    assert_eq!(target(MOD, enc(2, 7), false), knob("decay_4"));
    assert_eq!(target(MOD, ControlId::Fader(0), false), knob("lfo_rate"));
    assert_eq!(target(MOD, ControlId::Fader(1), false), knob("lfo_level"));
    assert_eq!(target(MOD, ControlId::Fader(2), false), None);
    assert_eq!(target(MOD, btn(1, 0), false), Some(Target::Step("lfo_on".into(), 1)));
    assert_eq!(target(MOD, btn(1, 1), true), Some(Target::Step("lfo_sync".into(), 1)));
    assert_eq!(target(MOD, btn(1, 2), true), Some(Target::Step("lfo_wave".into(), -1)));
    assert_eq!(target(MOD, btn(1, 3), false), None);
    assert_eq!(voice_button(MOD, btn(0, 1), false), Some((0, VoiceButton::Mute)));
    assert_eq!(voice_button(MOD, btn(0, 1), true), Some((0, VoiceButton::Solo)));
    assert_eq!(voice_button(MOD, btn(1, 4), false), Some((0, VoiceButton::Trig)));
    assert_eq!(voice_button(MOD, btn(1, 7), true), Some((3, VoiceButton::Trig)));
    assert_eq!(voice_button(MOD, btn(1, 3), false), None);
}

#[test]
fn dest_clamps_on_the_encoder_and_wraps_on_buttons() {
    let off = Route::default();
    assert_eq!(off.step_dest(-1, false), off);
    assert_eq!(off.step_dest(1, false).dest, Some(0));
    assert_eq!(off.step_dest(-1, true).dest, Some(7), "◂ from off wraps to level");
    let level = Route { dest: Some(7), depth: 2 };
    assert_eq!(level.step_dest(1, false), level);
    assert_eq!(level.step_dest(1, true), Route { dest: None, depth: 2 });
    assert_eq!(off.step_depth(-1).depth, 0);
    assert_eq!(level.step_depth(9).depth, 7);
    assert_eq!(level.dest_label(), "LEVEL");
    assert_eq!(level.depth_label(), "0.3");
}

#[test]
fn routes_event_is_validated() {
    assert_eq!(parse(&routes_event()["routes"]).map(|r| r[1]), Some(Route { dest: Some(4), depth: 3 }));
    let four = |r: serde_json::Value| json!([r, r, r, r]);
    assert_eq!(parse(&four(json!({"dest": "nope", "depth": 0}))), None);
    assert_eq!(parse(&four(json!({"dest": null, "depth": 8}))), None);
    let off = json!({"dest": null, "depth": 0});
    assert_eq!(parse(&json!([off, off, off])), None);
}

#[test]
fn route_controls_are_dark_until_routes_arrive() {
    let (mut profile, bridge, now) = profile();
    profile.handle(MOD, &turn(enc(0, 0), 1));
    profile.handle(MOD, &InputEvent::Pressed(btn(0, 0)));
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert!(profile.leds(MOD).iter().all(|(c, _)| *c != enc(0, 0) && *c != btn(0, 0)));
    bridge.borrow_mut().push(routes_event());
    profile.tick(now);
    let leds = profile.leds(MOD);
    assert!(leds.contains(&(enc(0, 2), VOICE_COLOURS[1])), "V2 routed: full");
    assert!(leds.contains(&(enc(0, 0), VOICE_COLOURS[0].scaled(0.2))), "V1 off: dim");
    assert!(leds.contains(&(btn(1, 0), LFO_COLOUR.scaled(0.2))), "LFO off: dim");
    assert!(leds.contains(&(btn(1, 2), LFO_COLOUR)));
}

#[test]
fn turns_and_presses_send_route_requests() {
    let (mut profile, bridge, now) = profile();
    bridge.borrow_mut().push(routes_event());
    profile.tick(now);
    profile.handle(MOD, &turn(enc(0, 2), 3));
    profile.handle(MOD, &turn(enc(0, 3), -1));
    profile.handle(MOD, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(MOD, &InputEvent::Pressed(btn(0, 0)));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "route", "voice": 2, "dest": "level", "depth": 3}),
            json!({"type": "route", "voice": 2, "dest": "level", "depth": 2}),
            json!({"type": "route", "voice": 1, "dest": "level", "depth": 0}),
        ]
    );
}

#[test]
fn refused_or_unconfirmed_route_reverts() {
    let (mut profile, bridge, now) = profile();
    bridge.borrow_mut().push(routes_event());
    profile.tick(now);
    profile.handle(MOD, &InputEvent::Pressed(btn(0, 0)));
    let sent = bridge.borrow_mut().take_requests();
    assert!(profile.leds(MOD).contains(&(enc(0, 0), VOICE_COLOURS[0])), "shown at once");
    bridge.borrow_mut().push(json!({"type": "error", "message": "busy", "request": sent[0]}));
    profile.tick(now);
    assert!(profile.leds(MOD).contains(&(enc(0, 0), VOICE_COLOURS[0].scaled(0.2))), "busy: back to off");
    profile.handle(MOD, &InputEvent::Pressed(btn(0, 0)));
    profile.tick(now + PRK4_MUTE_PENDING);
    assert!(profile.leds(MOD).contains(&(enc(0, 0), VOICE_COLOURS[0].scaled(0.2))), "never confirmed: off");
}

#[test]
fn reconnect_forgets_routes() {
    let (mut profile, bridge, now) = profile();
    bridge.borrow_mut().push(routes_event());
    profile.tick(now);
    bridge.borrow_mut().reconnected();
    profile.tick(now);
    profile.handle(MOD, &turn(enc(0, 0), 1));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "dark after reconnect");
}

#[test]
fn lfo_buttons_step_global_params() {
    let (mut profile, bridge, _) = profile();
    profile.handle(MOD, &InputEvent::Pressed(btn(1, 0)));
    profile.handle(MOD, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(MOD, &InputEvent::Pressed(btn(1, 2)));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("lfo_on".to_owned(), 1.0), ("lfo_wave".to_owned(), 1.0)]);
}

fn v2_routes(dest: &str) -> serde_json::Value {
    let off = json!({"dest": OFF, "depth": 0});
    json!({"type": "routes", "routes": [off, {"dest": dest, "depth": 3}, off, off]})
}

#[test]
fn intermediate_echo_of_a_fast_dest_turn_does_not_flicker() {
    // #4: two DEST steps faster than PRK-4's echo; the echo of the first is still ours.
    let (mut profile, bridge, now) = profile();
    bridge.borrow_mut().push(routes_event());
    profile.tick(now);
    profile.handle(MOD, &turn(enc(0, 2), 1));
    profile.handle(MOD, &turn(enc(0, 2), 1));
    bridge.borrow_mut().take_requests();
    bridge.borrow_mut().push(v2_routes("drive"));
    profile.tick(now);
    profile.handle(MOD, &turn(enc(0, 3), -1));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "route", "voice": 2, "dest": "send", "depth": 2})],
        "shown DEST stays at SEND"
    );
    bridge.borrow_mut().push(v2_routes("tune"));
    profile.tick(now);
    profile.handle(MOD, &turn(enc(0, 3), 1));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "route", "voice": 2, "dest": "tune", "depth": 4})],
        "a value we never sent is still an outside change"
    );
}

#[test]
fn fast_dest_and_depth_turns_move_every_detent() {
    // #4: a delta of 2 is two steps, not one.
    let (mut profile, bridge, now) = profile();
    bridge.borrow_mut().push(routes_event());
    profile.tick(now);
    profile.handle(MOD, &turn(enc(0, 2), 2));
    profile.handle(MOD, &turn(enc(0, 3), -2));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "route", "voice": 2, "dest": "send", "depth": 3}),
            json!({"type": "route", "voice": 2, "dest": "send", "depth": 1}),
        ]
    );
}
