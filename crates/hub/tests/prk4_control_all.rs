//! PRK-4 CONTROL ALL (H14): Mute/Select held or latched moves a voice param on all four voices
//! by the same amount, without drift; SHIFT restores; off on SEQ, under MOD hold and step hold.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::json;
use xl_control_hub::Profile;
use xl_control_hub::prk4::control_all::{ControlAll, Press, percent};
use xl_control_hub::prk4::mapping::{SEQ, SOUND, Target, target};
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

const ALL: ControlId = ControlId::Nav(Nav::FunctionB);
const SOLO: ControlId = ControlId::Nav(Nav::FunctionA);
const SHIFT: ControlId = ControlId::Nav(Nav::Shift);
/// SOUND: V2 DECAY.
const DECAY_2: ControlId = ControlId::Encoder { row: 0, col: 3 };
const START: [f64; 4] = [0.1, 0.5, 0.9, 0.95];

fn turned(id: ControlId, delta: i16) -> InputEvent {
    InputEvent::Relative { id, delta }
}

fn profile() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let mut params: Vec<_> =
        (0..4).map(|v| json!({"id": format!("decay_{}", v + 1), "value": START[v], "steps": null})).collect();
    for v in 1..=4 {
        params.push(json!({"id": format!("algo_{v}"), "value": 0.0, "steps": 3}));
        params.push(json!({"id": format!("level_{v}"), "value": 0.5, "steps": null}));
    }
    bridge.borrow_mut().push(json!({"type": "params", "params": params}));
    let now = Instant::now();
    profile.tick(now);
    (profile, bridge, now)
}

fn sets(bridge: &SharedBridge) -> Vec<(String, f64)> {
    let mut sets = bridge.borrow_mut().take_sets();
    sets.sort_by(|a, b| a.0.cmp(&b.0));
    sets
}

fn decays(sets: &[(String, f64)]) -> Vec<f64> {
    sets.iter().filter(|(id, _)| id.starts_with("decay_")).map(|(_, v)| *v).collect()
}

#[test]
fn pure_latch_and_shadow_rules() {
    let now = Instant::now();
    let mut all = ControlAll::default();
    assert_eq!(all.press(now), Press::Hold);
    all.release();
    assert!(!all.active());
    assert_eq!(all.press(now + Duration::from_millis(200)), Press::Latched);
    all.release();
    assert!(all.active());
    let start = [Some(0.9), Some(0.2), None, Some(0.0)];
    let (out, moved) = all.apply("decay", start, 0.3);
    assert_eq!(out, [Some(1.0), Some(0.5), None, Some(0.3)]);
    assert!((moved - 0.3).abs() < 1e-9);
    let (out, _) = all.apply("decay", out, -0.3);
    assert_eq!(out, [Some(0.9), Some(0.2), None, Some(0.0)], "shadows bring the spacing back");
    assert_eq!(all.press(now + Duration::from_secs(1)), Press::Unlatched);
    assert_eq!((percent(0.24), percent(-0.05), percent(0.0)), ("+24%".into(), "-5%".into(), "0%".into()));
}

#[test]
fn held_turn_moves_all_voices_without_drift() {
    let (mut p, bridge, _) = profile();
    p.handle(SOUND, &InputEvent::Pressed(ALL));
    p.handle(SOUND, &turned(DECAY_2, 32));
    assert_eq!(decays(&sets(&bridge)), vec![0.35, 0.75, 1.0, 1.0]);
    assert_eq!(p.screen(SOUND).lines(), vec!["ALL VOICES", "DECAY", "+25%"]);
    p.handle(SOUND, &turned(DECAY_2, -32));
    let back = decays(&sets(&bridge));
    for (got, want) in back.iter().zip(START) {
        assert!((got - want).abs() < 1e-9, "{back:?}");
    }
    p.handle(SOUND, &InputEvent::Released(ALL));
    p.handle(SOUND, &turned(DECAY_2, 1));
    assert_eq!(sets(&bridge).len(), 1, "released: only V2 moves");
}

#[test]
fn double_tap_latches_and_shift_restores() {
    let (mut p, bridge, now) = profile();
    for _ in 0..2 {
        p.handle(SOUND, &InputEvent::Pressed(ALL));
        p.handle(SOUND, &InputEvent::Released(ALL));
    }
    p.tick(now + Duration::from_millis(10));
    p.handle(SOUND, &turned(DECAY_2, -16));
    assert_eq!(decays(&sets(&bridge)).len(), 4, "latched");
    p.handle(SOUND, &InputEvent::Pressed(SHIFT));
    p.handle(SOUND, &InputEvent::Pressed(ALL));
    let restored = sets(&bridge);
    assert_eq!(decays(&restored), START.to_vec());
    assert_eq!(p.screen(SOUND).lines(), vec!["ALL RESTORED"]);
}

#[test]
fn discrete_params_and_other_voice_params_stay_single() {
    let (mut p, bridge, _) = profile();
    p.handle(SOUND, &InputEvent::Pressed(ALL));
    // A fader on a voice param moves all voices once caught.
    let fader = (0..8u8)
        .map(ControlId::Fader)
        .find(|&f| matches!(target(SOUND, f, false), Some(Target::Knob(id)) if id == "level_2"))
        .expect("SOUND has a V2 LEVEL fader");
    p.handle(SOUND, &InputEvent::Absolute { id: fader, value: 0.5, raw: 64 });
    p.handle(SOUND, &InputEvent::Absolute { id: fader, value: 0.6, raw: 77 });
    let levels: Vec<_> = sets(&bridge).into_iter().filter(|(id, _)| id.starts_with("level_")).collect();
    assert_eq!(levels.len(), 4, "{levels:?}");
    // ALGO is a button step param: one voice only.
    for row in 0..2 {
        for col in 0..8 {
            let b = ControlId::Button { row, col };
            if matches!(target(SOUND, b, false), Some(Target::Step(id, _)) if id == "algo_2") {
                p.handle(SOUND, &InputEvent::Pressed(b));
                assert_eq!(sets(&bridge).len(), 1);
            }
        }
    }
}

#[test]
fn off_on_seq_and_under_mod_hold() {
    let (mut p, bridge, _) = profile();
    p.enter(SEQ);
    p.handle(SEQ, &InputEvent::Pressed(ALL));
    assert_eq!(p.screen(SEQ).lines(), vec!["VOICE PAGES ONLY"]);
    p.handle(SEQ, &InputEvent::Released(ALL));
    p.enter(SOUND);
    p.handle(SOUND, &InputEvent::Pressed(ALL));
    p.handle(SOUND, &InputEvent::Pressed(SOLO));
    p.handle(SOUND, &turned(DECAY_2, 8));
    assert!(sets(&bridge).is_empty(), "MOD hold wins");
}
