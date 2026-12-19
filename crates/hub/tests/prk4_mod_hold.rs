//! PRK-4 MOD hold gesture (H13): Solo/Arm held picks a voice's LFO destination by touch, sets depth
//! by turn, SHIFT + touch removes; against a fake bridge.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::json;
use xl_control_hub::Profile;
use xl_control_hub::prk4::mapping::{SOUND, VOICE_COLOURS};
use xl_control_hub::prk4::mod_hold::{Step, dest_of, touch, turn};
use xl_control_hub::prk4::routes::Route;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

const SOLO: ControlId = ControlId::Nav(Nav::FunctionA);
const SHIFT: ControlId = ControlId::Nav(Nav::Shift);
/// SOUND: V2 DECAY (row 1 B) and V2 CUTOFF (row 3 A).
const DECAY_2: ControlId = ControlId::Encoder { row: 0, col: 3 };
const CUT_2: ControlId = ControlId::Encoder { row: 2, col: 2 };

fn touched(id: ControlId) -> InputEvent {
    InputEvent::Touched { id, on: true }
}

fn turned(id: ControlId, delta: i16) -> InputEvent {
    InputEvent::Relative { id, delta }
}

/// A profile with params and routes known: V2 routed to CUT at depth 5 (0.6).
fn profile() -> (Prk4Profile, SharedBridge) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let off = json!({"dest": null, "depth": 0});
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "decay_2", "name": "Decay", "value": 0.5, "text": "50", "steps": null},
        {"id": "cut_2", "name": "Cut", "value": 0.5, "text": "50", "steps": null},
    ]}));
    bridge.borrow_mut().push(json!({"type": "routes", "routes": [off, {"dest": "cut", "depth": 5}, off, off]}));
    profile.tick(Instant::now());
    (profile, bridge)
}

fn lines(profile: &Prk4Profile) -> Vec<String> {
    profile.screen(SOUND).lines()
}

#[test]
fn pure_gesture_rules() {
    assert_eq!(dest_of("decay_2"), Some((1, 1)));
    assert_eq!(dest_of("algo_1"), None);
    assert_eq!(dest_of("lfo_rate"), None);
    let free = Route::default();
    let cut = Route { dest: Some(4), depth: 5 };
    assert_eq!(touch(free, 1, false), Step::Set(Route { dest: Some(1), depth: 0 }));
    assert_eq!(touch(cut, 4, false), Step::Show);
    assert_eq!(touch(cut, 1, false), Step::Warn);
    assert_eq!(touch(cut, 4, true), Step::Set(Route { dest: None, depth: 5 }));
    assert_eq!(touch(cut, 1, true), Step::NotOn);
    assert_eq!(turn(cut, 4, 1, false), Step::Set(Route { dest: Some(4), depth: 6 }));
    assert_eq!(turn(cut, 1, 1, false), Step::Warn);
    assert_eq!(turn(cut, 1, 1, true), Step::Set(Route { dest: Some(1), depth: 5 }));
}

#[test]
fn hold_highlights_the_destination_and_shows_the_route() {
    let (mut profile, bridge) = profile();
    profile.handle(SOUND, &InputEvent::Pressed(SOLO));
    assert_eq!(lines(&profile)[0], "MOD");
    let leds = profile.leds(SOUND);
    assert!(leds.contains(&(CUT_2, VOICE_COLOURS[1])), "V2 LFO on CUT: lit");
    assert!(leds.contains(&(DECAY_2, VOICE_COLOURS[1].scaled(0.2))), "other destination: dim");
    profile.handle(SOUND, &touched(CUT_2));
    assert_eq!(lines(&profile), ["V2 TOM", "LFO > CUT", "DEPTH 60%"]);
    profile.handle(SOUND, &turned(CUT_2, 3));
    assert_eq!(lines(&profile)[2], "DEPTH 70%");
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(sent, [json!({"type": "route", "voice": 2, "dest": "cut", "depth": 6})]);
    assert!(bridge.borrow_mut().take_sets().is_empty(), "the turn edits no param");
}

#[test]
fn replacing_a_destination_warns_first_then_the_turn_confirms() {
    let (mut profile, bridge) = profile();
    profile.handle(SOUND, &InputEvent::Pressed(SOLO));
    profile.handle(SOUND, &touched(DECAY_2));
    assert_eq!(lines(&profile), ["V2 TOM LFO > CUT", "REPLACE DECAY?", "TURN=YES"]);
    assert!(bridge.borrow_mut().take_requests().is_empty());
    profile.handle(SOUND, &turned(DECAY_2, 1));
    assert_eq!(lines(&profile), ["V2 TOM", "LFO > DECAY", "DEPTH 60%"]);
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(sent, [json!({"type": "route", "voice": 2, "dest": "decay", "depth": 5})]);
}

#[test]
fn shift_touch_removes_and_release_returns_to_editing() {
    let (mut profile, bridge) = profile();
    profile.handle(SOUND, &InputEvent::Pressed(SOLO));
    profile.handle(SOUND, &InputEvent::Pressed(SHIFT));
    profile.handle(SOUND, &touched(CUT_2));
    assert_eq!(lines(&profile)[2], "NO LFO");
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(sent, [json!({"type": "route", "voice": 2, "dest": null, "depth": 5})]);
    profile.handle(SOUND, &InputEvent::Released(SHIFT));
    profile.handle(SOUND, &InputEvent::Released(SOLO));
    profile.handle(SOUND, &turned(DECAY_2, 1));
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1, "normal editing again");
}

#[test]
fn shift_solo_does_not_start_mod() {
    let (mut profile, bridge) = profile();
    profile.handle(SOUND, &InputEvent::Pressed(SHIFT));
    profile.handle(SOUND, &InputEvent::Pressed(SOLO));
    profile.handle(SOUND, &InputEvent::Released(SHIFT));
    profile.handle(SOUND, &turned(DECAY_2, 1));
    assert!(bridge.borrow_mut().take_requests().is_empty());
}
