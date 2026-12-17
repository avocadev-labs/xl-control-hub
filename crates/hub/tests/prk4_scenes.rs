//! M8 SCENE MORPH (H15b): capture on Play, morph on fader 8, clear on SHIFT + Play, storage.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::prk4::macros::Bank;
use xl_control_hub::prk4::mapping::PERFORM;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

const V1_CUT: ControlId = ControlId::Encoder { row: 0, col: 0 };

fn fader(col: u8, value: f32) -> InputEvent {
    InputEvent::Absolute { id: ControlId::Fader(col), value, raw: 0 }
}

fn nudge(delta: i16) -> InputEvent {
    InputEvent::Relative { id: V1_CUT, delta }
}

fn known() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let now = Instant::now();
    profile.tick(now);
    profile.enter(PERFORM);
    bridge.borrow_mut().push(json!({"type": "offsets", "values": vec![vec![0.0; 8]; 4]}));
    profile.tick(now);
    (profile, bridge, now)
}

fn cut(units: f64) -> Value {
    json!({"type": "offset", "voice": 1, "param": "cut", "value": units / 256.0})
}

fn play(profile: &mut Prk4Profile) {
    profile.handle(PERFORM, &InputEvent::Pressed(ControlId::Nav(Nav::Play)));
}

/// Scene A = V1 cutoff +16 (fader 8 low), scene B = +32 (fader 8 high); fader 8 left at the top.
fn two_scenes(profile: &mut Prk4Profile, bridge: &SharedBridge) {
    profile.handle(PERFORM, &nudge(8));
    play(profile);
    profile.handle(PERFORM, &fader(7, 0.0));
    profile.handle(PERFORM, &fader(7, 1.0));
    profile.handle(PERFORM, &nudge(8));
    bridge.borrow_mut().take_requests();
    play(profile);
    assert!(bridge.borrow_mut().take_requests().is_empty(), "capturing must not move the sound");
}

#[test]
fn fader_8_morphs_between_captured_scenes() {
    let (mut profile, bridge, _) = known();
    two_scenes(&mut profile, &bridge);
    profile.handle(PERFORM, &fader(7, 0.0));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![cut(16.0)]);
    profile.handle(PERFORM, &fader(7, 0.5));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![cut(24.0)]);
    assert_eq!(profile.screen(PERFORM).lines(), vec!["SCENE A>B", "A SET  B SET", "50%"]);
}

#[test]
fn one_scene_alone_changes_nothing() {
    let (mut profile, bridge, _) = known();
    profile.handle(PERFORM, &nudge(8));
    play(&mut profile);
    bridge.borrow_mut().take_requests();
    profile.handle(PERFORM, &fader(7, 0.0));
    profile.handle(PERFORM, &fader(7, 1.0));
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn shift_play_clears_both_scenes() {
    let (mut profile, bridge, _) = known();
    two_scenes(&mut profile, &bridge);
    profile.handle(PERFORM, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    play(&mut profile);
    profile.handle(PERFORM, &InputEvent::Released(ControlId::Nav(Nav::Shift)));
    // The morph part (+16 at the top) goes; the manual +16 stays.
    assert_eq!(bridge.borrow_mut().take_requests(), vec![cut(16.0)]);
    profile.handle(PERFORM, &fader(7, 0.0));
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn preset_change_returns_scene_morph_to_neutral() {
    let (mut profile, bridge, now) = known();
    two_scenes(&mut profile, &bridge);
    bridge.borrow_mut().push(json!({"type": "preset"}));
    profile.tick(now);
    assert_eq!(bridge.borrow_mut().take_requests(), vec![cut(0.0)]);
    // Fader 8 must catch at 0 again.
    profile.handle(PERFORM, &fader(7, 0.6));
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn reconnect_forgets_the_morph_and_sends_nothing() {
    let (mut profile, bridge, now) = known();
    two_scenes(&mut profile, &bridge);
    bridge.borrow_mut().reconnected();
    profile.tick(now);
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn scenes_round_trip_and_old_files_load() {
    let mut bank = Bank::default();
    let mut a = [[0_i16; 8]; 4];
    a[2][4] = -256;
    bank.scenes[0] = Some(a);
    let json = bank.to_json();
    assert_eq!(json["version"], 2);
    assert_eq!(Bank::from_json(&json), Ok(bank));
    let mut old = Bank::default().to_json();
    old.as_object_mut().map(|o| (o.remove("version"), o.remove("scenes")));
    assert_eq!(Bank::from_json(&old), Ok(Bank::default()));
    let mut bad = Bank::default().to_json();
    bad["scenes"] = json!([vec![vec![300; 8]; 4], Value::Null]);
    assert!(Bank::from_json(&bad).is_err());
    assert_eq!(Bank::default().scene_part(256, None)[0][0], 0);
}

#[test]
fn capture_at_half_keeps_the_sound_and_the_ends_give_a_and_b() {
    let (mut profile, bridge, _) = known();
    profile.handle(PERFORM, &nudge(8));
    play(&mut profile);
    profile.handle(PERFORM, &fader(7, 0.0));
    profile.handle(PERFORM, &fader(7, 0.5));
    profile.handle(PERFORM, &nudge(8));
    bridge.borrow_mut().take_requests();
    play(&mut profile);
    assert!(bridge.borrow_mut().take_requests().is_empty(), "capturing at 50% must not move the sound");
    // B was captured at 50%: from there to the top the morph holds B.
    profile.handle(PERFORM, &fader(7, 1.0));
    assert!(bridge.borrow_mut().take_requests().is_empty());
    profile.handle(PERFORM, &fader(7, 0.0));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![cut(16.0)]);
    // Having reached an end, the morph is a straight line from A to B again.
    profile.handle(PERFORM, &fader(7, 0.25));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![cut(20.0)]);
    profile.handle(PERFORM, &fader(7, 1.0));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![cut(32.0)]);
}

#[test]
fn capture_while_saturated_keeps_the_sound_and_the_bottom_gives_a() {
    let (mut profile, bridge, _) = known();
    // A = V1 cutoff -256.
    profile.handle(PERFORM, &nudge(-128));
    play(&mut profile);
    profile.handle(PERFORM, &fader(7, 0.0));
    // M1 GLOBAL FILTER full (+128 cutoff) and manual +256: the total saturates at +256.
    profile.handle(PERFORM, &fader(0, 0.0));
    profile.handle(PERFORM, &fader(0, 1.0));
    profile.handle(PERFORM, &nudge(256));
    profile.handle(PERFORM, &fader(7, 1.0));
    let held = bridge.borrow_mut().take_requests();
    assert!(held.contains(&cut(256.0)));
    play(&mut profile);
    assert!(bridge.borrow_mut().take_requests().is_empty(), "capturing must not move the sound");
    // The bottom is scene A for every voice: V1 at -256, V2-V4 without M1's +128.
    profile.handle(PERFORM, &fader(7, 0.0));
    let at_a: Vec<Value> = (1..=4)
        .map(|voice| json!({"type": "offset", "voice": voice, "param": "cut", "value": if voice == 1 { -1.0 } else { 0.0 }}))
        .collect();
    assert_eq!(bridge.borrow_mut().take_requests(), at_a);
}
