//! Held-step lock feedback on SOUND/ENGINE: white locked encoders (#9), fader pickup (#10).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Rgb};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::prk4::mapping::{SEQ, SOUND};
use xl_control_hub::prk4::screen::Screen;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

const TUNE_1: ControlId = ControlId::Encoder { row: 0, col: 0 };
const DECAY_1: ControlId = ControlId::Encoder { row: 0, col: 1 };
const LEVEL_1: ControlId = ControlId::Fader(0);

fn step_button(step: u8) -> ControlId {
    ControlId::Button { row: step / 8, col: step % 8 }
}

/// V1's pattern: step 5 locks tune at 0.9 and level at 0.8, step 6 locks decay at 0.3.
fn pattern(voice: u8) -> Value {
    let steps: Vec<Value> = (0..16)
        .map(|i| {
            let locks = match (voice, i) {
                (1, 4) => json!({"tune": 0.9, "level": 0.8}),
                (1, 5) => json!({"decay": 0.3}),
                _ => Value::Null,
            };
            json!({"on": true, "acc": false, "prob": 1.0, "rat": 1, "cond": null, "locks": locks})
        })
        .collect();
    json!({"type": "pattern", "voice": voice, "track": {"len": 16, "dir": 0, "rate": 4, "groove": 4,
        "shuffle": 0, "mute": false, "solo": false, "steps": steps}})
}

fn profile() -> (Prk4Profile, SharedBridge) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "tune_1", "value": 0.5, "steps": null},
        {"id": "decay_1", "value": 0.5, "steps": null},
        {"id": "level_1", "value": 0.2, "steps": null},
    ]}));
    for v in 1..=4 {
        bridge.borrow_mut().push(pattern(v));
    }
    profile.tick(Instant::now());
    profile.enter(SEQ);
    (profile, bridge)
}

fn hold(p: &mut Prk4Profile, steps: &[u8]) {
    for &s in steps {
        p.handle(SEQ, &InputEvent::Pressed(step_button(s)));
    }
    p.enter(SOUND);
}

fn led(p: &Prk4Profile, control: ControlId) -> Option<Rgb> {
    p.leds(SOUND).into_iter().find(|(c, _)| *c == control).map(|(_, rgb)| rgb)
}

fn fader(p: &mut Prk4Profile, value: f32) {
    p.handle(SOUND, &InputEvent::Absolute { id: LEVEL_1, value, raw: 0 });
}

fn requests(bridge: &SharedBridge) -> Vec<Value> {
    bridge.borrow_mut().take_requests()
}

#[test]
fn locked_encoder_of_the_held_step_is_white() {
    let (mut p, _) = profile();
    hold(&mut p, &[4]);
    assert_eq!(led(&p, TUNE_1), Some(Rgb::WHITE));
    assert_ne!(led(&p, DECAY_1), Some(Rgb::WHITE), "decay is not locked on step 5");
}

#[test]
fn any_held_step_with_the_lock_lights_it() {
    let (mut p, _) = profile();
    hold(&mut p, &[4, 5]);
    assert_eq!(led(&p, TUNE_1), Some(Rgb::WHITE));
    assert_eq!(led(&p, DECAY_1), Some(Rgb::WHITE), "step 6's decay lock counts too");
}

#[test]
fn white_clears_when_the_hold_ends() {
    let (mut p, _) = profile();
    hold(&mut p, &[4]);
    p.handle(SOUND, &InputEvent::Released(step_button(4)));
    assert_ne!(led(&p, TUNE_1), Some(Rgb::WHITE));
}

#[test]
fn held_fader_writes_no_lock_until_it_picks_up_the_lock_value() {
    let (mut p, bridge) = profile();
    hold(&mut p, &[4]);
    fader(&mut p, 0.2);
    assert!(requests(&bridge).is_empty(), "0.2 is the base value, not step 5's 0.8 lock");
    match p.screen(SOUND) {
        Screen::Control { hint, .. } => assert_eq!(hint, Some(true), "move up to the lock"),
        other => panic!("{other:?}"),
    }
    fader(&mut p, 0.81);
    assert_eq!(requests(&bridge).len(), 1, "caught: the lock is written");
    assert!(bridge.borrow_mut().take_sets().is_empty(), "the base value is untouched");
}

#[test]
fn held_fader_without_a_lock_picks_up_the_base_value() {
    let (mut p, bridge) = profile();
    hold(&mut p, &[5]);
    fader(&mut p, 0.9);
    assert!(requests(&bridge).is_empty(), "not at the base 0.2 yet");
    fader(&mut p, 0.2);
    assert_eq!(requests(&bridge).len(), 1);
}

#[test]
fn changing_the_held_set_makes_the_fader_catch_again() {
    let (mut p, bridge) = profile();
    hold(&mut p, &[5]);
    fader(&mut p, 0.2);
    assert_eq!(requests(&bridge).len(), 1, "caught the base value");
    p.enter(SEQ);
    p.handle(SEQ, &InputEvent::Released(step_button(5)));
    hold(&mut p, &[4]);
    fader(&mut p, 0.21);
    assert!(requests(&bridge).is_empty(), "step 5 is locked at 0.8: catch again");
}

#[test]
fn locked_white_is_dimmed_on_a_muted_voice() {
    let (mut p, bridge) = profile();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [true, false, false, false]}));
    p.tick(Instant::now());
    hold(&mut p, &[4]);
    assert_eq!(led(&p, TUNE_1), Some(Rgb::WHITE.scaled(0.2)), "locked but muted: dimmed white");
}

#[test]
fn several_held_steps_fader_picks_up_the_first_value_then_writes_to_all() {
    let (mut p, bridge) = profile();
    hold(&mut p, &[4, 5]);
    fader(&mut p, 0.2);
    assert!(requests(&bridge).is_empty(), "0.2 is not the first held step's 0.8");
    fader(&mut p, 0.79);
    let writes = requests(&bridge);
    assert_eq!(writes.len(), 2, "one lock per held step");
    let steps: Vec<_> = writes.iter().map(|w| w["step"].as_u64()).collect();
    assert_eq!(steps, vec![Some(5), Some(6)]);
    assert!(writes.iter().all(|w| w["lock"]["param"] == "level"));
}
