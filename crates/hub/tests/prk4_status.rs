//! PRK-4 link additions on the Hub (H18b): `status` on the home line, Play/SHIFT+Play transport
//! and tap, global BBD/master offsets in the macros.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::prk4::macros::{Bank, Dest};
use xl_control_hub::prk4::mapping::{PERFORM, SEQ, SOUND, VOICE_COLOURS};
use xl_control_hub::prk4::perform::GLOBAL;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn press(nav: Nav) -> InputEvent {
    InputEvent::Pressed(ControlId::Nav(nav))
}

fn fader(col: u8, value: f32) -> InputEvent {
    InputEvent::Absolute { id: ControlId::Fader(col), value, raw: 0 }
}

/// A linked profile on `page` with offsets known; `global` is PRK-4's global row.
fn linked(page: usize, global: [f64; 8]) -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let now = Instant::now();
    profile.tick(now);
    profile.enter(page);
    let zeros: Vec<Vec<f64>> = vec![vec![0.0; 8]; 4];
    let mut b = bridge.borrow_mut();
    b.push(json!({"type": "params", "params": [{"id": "cut_1", "value": 0.5}]}));
    b.push(json!({"type": "offsets", "values": zeros, "global": global}));
    drop(b);
    // Past the page banner.
    let now = now + Duration::from_secs(3);
    profile.tick(now);
    bridge.borrow_mut().take_requests();
    (profile, bridge, now)
}

fn status(bridge: &SharedBridge, bpm: Value, playing: bool) {
    bridge.borrow_mut().push(json!({"type": "status", "bpm": bpm, "playing": playing, "clock": "internal"}));
}

#[test]
fn home_line_shows_tempo_and_play_marker() {
    let (mut profile, bridge, now) = linked(SOUND, [0.0; 8]);
    status(&bridge, json!(138.0), true);
    profile.tick(now);
    assert_eq!(profile.screen(SOUND).lines()[2], "138 BPM >");
    status(&bridge, json!(137.6), false);
    profile.tick(now);
    assert_eq!(profile.screen(SOUND).lines()[2], "138 BPM");
    status(&bridge, Value::Null, false);
    profile.tick(now);
    assert_eq!(profile.screen(SOUND).lines()[2], "-- BPM");
    assert_ne!(profile.screen(SEQ).lines()[2], "-- BPM", "SEQ keeps its own line");
}

#[test]
fn play_toggles_transport_and_shift_play_taps() {
    let (mut profile, bridge, now) = linked(SOUND, [0.0; 8]);
    profile.handle(SOUND, &press(Nav::Play));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "transport", "play": true})]);
    status(&bridge, json!(120.0), true);
    profile.tick(now);
    profile.handle(SOUND, &press(Nav::Play));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "transport", "play": false})]);
    profile.handle(SOUND, &press(Nav::Shift));
    profile.handle(SOUND, &press(Nav::Play));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "tap"})]);
}

#[test]
fn play_on_perform_stays_scene_capture() {
    let (mut profile, bridge, _) = linked(PERFORM, [0.0; 8]);
    profile.handle(PERFORM, &press(Nav::Play));
    let sent = bridge.borrow_mut().take_requests();
    assert!(sent.iter().all(|r| r["type"] != "transport"));
    assert_eq!(profile.screen(PERFORM).lines()[0], "SCENE A STORED");
}

#[test]
fn host_transport_error_is_shown() {
    let (mut profile, bridge, now) = linked(SOUND, [0.0; 8]);
    bridge.borrow_mut().push(json!({"type": "error", "message": "host transport", "request": {"type": "tap"}}));
    profile.tick(now);
    assert_eq!(profile.screen(SOUND).lines()[0], "HOST TRANSPORT");
}

fn global_offset(param: &str, value: f64) -> Value {
    json!({"type": "offset", "param": param, "value": value})
}

#[test]
fn m5_drives_global_offsets_over_an_outside_base_and_neutral_restores() {
    // PRK-4's panel already holds a BBD feedback offset of +0.25 (outside).
    let mut global = [0.0; 8];
    global[1] = 0.25;
    let (mut profile, bridge, now) = linked(PERFORM, global);
    profile.handle(PERFORM, &fader(4, 0.0));
    profile.handle(PERFORM, &fader(4, 1.0));
    let sent = bridge.borrow_mut().take_requests();
    assert!(sent.contains(&global_offset("bbd_feedback", 0.25 + 0.3984375)), "{sent:?}");
    assert!(sent.contains(&global_offset("master_send", 0.5)));
    // Preset change: neutral restores the outside base, our master send back to 0.
    bridge.borrow_mut().push(json!({"type": "preset"}));
    profile.tick(now);
    let sent = bridge.borrow_mut().take_requests();
    assert!(sent.contains(&global_offset("bbd_feedback", 0.25)));
    assert!(sent.contains(&global_offset("master_send", 0.0)));
}

#[test]
fn reconnect_forgets_global_offsets_and_sends_nothing() {
    let (mut profile, bridge, now) = linked(PERFORM, [0.0; 8]);
    profile.handle(PERFORM, &fader(4, 0.0));
    profile.handle(PERFORM, &fader(4, 1.0));
    bridge.borrow_mut().take_requests();
    bridge.borrow_mut().reconnected();
    profile.tick(now);
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert_ne!(profile.screen(SOUND).lines()[2], "-- BPM");
}

#[test]
fn old_macro_files_load_and_global_destinations_round_trip() {
    let old = json!({"macros": [[{"voice": 1, "param": "send", "depth": 10}], [], [], [], [], [], []]});
    let bank = Bank::from_json(&old).expect("v1 file");
    assert_eq!(bank.dests[0], vec![Dest { voice: 0, param: 6, depth: 10 }]);
    let bank = Bank::default();
    let text = bank.to_json();
    assert_eq!(text["macros"][4][2], json!({"param": "bbd_feedback", "depth": 102}));
    assert_eq!(Bank::from_json(&text), Ok(bank));
    assert!(Bank::from_json(&json!({"macros": [[{"param": "cut", "depth": 1}], [], [], [], [], [], []]})).is_err());
    assert_eq!(GLOBAL, 4);
}

fn reset_all_button() -> ControlId {
    ControlId::Button { row: 1, col: 1 }
}

#[test]
fn two_quick_play_presses_send_play_then_stop() {
    let (mut profile, bridge, _) = linked(SOUND, [0.0; 8]);
    profile.handle(SOUND, &press(Nav::Play));
    profile.handle(SOUND, &press(Nav::Play));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "transport", "play": true}), json!({"type": "transport", "play": false})]
    );
}

#[test]
fn shift_reset_is_lit_by_a_global_offset_alone() {
    let mut global = [0.0; 8];
    global[1] = 0.25;
    let (mut profile, _, _) = linked(PERFORM, global);
    profile.handle(PERFORM, &press(Nav::Shift));
    assert!(profile.leds(PERFORM).contains(&(reset_all_button(), VOICE_COLOURS[0])));
}

#[test]
fn shift_reset_clears_the_global_row_with_one_voiceless_reset() {
    let mut global = [0.0; 8];
    global[1] = 0.25;
    let (mut profile, bridge, now) = linked(PERFORM, global);
    profile.handle(PERFORM, &press(Nav::Shift));
    profile.handle(PERFORM, &InputEvent::Pressed(reset_all_button()));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "offset_reset", "voice": null})]);
    profile.tick(now);
    assert!(profile.leds(PERFORM).contains(&(reset_all_button(), VOICE_COLOURS[0].scaled(0.2))), "cleared");
}

#[test]
fn refused_voiceless_offset_rolls_back() {
    let (mut profile, bridge, now) = linked(PERFORM, [0.0; 8]);
    profile.handle(PERFORM, &fader(4, 0.0));
    profile.handle(PERFORM, &fader(4, 1.0));
    profile.handle(PERFORM, &press(Nav::Shift));
    assert!(profile.leds(PERFORM).contains(&(reset_all_button(), VOICE_COLOURS[0])), "pending offset lit");
    bridge.borrow_mut().take_requests();
    // The macro also moves V1 and V3 send; refuse those first so only the global row is left.
    for voice in [1, 3] {
        let request = json!({"type": "offset", "voice": voice, "param": "send", "value": 0.7});
        bridge.borrow_mut().push(json!({"type": "error", "message": "refused", "request": request}));
    }
    profile.tick(now);
    assert!(profile.leds(PERFORM).contains(&(reset_all_button(), VOICE_COLOURS[0])), "global still pending");
    // A refusal rolls back only its own cell (issue #7): master_send is still pending.
    bridge
        .borrow_mut()
        .push(json!({"type": "error", "message": "refused", "request": global_offset("bbd_feedback", 0.4)}));
    profile.tick(now);
    assert!(profile.leds(PERFORM).contains(&(reset_all_button(), VOICE_COLOURS[0])), "master_send still pending");
    bridge
        .borrow_mut()
        .push(json!({"type": "error", "message": "refused", "request": global_offset("master_send", 0.5)}));
    profile.tick(now);
    assert!(profile.leds(PERFORM).contains(&(reset_all_button(), VOICE_COLOURS[0].scaled(0.2))), "rolled back");
}

fn kit_status(bridge: &SharedBridge, bpm: f64, playing: bool, kit: Value) {
    bridge
        .borrow_mut()
        .push(json!({"type": "status", "bpm": bpm, "playing": playing, "clock": "internal", "kit": kit}));
}

#[test]
fn home_line_shows_the_kit_number_name_and_modified_star() {
    let (mut profile, bridge, now) = linked(SOUND, [0.0; 8]);
    let mut line = |bpm: f64, playing: bool, kit: Value| {
        kit_status(&bridge, bpm, playing, kit);
        profile.tick(now);
        profile.screen(SOUND).lines()[2].clone()
    };
    assert_eq!(line(138.0, false, json!({"name": "Big Room", "number": 1, "modified": false})), "138 BPM | KIT 01");
    assert_eq!(line(138.0, true, json!({"name": "Big Room", "number": 12, "modified": true})), "138 BPM > | KIT 12*");
    assert_eq!(line(120.0, false, json!({"name": "Dusty", "number": null, "modified": false})), "120 BPM | DUSTY");
    assert_eq!(
        line(120.0, true, json!({"name": "Industrial Warehouse", "number": null, "modified": true})),
        "120 BPM > | INDUSTRI*"
    );
    assert_eq!(line(120.0, true, Value::Null), "120 BPM >");
    for case in ["138 BPM | KIT 01", "138 BPM > | KIT 12*", "120 BPM > | INDUSTRI*"] {
        assert!(case.chars().count() <= xl_control_hub::prk4::status::LINE_CHARS);
    }
}

#[test]
fn status_without_a_kit_field_still_shows_tempo() {
    let (mut profile, bridge, now) = linked(SOUND, [0.0; 8]);
    status(&bridge, json!(90.0), true);
    profile.tick(now);
    assert_eq!(profile.screen(SOUND).lines()[2], "90 BPM >");
}

#[test]
fn malformed_or_nameless_kit_is_left_out() {
    use xl_control_hub::prk4::status::{info, parse};
    let line = |kit: Value| info(&parse(&json!({"bpm": 138.0, "playing": false, "kit": kit})).expect("status"));
    assert_eq!(line(json!({"number": 3})), "138 BPM");
    assert_eq!(line(json!({"name": "  ", "number": null, "modified": true})), "138 BPM");
    assert_eq!(line(json!({"name": "Slot", "number": 99, "modified": false})), "138 BPM | SLOT");
}
