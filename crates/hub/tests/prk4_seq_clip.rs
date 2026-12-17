//! PRK-4 SEQ step gestures (H16): copy/paste a step or a track, clear locks, undo, against a fake
//! bridge. Held steps never toggle their trig.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::prk4::mapping::SEQ;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn btn(step: u8) -> ControlId {
    ControlId::Button { row: step / 8, col: step % 8 }
}

fn off() -> Value {
    json!({"on": false, "acc": false, "prob": 1.0, "rat": 1, "cond": null, "locks": null})
}

/// Voice 1: step 1 accented with a cut lock and ratchet 3, step 2 a plain trig.
fn voice_one() -> Vec<Value> {
    let mut steps: Vec<Value> = (0..16).map(|_| off()).collect();
    steps[0] = json!({"on": true, "acc": true, "prob": 1.0, "rat": 3, "cond": null,
        "locks": {"cut": 0.25}, "swl": {"algo": 2}});
    steps[1] = json!({"on": true, "acc": false, "prob": 1.0, "rat": 1, "cond": null, "locks": {"tune": 0.5}});
    steps
}

fn pattern(voice: u8, steps: Vec<Value>) -> Value {
    json!({"type": "pattern", "voice": voice, "track": {"len": 16, "dir": 0, "rate": 4, "groove": 4,
        "shuffle": 0, "mute": false, "solo": false, "steps": steps}})
}

fn profile(first: Vec<Value>) -> (Prk4Profile, SharedBridge) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(pattern(1, first));
    for v in 2..=4 {
        bridge.borrow_mut().push(pattern(v, (0..16).map(|_| off()).collect()));
    }
    profile.tick(Instant::now());
    profile.enter(SEQ);
    (profile, bridge)
}

fn nav(p: &mut Prk4Profile, nav: Nav) {
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(nav)));
    p.handle(SEQ, &InputEvent::Released(ControlId::Nav(nav)));
}

fn shifted(p: &mut Prk4Profile, n: Nav) {
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    nav(p, n);
    p.handle(SEQ, &InputEvent::Released(ControlId::Nav(Nav::Shift)));
}

fn hold(p: &mut Prk4Profile, steps: &[u8]) {
    for &s in steps {
        p.handle(SEQ, &InputEvent::Pressed(btn(s)));
    }
}

fn release(p: &mut Prk4Profile, steps: &[u8]) {
    for &s in steps {
        p.handle(SEQ, &InputEvent::Released(btn(s)));
    }
}

fn message(p: &Prk4Profile) -> String {
    p.screen(SEQ).lines().join(" ")
}

/// Requests the paste of voice one's step 1 onto `step` (1-based) of an empty voice `voice`.
fn paste_of_step_one(voice: u8, step: u8) -> Vec<Value> {
    let at = json!({"type": "step", "voice": voice, "step": step});
    let with = |extra: Value| {
        let mut r = at.clone();
        r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        r
    };
    vec![
        with(json!({"on": true, "accent": true, "ratchet": 3})),
        with(json!({"lock": {"param": "cut", "value": 0.25}})),
        with(json!({"lock": {"param": "algo", "value": 2}})),
    ]
}

#[test]
fn copy_and_paste_a_step_onto_every_held_step() {
    let (mut p, bridge) = profile(voice_one());
    hold(&mut p, &[0]);
    nav(&mut p, Nav::TrackPrev);
    assert_eq!(message(&p), "V1 KICK STEP 01 COPIED");
    release(&mut p, &[0]);
    hold(&mut p, &[4, 5, 6]);
    nav(&mut p, Nav::TrackNext);
    release(&mut p, &[4, 5, 6]);
    assert_eq!(message(&p), "V1 KICK PASTED x3");
    let want: Vec<Value> = [5, 6, 7].iter().flat_map(|&s| paste_of_step_one(1, s)).collect();
    assert_eq!(bridge.borrow_mut().take_requests(), want, "copy is exact and releases never toggle");
}

#[test]
fn track_buttons_keep_voice_select_without_a_hold() {
    let (mut p, bridge) = profile(voice_one());
    nav(&mut p, Nav::TrackNext);
    assert_eq!(message(&p), "SEQ V2");
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn page_up_clears_locks_keeps_trig_and_undo_restores() {
    let (mut p, bridge) = profile(voice_one());
    hold(&mut p, &[0, 1]);
    assert!(p.claims_page_button(&InputEvent::Pressed(ControlId::Nav(Nav::PageUp))));
    nav(&mut p, Nav::PageUp);
    release(&mut p, &[0, 1]);
    assert_eq!(message(&p), "V1 KICK LOCKS CLEARED");
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "step", "voice": 1, "step": 1, "lock": {"param": "cut", "value": null}}),
            json!({"type": "step", "voice": 1, "step": 1, "lock": {"param": "algo", "value": null}}),
            json!({"type": "step", "voice": 1, "step": 2, "lock": {"param": "tune", "value": null}}),
        ]
    );
    assert!(!p.claims_page_button(&InputEvent::Pressed(ControlId::Nav(Nav::PageUp))), "no hold: page change");
    shifted(&mut p, Nav::Record);
    assert_eq!(message(&p), "V1 UNDO");
    assert!(!p.seq_recording(), "Shift+Record does not arm RECORD");
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "step", "voice": 1, "step": 1, "lock": {"param": "cut", "value": 0.25}}),
            json!({"type": "step", "voice": 1, "step": 1, "lock": {"param": "algo", "value": 2}}),
            json!({"type": "step", "voice": 1, "step": 2, "lock": {"param": "tune", "value": 0.5}}),
        ]
    );
    shifted(&mut p, Nav::Record);
    assert_eq!(message(&p), "NOTHING TO UNDO", "one level only");
}

#[test]
fn track_copy_paste_to_another_voice_and_undo() {
    let (mut p, bridge) = profile(voice_one());
    shifted(&mut p, Nav::TrackPrev);
    assert_eq!(message(&p), "V1 KICK TRACK COPIED");
    nav(&mut p, Nav::TrackNext);
    shifted(&mut p, Nav::TrackNext);
    assert_eq!(message(&p), "V2 TOM TRACK PASTED");
    let mut want = paste_of_step_one(2, 1);
    want.push(json!({"type": "step", "voice": 2, "step": 2, "on": true}));
    want.push(json!({"type": "step", "voice": 2, "step": 2, "lock": {"param": "tune", "value": 0.5}}));
    assert_eq!(bridge.borrow_mut().take_requests(), want);
    shifted(&mut p, Nav::Record);
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "step", "voice": 2, "step": 1, "on": false}),
            json!({"type": "step", "voice": 2, "step": 2, "on": false}),
        ]
    );
}

#[test]
fn paste_without_copy_and_vcf_lock_refuses() {
    let mut steps = voice_one();
    steps[3] = json!({"on": true, "acc": false, "prob": 1.0, "rat": 1, "cond": null, "locks": null,
        "swl": {"vcf": 1}});
    let (mut p, bridge) = profile(steps);
    hold(&mut p, &[2]);
    nav(&mut p, Nav::TrackNext);
    assert_eq!(message(&p), "V1 KICK NOTHING COPIED");
    release(&mut p, &[2]);
    hold(&mut p, &[3]);
    nav(&mut p, Nav::TrackPrev);
    assert_eq!(message(&p), "V1 KICK VCF: NO COPY", "the link cannot write a VCF lock");
    // Clearing a VCF-locked step resets it with on:false, then turns the trig back on.
    nav(&mut p, Nav::PageUp);
    release(&mut p, &[3]);
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "step", "voice": 1, "step": 4, "on": false}),
            json!({"type": "step", "voice": 1, "step": 4, "on": true}),
        ]
    );
    shifted(&mut p, Nav::Record);
    assert_eq!(message(&p), "V1 UNDO (VCF LOST)");
}

#[test]
fn undo_while_the_pattern_is_unknown_keeps_the_snapshot() {
    let (mut p, bridge) = profile(voice_one());
    hold(&mut p, &[0, 1]);
    nav(&mut p, Nav::PageUp);
    release(&mut p, &[0, 1]);
    bridge.borrow_mut().take_requests();
    bridge.borrow_mut().reconnected();
    p.tick(Instant::now());
    shifted(&mut p, Nav::Record);
    assert_eq!(message(&p), "NOTHING TO UNDO", "pattern not reported yet");
    assert!(bridge.borrow_mut().take_requests().is_empty());
    let mut cleared = voice_one();
    cleared[0]["locks"] = Value::Null;
    cleared[0]["swl"] = Value::Null;
    cleared[1]["locks"] = Value::Null;
    bridge.borrow_mut().push(pattern(1, cleared));
    for v in 2..=4 {
        bridge.borrow_mut().push(pattern(v, (0..16).map(|_| off()).collect()));
    }
    p.tick(Instant::now());
    shifted(&mut p, Nav::Record);
    assert_eq!(message(&p), "V1 UNDO");
    assert!(!bridge.borrow_mut().take_requests().is_empty());
}
