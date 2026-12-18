//! PRK-4 SEQ page: step toggles, accent, held-step locks and options, track settings, LEDs and
//! pending/refusal handling against a fake bridge.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use avocado_hal::{ControlId, InputEvent, Nav, Rgb};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::config::{PRK4_MUTE_PENDING, TRIG_FLASH};
use xl_control_hub::prk4::mapping::{SEQ, Target, VOICE_COLOURS, target};
use xl_control_hub::prk4::seq::{self, Row, Setting, Step, StepOption};
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn btn(step: u8) -> ControlId {
    ControlId::Button { row: step / 8, col: step % 8 }
}

fn turn(row: u8, col: u8, delta: i16) -> InputEvent {
    InputEvent::Relative { id: ControlId::Encoder { row, col }, delta }
}

fn step_json(on: bool, acc: bool) -> Value {
    json!({"on": on, "acc": acc, "prob": 1.0, "rat": 1, "cond": null, "locks": null})
}

fn pattern(voice: u8, steps: Vec<Value>) -> Value {
    json!({"type": "pattern", "voice": voice, "track": {"len": 16, "dir": 0, "rate": 4, "groove": 4,
        "shuffle": 0, "mute": false, "solo": false, "steps": steps}})
}

fn empty(voice: u8) -> Value {
    pattern(voice, (0..16).map(|_| step_json(false, false)).collect())
}

fn profile(with_pattern: bool) -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "cut_2", "name": "Cut", "value": 0.5, "text": "50%", "steps": null},
        {"id": "level_1", "name": "Level", "value": 0.8, "text": "80%", "steps": null},
    ]}));
    if with_pattern {
        for v in 1..=4 {
            bridge.borrow_mut().push(empty(v));
        }
    }
    let now = Instant::now();
    profile.tick(now);
    profile.enter(SEQ);
    (profile, bridge, now)
}

fn tap(p: &mut Prk4Profile, step: u8) {
    p.handle(SEQ, &InputEvent::Pressed(btn(step)));
    p.handle(SEQ, &InputEvent::Released(btn(step)));
}

fn led(p: &Prk4Profile, control: ControlId) -> Option<Rgb> {
    p.leds(SEQ).into_iter().find(|(c, _)| *c == control).map(|(_, rgb)| rgb)
}

#[test]
fn dark_until_pattern_and_faders_are_levels() {
    let (mut p, bridge, _) = profile(false);
    assert_eq!(p.leds(SEQ), vec![]);
    tap(&mut p, 0);
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert_eq!(target(SEQ, ControlId::Fader(0), false), Some(Target::Knob("level_1".into())));
    assert_eq!(target(SEQ, ControlId::Fader(4), false), None);
    assert_eq!(target(SEQ, ControlId::Encoder { row: 0, col: 0 }, false), None);
}

#[test]
fn tap_toggles_trig_and_shift_tap_accents() {
    let (mut p, bridge, _) = profile(true);
    tap(&mut p, 0);
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    tap(&mut p, 9);
    p.handle(SEQ, &InputEvent::Released(ControlId::Nav(Nav::Shift)));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "step", "voice": 1, "step": 1, "on": true}),
            json!({"type": "step", "voice": 1, "step": 10, "on": true, "accent": true}),
        ]
    );
    assert_eq!(led(&p, btn(0)), Some(VOICE_COLOURS[0].scaled(0.3)));
    assert_eq!(led(&p, btn(9)), Some(VOICE_COLOURS[0]));
    assert_eq!(led(&p, btn(4)), None, "steps 5-8 are a dark group");
    assert!(led(&p, btn(1)).is_some(), "steps 1-4 are a dim group");
}

#[test]
fn track_buttons_select_the_voice() {
    let (mut p, bridge, _) = profile(true);
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)));
    tap(&mut p, 8);
    assert_eq!(bridge.borrow_mut().take_requests()[0]["voice"], 2);
    assert!(led(&p, ControlId::Nav(Nav::TrackPrev)).is_some());
}

#[test]
fn held_step_locks_options_and_no_toggle_on_release() {
    let (mut p, bridge, _) = profile(true);
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)));
    p.handle(SEQ, &InputEvent::Pressed(btn(8)));
    p.handle(SEQ, &turn(0, 4, 2));
    p.handle(SEQ, &turn(1, 1, 1));
    p.handle(SEQ, &InputEvent::Released(btn(8)));
    let requests = bridge.borrow_mut().take_requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0]["lock"]["param"], "cut");
    assert!((requests[0]["lock"]["value"].as_f64().unwrap() - (0.5 + 2.0 / 128.0)).abs() < 1e-6);
    assert_eq!(requests[1], json!({"type": "step", "voice": 2, "step": 9, "ratchet": 2}));
    // SHIFT + turn removes the lock.
    p.handle(SEQ, &InputEvent::Pressed(btn(8)));
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    p.handle(SEQ, &turn(0, 4, 1));
    assert_eq!(bridge.borrow_mut().take_requests()[0]["lock"], json!({"param": "cut", "value": null}));
}

#[test]
fn no_held_step_row_one_is_sound_and_row_two_track_settings() {
    let (mut p, bridge, _) = profile(true);
    p.handle(SEQ, &turn(1, 0, -1));
    p.handle(SEQ, &turn(1, 3, 1));
    assert_eq!(bridge.borrow_mut().take_requests()[1], json!({"type": "track", "voice": 1, "rate": 3}));
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)));
    p.handle(SEQ, &turn(0, 4, 1));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("cut_2".to_owned(), 0.5 + 1.0 / 128.0)]);
}

#[test]
fn refused_and_unconfirmed_edits_revert() {
    let (mut p, bridge, now) = profile(true);
    tap(&mut p, 0);
    let request = bridge.borrow_mut().take_requests().remove(0);
    bridge.borrow_mut().push(json!({"type": "error", "message": "busy", "request": request}));
    p.tick(now);
    assert_eq!(led(&p, btn(0)).map(|c| c == VOICE_COLOURS[0].scaled(0.3)), Some(false));
    tap(&mut p, 0);
    p.tick(now + PRK4_MUTE_PENDING);
    assert_ne!(led(&p, btn(0)), Some(VOICE_COLOURS[0].scaled(0.3)), "never confirmed");
}

#[test]
fn playhead_is_white() {
    let (mut p, bridge, now) = profile(true);
    let mut steps: Vec<Value> = (0..16).map(|_| step_json(false, false)).collect();
    steps[2] = step_json(true, false);
    bridge.borrow_mut().push(pattern(1, steps));
    bridge.borrow_mut().push(json!({"type": "playhead", "pos": [5, -1, -1, -1]}));
    p.tick(now);
    assert_eq!(led(&p, btn(5)), Some(Rgb::WHITE));
    assert_eq!(led(&p, btn(2)), Some(VOICE_COLOURS[0].scaled(0.3)), "an external pattern change is taken");
}

#[test]
fn step_rules_match_prk4() {
    let mut s = Step { on: true, accent: true, ratchet: 3, ..Step::default() };
    s.locks[4] = Some(0.2);
    assert_eq!(s.toggled(), Step::default());
    let s = Step::default().with_option(StepOption::Odds, 1);
    assert_eq!((s.cond, s.prob), (Some((1, 2)), 1.0));
    let s = s.with_option(StepOption::Chance, 2);
    assert_eq!((s.cond, s.prob), (None, 0.5));
    let s = Step::default().with_option(StepOption::Ratchet, 9);
    assert_eq!(s.ratchet, 5, "clamped at 5");
    let r = Row::default().with_setting(Setting::Multiply, 1).with_setting(Setting::Multiply, 1);
    assert_eq!(r.rate, 5, "x1 -> x3/2 -> x2");
    assert_eq!(Row::default().with_setting(Setting::Divide, -1).rate, 4, "x1 is the end of DIVIDE");
    assert_eq!(Row::default().with_setting(Setting::Groove, 1).groove, 0, "off -> A");
}

#[test]
fn chance_on_an_off_step_turns_the_trig_on_and_is_sent() {
    let s = Step::default().with_option(StepOption::Chance, 1);
    assert!(s.on);
    let req = s.request(Step::default(), 0, 0);
    assert_eq!((req["on"].clone(), req["prob"].clone()), (json!(true), json!(0.9)));
}

#[test]
fn echoed_f32_lock_matches_our_target() {
    // 0.8 is not exact in binary: PRK-4 echoes its f32 as the shortest decimal.
    let want = Step { on: true, ..Step::default() }.with_lock_turned(4, 1, 0.8);
    #[allow(clippy::cast_possible_truncation)]
    let echoed: f64 = format!("{}", want.locks[4].unwrap() as f32).parse().unwrap();
    let mut step = json!({"on": true, "acc": false, "prob": 1.0, "rat": 1, "cond": null, "locks": {}});
    step["locks"]["cut"] = json!(echoed);
    let mut steps = vec![step_json(false, false); 16];
    steps[0] = step;
    let (_, row) = seq::parse(&pattern(1, steps)).unwrap();
    assert_eq!(row.steps[0], want, "our own echo is not an outside change");
}

#[test]
fn track_request_sends_only_the_changed_setting() {
    let old = Row::default();
    let req = old.with_setting(Setting::Groove, 1).track_request(&old, 0);
    assert_eq!(req, json!({"type": "track", "voice": 1, "groove": 0}));
}

fn press(p: &mut Prk4Profile, control: ControlId) {
    p.handle(SEQ, &InputEvent::Pressed(control));
    p.handle(SEQ, &InputEvent::Released(control));
}

fn arm(p: &mut Prk4Profile) {
    press(p, ControlId::Nav(Nav::Record));
}

fn playhead(p: &mut Prk4Profile, bridge: &SharedBridge, now: Instant, pos: [i64; 4]) {
    bridge.borrow_mut().push(json!({"type": "playhead", "pos": pos}));
    p.tick(now);
}

#[test]
fn record_arms_lights_red_and_disarms() {
    let (mut p, _, _) = profile(true);
    arm(&mut p);
    assert!(p.seq_recording());
    assert_eq!(led(&p, ControlId::Nav(Nav::Record)), Some(Rgb::RED));
    assert_eq!(led(&p, btn(2)), Some(VOICE_COLOURS[1].scaled(0.3)), "top row = hit pads");
    assert_eq!(led(&p, btn(15)), Some(VOICE_COLOURS[3]), "bottom row = accent pads");
    arm(&mut p);
    assert!(!p.seq_recording());
    assert_eq!(led(&p, ControlId::Nav(Nav::Record)), None);
}

#[test]
fn leaving_the_page_or_reconnect_disarms() {
    let (mut p, bridge, now) = profile(true);
    arm(&mut p);
    p.enter(0);
    p.enter(SEQ);
    assert!(!p.seq_recording());
    arm(&mut p);
    bridge.borrow_mut().reconnected();
    p.tick(now);
    assert!(!p.seq_recording());
}

#[test]
fn stopped_pad_sends_trig_only_and_flashes() {
    let (mut p, bridge, _) = profile(true);
    arm(&mut p);
    press(&mut p, btn(3));
    press(&mut p, btn(12));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "trig", "voice": 2, "velocity": 0.7}),
            json!({"type": "trig", "voice": 3, "velocity": 1.0}),
        ]
    );
    assert_eq!(led(&p, btn(3)), Some(Rgb::WHITE));
}

#[test]
fn playing_pad_writes_trig_at_the_playhead() {
    let (mut p, bridge, now) = profile(true);
    playhead(&mut p, &bridge, now, [6, 2, -1, 0]);
    arm(&mut p);
    press(&mut p, btn(2));
    press(&mut p, btn(9));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![
            json!({"type": "trig", "voice": 2, "velocity": 0.7}),
            json!({"type": "step", "voice": 2, "step": 3, "on": true}),
            json!({"type": "trig", "voice": 1, "velocity": 1.0}),
            json!({"type": "step", "voice": 1, "step": 7, "on": true, "accent": true}),
        ]
    );
}

#[test]
fn pad_leaves_an_already_on_step_alone() {
    let (mut p, bridge, now) = profile(true);
    let mut steps: Vec<Value> = (0..16).map(|_| step_json(false, false)).collect();
    steps[4] = step_json(true, false);
    bridge.borrow_mut().push(pattern(1, steps));
    playhead(&mut p, &bridge, now, [4, -1, -1, -1]);
    arm(&mut p);
    press(&mut p, btn(8)); // accent pad of V1 on a plain trig: untouched, like recordHit
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "trig", "voice": 1, "velocity": 1.0})]);
}

#[test]
fn recording_encoder_locks_the_playing_trig() {
    let (mut p, bridge, now) = profile(true);
    let mut steps: Vec<Value> = (0..16).map(|_| step_json(false, false)).collect();
    steps[6] = step_json(true, false);
    bridge.borrow_mut().push(pattern(2, steps));
    playhead(&mut p, &bridge, now, [-1, 6, -1, -1]);
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)));
    arm(&mut p);
    p.handle(SEQ, &turn(0, 4, 1));
    let requests = bridge.borrow_mut().take_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(requests[0]["step"], 7);
    assert_eq!(requests[0]["lock"]["param"], "cut");
    assert!(bridge.borrow_mut().take_sets().is_empty(), "a lock, not a sound change");
    // No trig under the playhead: the encoder edits the sound as usual.
    playhead(&mut p, &bridge, now, [-1, 7, -1, -1]);
    p.handle(SEQ, &turn(0, 4, 1));
    assert!(bridge.borrow_mut().take_requests().is_empty());
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1);
}

#[test]
fn pad_flash_ends_after_trig_flash() {
    let (mut p, _, now) = profile(true);
    arm(&mut p);
    press(&mut p, btn(3));
    assert_eq!(led(&p, btn(3)), Some(Rgb::WHITE));
    p.tick(now + TRIG_FLASH + Duration::from_millis(1));
    assert_eq!(led(&p, btn(3)), Some(VOICE_COLOURS[1].scaled(0.3)));
}

#[test]
fn stopped_playhead_after_playing_writes_no_step() {
    let (mut p, bridge, now) = profile(true);
    playhead(&mut p, &bridge, now, [6, 2, -1, 0]);
    playhead(&mut p, &bridge, now, [-1, -1, -1, -1]);
    arm(&mut p);
    press(&mut p, btn(2));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "trig", "voice": 2, "velocity": 0.7})]);
}

#[test]
fn record_survives_a_track_change_and_pads_keep_their_voices() {
    let (mut p, bridge, _) = profile(true);
    arm(&mut p);
    p.handle(SEQ, &InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)));
    assert!(p.seq_recording());
    press(&mut p, btn(1));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "trig", "voice": 1, "velocity": 0.7})]);
}

#[test]
fn record_cannot_be_armed_before_the_pattern_is_known() {
    let (mut p, _, _) = profile(false);
    arm(&mut p);
    assert!(!p.seq_recording());
    assert_eq!(led(&p, ControlId::Nav(Nav::Record)), None);
}

/// #12: the PRK-4 panel can lock VCF on a held step whose trig is off (panel.html `swLock` leaves
/// `on` alone), so clearing that lock must still reset the step with `on:false`.
#[test]
fn vcf_lock_on_an_off_step_is_reset() {
    let old = Step { fixed: true, ..Step::default() };
    let reqs = Step::default().requests(old, 0, 2);
    assert_eq!(reqs, vec![json!({"type": "step", "voice": 1, "step": 3, "on": false})]);
    let mut with_cut = Step::default();
    with_cut.locks[0] = Some(0.5);
    let reqs = with_cut.requests(old, 0, 2);
    assert_eq!(reqs[0], json!({"type": "step", "voice": 1, "step": 3, "on": false}));
    assert_eq!(reqs.len(), 2, "{reqs:?}");
}

#[test]
fn second_step_tapped_after_a_turn_toggles() {
    // #5: hold A, turn, tap B (A still held): B's hold saw no gesture, so it toggles; A does not.
    let (mut p, bridge, _) = profile(true);
    p.handle(SEQ, &InputEvent::Pressed(btn(0)));
    p.handle(SEQ, &turn(0, 0, 1));
    bridge.borrow_mut().take_requests();
    tap(&mut p, 5);
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "step", "voice": 1, "step": 6, "on": true})]);
    p.handle(SEQ, &InputEvent::Released(btn(0)));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "A was turned: no toggle");
}

#[test]
fn step_held_through_a_turn_never_toggles() {
    // H16 rule kept: press A, press B, turn, release both: no toggle.
    let (mut p, bridge, _) = profile(true);
    p.handle(SEQ, &InputEvent::Pressed(btn(0)));
    p.handle(SEQ, &InputEvent::Pressed(btn(5)));
    p.handle(SEQ, &turn(0, 0, 1));
    bridge.borrow_mut().take_requests();
    p.handle(SEQ, &InputEvent::Released(btn(5)));
    p.handle(SEQ, &InputEvent::Released(btn(0)));
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn fast_pad_hits_keep_the_row_through_the_first_echo() {
    // #6: two pad hits before PRK-4 echoes the first; that echo must not revert the second.
    let (mut p, bridge, now) = profile(true);
    playhead(&mut p, &bridge, now, [2, -1, -1, -1]);
    arm(&mut p);
    press(&mut p, btn(0));
    playhead(&mut p, &bridge, now, [3, -1, -1, -1]);
    press(&mut p, btn(0));
    bridge.borrow_mut().take_requests();
    let mut steps: Vec<Value> = (0..16).map(|_| step_json(false, false)).collect();
    steps[2] = step_json(true, false);
    bridge.borrow_mut().push(pattern(1, steps));
    p.tick(now);
    press(&mut p, btn(8)); // accent pad, playhead still on step 4: already on, left alone
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "trig", "voice": 1, "velocity": 1.0})]);
}
