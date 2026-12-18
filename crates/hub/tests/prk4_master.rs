//! PRK-4 MASTER FX page: global param mapping, switches, shared encoder/fader takeover, MUTE all /
//! Unmute and LEDs against a fake bridge.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent};
use serde_json::json;
use xl_control_hub::Profile;
use xl_control_hub::config::OLED_OVERLAY_HOLD;
use xl_control_hub::prk4::mapping::{
    MASTER, MASTER_COLOUR, MasterButton, PAGES, Target, is_global, label, master_button, target,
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
    Some(Target::Knob(id.to_owned()))
}

fn switch(id: &str) -> Option<Target> {
    Some(Target::Step(id.to_owned(), 1))
}

fn turn(control: ControlId, delta: i16) -> InputEvent {
    InputEvent::Relative { id: control, delta }
}

fn fader(col: u8, value: f32) -> InputEvent {
    InputEvent::Absolute { id: ControlId::Fader(col), value, raw: 0 }
}

fn profile() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "bbd_time", "value": 0.5, "text": "250 ms", "steps": null},
        {"id": "bbd_dark", "value": 0.0, "text": "Off", "steps": 1},
        {"id": "bbd_long", "value": 1.0, "text": "On", "steps": 1},
        {"id": "master_send", "value": 0.25, "text": "25%", "steps": null},
    ]}));
    let now = Instant::now();
    profile.tick(now);
    profile.enter(MASTER);
    (profile, bridge, now)
}

#[test]
fn master_page_maps_the_approved_layout() {
    assert_eq!(PAGES[MASTER], "MASTER FX");
    let row1 = ["bbd_time", "bbd_feedback", "bbd_rate", "bbd_depth"];
    for (col, id) in (0..).zip(row1) {
        assert_eq!(target(MASTER, enc(0, col), false), knob(id));
    }
    assert_eq!(target(MASTER, enc(0, 4), false), switch("bbd_dark"));
    assert_eq!(target(MASTER, enc(0, 5), false), switch("bbd_long"));
    assert_eq!(target(MASTER, enc(0, 6), false), knob("master_send"));
    assert_eq!(target(MASTER, enc(0, 7), false), knob("master_threshold"));
    assert_eq!(target(MASTER, enc(1, 0), false), knob("master_amount"));
    assert_eq!(target(MASTER, enc(1, 1), false), knob("master_volume"));
    assert!((2..8).all(|col| target(MASTER, enc(1, col), false).is_none()));
    for col in 0..4u8 {
        assert_eq!(target(MASTER, enc(2, col), false), knob(&format!("send_{}", col + 1)), "voice FX send");
    }
    assert!((4..8).all(|col| target(MASTER, enc(2, col), false).is_none()));
    let faders = [
        knob("bbd_time"),
        knob("bbd_feedback"),
        knob("master_send"),
        knob("master_threshold"),
        knob("master_amount"),
        None,
        None,
        knob("master_volume"),
    ];
    for (col, want) in (0..).zip(faders) {
        assert_eq!(target(MASTER, ControlId::Fader(col), false), want);
    }
    assert_eq!(target(MASTER, btn(0, 0), false), switch("bbd_long"));
    assert_eq!(target(MASTER, btn(0, 1), false), switch("bbd_dark"));
    assert!((2..8).all(|col| target(MASTER, btn(0, col), false).is_none()), "Tap dark");
    assert!((0..8).all(|col| target(MASTER, btn(1, col), false).is_none()), "Stop/Play dark");
    assert_eq!(master_button(MASTER, btn(1, 0)), Some(MasterButton::MuteAll));
    assert_eq!(master_button(MASTER, btn(1, 1)), Some(MasterButton::UnmuteAll));
    assert_eq!(master_button(MASTER, btn(1, 7)), None);
    assert!(is_global("bbd_time") && is_global("master_volume"));
    assert_eq!(label("bbd_time"), "BBD TIME");
}

#[test]
fn page_entry_sends_nothing() {
    let (_, bridge, _) = profile();
    assert!(bridge.borrow_mut().take_sets().is_empty());
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn encoders_move_relatively_and_switches_follow_direction() {
    let (mut profile, bridge, _) = profile();
    profile.handle(MASTER, &turn(enc(0, 0), 4));
    profile.handle(MASTER, &turn(enc(0, 4), 1));
    profile.handle(MASTER, &turn(enc(0, 5), -2));
    assert_eq!(
        bridge.borrow_mut().take_sets(),
        vec![("bbd_time".to_owned(), 0.5 + 4.0 / 128.0), ("bbd_dark".to_owned(), 1.0), ("bbd_long".to_owned(), 0.0)]
    );
    // Further turns the same way change nothing.
    profile.handle(MASTER, &turn(enc(0, 4), 3));
    profile.handle(MASTER, &turn(enc(0, 5), -1));
    assert!(bridge.borrow_mut().take_sets().is_empty());
}

#[test]
fn buttons_toggle_switches() {
    let (mut profile, bridge, _) = profile();
    profile.handle(MASTER, &InputEvent::Pressed(btn(0, 0)));
    profile.handle(MASTER, &InputEvent::Pressed(btn(0, 1)));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("bbd_long".to_owned(), 0.0), ("bbd_dark".to_owned(), 1.0)]);
    let leds = profile.leds(MASTER);
    assert!(leds.contains(&(btn(0, 0), MASTER_COLOUR.scaled(0.2))), "long off: dim");
    assert!(leds.contains(&(btn(0, 1), MASTER_COLOUR)), "dark on: lit");
}

#[test]
fn encoder_and_fader_share_one_takeover() {
    let (mut profile, bridge, _) = profile();
    // Fader 3 (Send) far from 0.25: not caught.
    profile.handle(MASTER, &fader(2, 0.8));
    assert!(bridge.borrow_mut().take_sets().is_empty());
    profile.handle(MASTER, &fader(2, 0.25));
    profile.handle(MASTER, &fader(2, 0.3));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("master_send".to_owned(), 0.3_f32.into())]);
    // The encoder moves Send away: the fader must catch again.
    profile.handle(MASTER, &turn(enc(0, 6), 20));
    bridge.borrow_mut().take_sets();
    profile.handle(MASTER, &fader(2, 0.31));
    assert!(bridge.borrow_mut().take_sets().is_empty());
}

#[test]
fn outside_change_updates_and_echo_confirms() {
    let (mut profile, bridge, now) = profile();
    profile.handle(MASTER, &turn(enc(0, 0), 1));
    bridge.borrow_mut().take_sets();
    bridge.borrow_mut().push(json!({"type": "changed", "id": "bbd_time", "value": 0.5 + 1.0 / 128.0}));
    profile.tick(now);
    assert_eq!(bridge.borrow_mut().take_gets(), vec!["bbd_time".to_owned()], "echo: re-read text");
}

#[test]
fn mute_all_and_unmute_send_mutes_once_known() {
    let (mut profile, bridge, now) = profile();
    profile.handle(MASTER, &InputEvent::Pressed(btn(1, 0)));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "unknown mutes: ignored");
    assert!(profile.leds(MASTER).iter().all(|(c, _)| *c != btn(1, 0)));
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, true, false, false]}));
    profile.tick(now);
    assert!(profile.leds(MASTER).contains(&(btn(1, 1), MASTER_COLOUR)), "Unmute lit: one muted");
    profile.handle(MASTER, &InputEvent::Pressed(btn(1, 0)));
    let muted: Vec<_> = [1, 3, 4].iter().map(|v| json!({"type": "mute", "voice": v, "on": true})).collect();
    assert_eq!(bridge.borrow_mut().take_requests(), muted);
    assert!(profile.leds(MASTER).contains(&(btn(1, 0), MASTER_COLOUR)));
    profile.handle(MASTER, &InputEvent::Pressed(btn(1, 0)));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "MUTE all does not toggle");
    profile.handle(MASTER, &InputEvent::Pressed(btn(1, 1)));
    let unmuted: Vec<_> = (1..=4).map(|v| json!({"type": "mute", "voice": v, "on": false})).collect();
    assert_eq!(bridge.borrow_mut().take_requests(), unmuted);
}

/// Issue #8: MUTE all / Unmute all with nothing to change shows no ALL MUTE overlay.
#[test]
fn mute_all_without_change_shows_no_overlay() {
    let (mut profile, bridge, now) = profile();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, false, false, false]}));
    profile.tick(now);
    profile.handle(MASTER, &InputEvent::Pressed(btn(1, 1)));
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert!(!matches!(profile.screen(MASTER), Screen::Message(_)), "Unmute all with none muted: no overlay");
    profile.handle(MASTER, &InputEvent::Pressed(btn(1, 0)));
    assert_eq!(profile.screen(MASTER), Screen::Message("ALL MUTE ON".into()));
    bridge.borrow_mut().take_requests();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [true, true, true, true]}));
    profile.tick(now + OLED_OVERLAY_HOLD);
    profile.handle(MASTER, &InputEvent::Pressed(btn(1, 0)));
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert!(!matches!(profile.screen(MASTER), Screen::Message(_)), "already all muted: no overlay");
}
