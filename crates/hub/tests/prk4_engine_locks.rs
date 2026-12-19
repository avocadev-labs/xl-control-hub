//! PRK-4 step locks from SOUND/ENGINE while a SEQ step is held (E3b).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::prk4::mapping::{ENGINE, MIXER, SEQ, SOUND};
use xl_control_hub::prk4::screen::Screen;
use xl_control_hub::prk4::seq;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn step_button(step: u8) -> ControlId {
    ControlId::Button { row: step / 8, col: step % 8 }
}

fn turn(row: u8, col: u8, delta: i16) -> InputEvent {
    InputEvent::Relative { id: ControlId::Encoder { row, col }, delta }
}

fn pattern(voice: u8) -> Value {
    let steps: Vec<Value> = (0..16)
        .map(|_| json!({"on": false, "acc": false, "prob": 1.0, "rat": 1, "cond": null, "locks": null}))
        .collect();
    json!({"type": "pattern", "voice": voice, "track": {"len": 16, "dir": 0, "rate": 4, "groove": 4,
        "shuffle": 0, "mute": false, "solo": false, "steps": steps}})
}

fn profile() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "e_1", "value": 0.5, "steps": null},
        {"id": "e_2", "value": 0.5, "steps": null},
        {"id": "tune_1", "value": 0.5, "steps": null},
        {"id": "algo_1", "value": 0.0, "steps": 3},
    ]}));
    for v in 1..=4 {
        bridge.borrow_mut().push(pattern(v));
    }
    let now = Instant::now();
    profile.tick(now);
    profile.enter(SEQ);
    (profile, bridge, now)
}

/// Holds step 5 of V1 on SEQ, then pages to `page`.
fn hold_and_go(p: &mut Prk4Profile, page: usize) {
    p.handle(SEQ, &InputEvent::Pressed(step_button(4)));
    p.enter(page);
}

fn requests(bridge: &SharedBridge) -> Vec<Value> {
    bridge.borrow_mut().take_requests()
}

#[test]
fn held_step_survives_the_page_change_and_engine_turns_write_locks() {
    let (mut p, bridge, _) = profile();
    hold_and_go(&mut p, ENGINE);
    p.handle(ENGINE, &turn(1, 0, 13));
    let lock = json!({"type": "step", "voice": 1, "step": 5, "lock": {"param": "e", "value": 0.6015625}});
    assert_eq!(requests(&bridge), vec![lock]);
    assert!(bridge.borrow_mut().take_sets().is_empty(), "the base value is not changed");
    match p.screen(ENGINE) {
        Screen::Control { param, value, .. } => {
            assert_eq!((param.as_str(), value.as_str()), ("PARAM E [LOCK]", "0.60"))
        }
        other => panic!("{other:?}"),
    }
    p.handle(ENGINE, &turn(1, 2, 1));
    assert!(requests(&bridge).is_empty(), "V2 is not the held voice");
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1, "V2 edits its base value");
}

#[test]
fn shift_turn_clears_and_sound_controls_lock_too() {
    let (mut p, bridge, _) = profile();
    hold_and_go(&mut p, SOUND);
    p.handle(SOUND, &turn(0, 0, 1));
    assert_eq!(requests(&bridge)[0]["lock"]["param"], "tune");
    p.handle(SOUND, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    p.handle(SOUND, &turn(0, 0, 1));
    assert_eq!(requests(&bridge)[0]["lock"], json!({"param": "tune", "value": null}));
}

#[test]
fn algo_button_locks_the_position_and_names_follow() {
    let (mut p, bridge, now) = profile();
    hold_and_go(&mut p, ENGINE);
    p.handle(ENGINE, &InputEvent::Pressed(ControlId::Button { row: 0, col: 0 }));
    assert_eq!(requests(&bridge)[0]["lock"], json!({"param": "algo", "value": 1}));
    p.handle(ENGINE, &InputEvent::Pressed(ControlId::Button { row: 0, col: 0 }));
    assert_eq!(requests(&bridge)[0]["lock"], json!({"param": "algo", "value": 2}));
    p.handle(ENGINE, &InputEvent::Pressed(ControlId::Button { row: 0, col: 0 }));
    assert_eq!(requests(&bridge)[0]["lock"], json!({"param": "algo", "value": 0}), "no 4th position");
    p.handle(ENGINE, &InputEvent::Pressed(ControlId::Button { row: 0, col: 0 }));
    requests(&bridge);
    assert!(bridge.borrow_mut().take_sets().is_empty());

    let names = |n: &str| json!([{"long": n, "short": n}, null, null, null, null, null]);
    let voices: Vec<Value> = (0..4).map(|_| json!({"algo": 0, "mode": 0, "labels": names("FOLD")})).collect();
    let algo = |n: &str| json!([names(n), names(n), names(n)]);
    let table: Vec<Value> = (0..4).map(|_| json!([algo("FOLD"), algo("SURF"), algo("WAVE")])).collect();
    bridge.borrow_mut().push(json!({"type": "labels", "voices": voices, "table": table}));
    p.tick(now);
    p.handle(ENGINE, &InputEvent::Touched { id: ControlId::Encoder { row: 0, col: 0 }, on: true });
    match p.screen(ENGINE) {
        Screen::Control { param, .. } => assert_eq!(param, "SURF"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn release_elsewhere_ends_the_hold_without_toggling_and_other_pages_drop_it() {
    let (mut p, bridge, _) = profile();
    hold_and_go(&mut p, ENGINE);
    p.handle(ENGINE, &InputEvent::Released(step_button(4)));
    p.handle(ENGINE, &turn(1, 0, 1));
    assert!(requests(&bridge).is_empty(), "no hold: a normal edit");
    p.enter(SEQ);
    assert!(requests(&bridge).is_empty());

    hold_and_go(&mut p, MIXER);
    p.enter(ENGINE);
    bridge.borrow_mut().take_sets();
    p.handle(ENGINE, &turn(1, 0, 1));
    assert!(requests(&bridge).is_empty(), "MIXER dropped the hold");
}

#[test]
fn engine_and_switch_locks_parse_from_the_pattern() {
    let mut frame = pattern(1);
    frame["track"]["steps"][3]["eng"] = json!([0.25, null, null, null, 1.0, null]);
    frame["track"]["steps"][3]["swl"] = json!({"algo": 2});
    let (_, row) = seq::parse(&frame).unwrap();
    let locks = row.steps[3].locks;
    assert_eq!((locks[8], locks[12], locks[14], locks[15]), (Some(0.25), Some(1.0), Some(2.0), None));
}
