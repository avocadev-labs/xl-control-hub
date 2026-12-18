//! PRK-4 PERFORM page: offset mapping, offset/reset requests, LEDs and pending logic against a fake bridge.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::config::PRK4_MUTE_PENDING;
use xl_control_hub::prk4::mapping::{PERFORM, Target, VOICE_COLOURS, VoiceButton, target, voice_button};
use xl_control_hub::prk4::perform::{self, PerformControl};
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn enc(row: u8, col: u8) -> ControlId {
    ControlId::Encoder { row, col }
}

fn btn(row: u8, col: u8) -> ControlId {
    ControlId::Button { row, col }
}

fn fader(col: u8, value: f32) -> InputEvent {
    InputEvent::Absolute { id: ControlId::Fader(col), value, raw: 0 }
}

fn rows(lens: &[usize]) -> Value {
    lens.iter().map(|&n| vec![0.0; n]).collect::<Vec<_>>().into()
}

fn zeros() -> Value {
    rows(&[8; 4])
}

fn profile() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let now = Instant::now();
    profile.tick(now);
    profile.enter(PERFORM);
    (profile, bridge, now)
}

fn known() -> (Prk4Profile, SharedBridge, Instant) {
    let (mut profile, bridge, now) = profile();
    bridge.borrow_mut().push(json!({"type": "offsets", "values": zeros()}));
    profile.tick(now);
    (profile, bridge, now)
}

#[test]
fn perform_page_maps_offsets_buttons_and_vcf() {
    use PerformControl::{HoldFx, Offset, Reset, ResetAll};
    // DESTS order: tune, decay, p1, p2, cut, drive, send, level.
    assert_eq!(perform::control(enc(0, 2), false), Some((1, Offset(4))), "V2 A row 1 = cut");
    assert_eq!(perform::control(enc(1, 0), false), Some((0, Offset(5))), "drive");
    assert_eq!(perform::control(enc(2, 0), false), Some((0, Offset(2))), "p1");
    assert_eq!(perform::control(enc(0, 7), false), Some((3, Offset(3))), "p2");
    assert_eq!(perform::control(enc(1, 7), false), Some((3, Offset(6))), "send");
    assert_eq!(perform::control(enc(2, 7), false), Some((3, Offset(7))), "level");
    assert_eq!(perform::control(ControlId::Fader(4), true), Some((2, Offset(0))), "SHIFT fader = tune");
    assert_eq!(perform::control(ControlId::Fader(4), false), None, "unshifted faders are macros");
    assert_eq!(perform::control(ControlId::Fader(5), true), Some((2, Offset(1))), "decay");
    assert_eq!(perform::control(btn(1, 0), false), Some((0, HoldFx)));
    assert_eq!(perform::control(btn(1, 1), false), Some((0, Reset)));
    assert_eq!(perform::control(btn(1, 1), true), Some((0, ResetAll)));
    assert_eq!(perform::control(btn(1, 0), true), None, "SHIFT row 2 A is VCF ▸");
    assert_eq!(target(PERFORM, btn(1, 2), true), Some(Target::Step("filter_2".into(), 1)));
    assert_eq!(target(PERFORM, btn(1, 2), false), None);
    assert_eq!(target(PERFORM, enc(0, 0), false), None);
    assert_eq!(target(PERFORM, ControlId::Fader(0), false), None);
    assert_eq!(voice_button(PERFORM, btn(0, 2), false), Some((1, VoiceButton::Trig)));
    assert_eq!(voice_button(PERFORM, btn(0, 3), false), Some((1, VoiceButton::Mute)));
    assert_eq!(voice_button(PERFORM, btn(0, 2), true), Some((1, VoiceButton::Solo)));
    assert_eq!(voice_button(PERFORM, btn(0, 3), true), Some((1, VoiceButton::Mute)));
}

#[test]
fn offset_values_are_on_a_grid_and_validated() {
    assert_eq!(perform::relative(254, 5), 256, "clamped at +1");
    assert_eq!(perform::relative(0, -3), -6);
    assert_eq!(perform::from_fader(0.5), 0, "centre = no offset");
    assert_eq!(perform::from_fader(0.0), -256);
    assert_eq!(perform::text(38), "+0.15");
    let mut values = zeros();
    values[0][0] = json!(0.5);
    values[0][7] = json!(-1.0);
    let parsed = perform::parse(&values);
    assert_eq!(parsed.map(|p| (p[0][0], p[0][7])), Some((128, -256)));
    assert!(perform::parse(&rows(&[8, 8, 8])).is_none());
    assert!(perform::parse(&rows(&[7, 8, 8, 8])).is_none());
}

#[test]
fn perform_is_dark_until_offsets_arrive() {
    let (mut profile, bridge, _) = profile();
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 3 });
    profile.handle(PERFORM, &InputEvent::Pressed(btn(1, 1)));
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert!(profile.leds(PERFORM).iter().all(|(c, _)| *c != enc(0, 0) && *c != btn(1, 1)));
}

#[test]
fn encoders_faders_and_reset_send_offset_requests() {
    let (mut profile, bridge, now) = known();
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 2), delta: 3 });
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "offset", "voice": 2, "param": "cut", "value": 6.0 / 256.0})]
    );
    let leds = profile.leds(PERFORM);
    assert!(leds.contains(&(btn(1, 3), VOICE_COLOURS[1])), "V2 RESET lit with an offset");
    assert!(leds.contains(&(btn(1, 1), VOICE_COLOURS[0].scaled(0.2))), "V1 RESET dim");
    assert!(leds.iter().all(|(c, _)| *c != btn(1, 0)), "HOLD fx dark");

    // SHIFT + fader: soft takeover from the current offset (0 = centre).
    profile.handle(PERFORM, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(PERFORM, &fader(0, 0.9));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "not caught yet");
    profile.handle(PERFORM, &fader(0, 0.5));
    profile.handle(PERFORM, &fader(0, 0.75));
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(sent.last(), Some(&json!({"type": "offset", "voice": 1, "param": "tune", "value": 0.5})));

    profile.handle(PERFORM, &InputEvent::Released(ControlId::Nav(Nav::Shift)));
    profile.handle(PERFORM, &InputEvent::Pressed(btn(1, 3)));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "offset_reset", "voice": 2})]);
    profile.handle(PERFORM, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(PERFORM, &InputEvent::Pressed(btn(1, 1)));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "offset_reset", "voice": null})]);
    profile.tick(now);
}

#[test]
fn refused_or_unconfirmed_offset_reverts_and_reconnect_forgets() {
    let (mut profile, bridge, now) = known();
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 10 });
    let sent = bridge.borrow_mut().take_requests();
    assert!(profile.leds(PERFORM).contains(&(btn(1, 1), VOICE_COLOURS[0])));
    bridge.borrow_mut().push(json!({"type": "error", "message": "busy", "request": sent[0]}));
    profile.tick(now);
    assert!(profile.leds(PERFORM).contains(&(btn(1, 1), VOICE_COLOURS[0].scaled(0.2))), "refused: back to 0");

    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 10 });
    profile.tick(now + PRK4_MUTE_PENDING);
    assert!(profile.leds(PERFORM).contains(&(btn(1, 1), VOICE_COLOURS[0].scaled(0.2))), "never confirmed");
    bridge.borrow_mut().take_requests();

    bridge.borrow_mut().reconnected();
    profile.tick(now + PRK4_MUTE_PENDING);
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 1 });
    assert!(bridge.borrow_mut().take_requests().is_empty(), "dark after reconnect");
}

#[test]
fn external_offsets_are_shown() {
    let (mut profile, bridge, now) = known();
    let mut values = zeros();
    values[3][4] = json!(-0.25);
    bridge.borrow_mut().push(json!({"type": "offsets", "values": values}));
    profile.tick(now);
    assert!(profile.leds(PERFORM).contains(&(btn(1, 7), VOICE_COLOURS[3])), "V4 RESET lit");
}

fn offsets_with(voice: usize, param: usize, value: f64) -> Value {
    let mut values = zeros();
    values[voice][param] = json!(value);
    json!({"type": "offsets", "values": values})
}

#[test]
fn stale_echo_mid_fader_sweep_keeps_takeover() {
    let (mut profile, bridge, now) = known();
    profile.handle(PERFORM, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    for pos in [0.5, 0.6, 0.7] {
        profile.handle(PERFORM, &fader(0, pos));
    }
    bridge.borrow_mut().take_requests();
    // PRK-4 echoes the 0.6 position (unit 51) after we already asked for 0.7.
    bridge.borrow_mut().push(offsets_with(0, 0, f64::from(perform::from_fader(0.6)) / 256.0));
    profile.tick(now);
    profile.handle(PERFORM, &fader(0, 0.75));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "offset", "voice": 1, "param": "tune", "value": 0.5})],
        "stale echo ignored: fader still caught"
    );
}

#[test]
fn fast_encoder_turn_with_stale_echo_sums_all_detents() {
    let (mut profile, bridge, now) = known();
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 3 });
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 4 });
    bridge.borrow_mut().push(offsets_with(0, 4, 6.0 / 256.0));
    profile.tick(now);
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 5 });
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(sent.last(), Some(&json!({"type": "offset", "voice": 1, "param": "cut", "value": 24.0 / 256.0})));
}

#[test]
fn unconfirmed_offset_times_out_and_outside_value_is_accepted() {
    let (mut profile, bridge, now) = known();
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 3 });
    bridge.borrow_mut().take_requests();
    bridge.borrow_mut().push(offsets_with(0, 4, 0.5));
    profile.tick(now);
    profile.tick(now + PRK4_MUTE_PENDING);
    // Now the outside value (0.5 = 128 units) is shown: one detent more is 130.
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 1 });
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "offset", "voice": 1, "param": "cut", "value": 130.0 / 256.0})]
    );
}

/// Issue #7: a refused `offset` rolls back only the refused cell, not the voice's other pending ones.
#[test]
fn refused_offset_reverts_only_its_cell() {
    let (mut profile, bridge, now) = known();
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(0, 0), delta: 10 });
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(1, 0), delta: 10 });
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(sent.len(), 2, "cut and drive pending");
    bridge.borrow_mut().push(json!({"type": "error", "message": "busy", "request": sent[0]}));
    profile.tick(now);
    assert!(profile.leds(PERFORM).contains(&(btn(1, 1), VOICE_COLOURS[0])), "drive stays shown");
    profile.handle(PERFORM, &InputEvent::Relative { id: enc(1, 0), delta: 1 });
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "offset", "voice": 1, "param": "drive", "value": 22.0 / 256.0})],
        "drive keeps counting from its pending value"
    );
}
