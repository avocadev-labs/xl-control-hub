//! LIRA-8 profile (plan L2): `hello` accepted and routed, VOICES/MOD mapping as the v2 mock-up,
//! set/changed round trip through a fake link bridge, soft takeover, LEDs, preset event, and the
//! OLED notes for Track ◂ ▸ and the later (L4-L6) controls; voices (plan L3b): touch, latch, LEDs from
//! the `voices` event, SHIFT fine tune, FUNC B hold-all, release on leave and an older LIRA-8.

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use avocado_hal::{ControlId, InputEvent, Nav, Rgb};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::choice::{self, Route, Target, for_instances, resolve};
use xl_control_hub::link::{Instance, LinkClient, write_frame};
use xl_control_hub::lira::mapping::{Group, MOD, VOICES, colour, control};
use xl_control_hub::lira::voices::{IDLE, LATCHED, SOUNDING};
use xl_control_hub::lira::{LATER_NOTE, LiraProfile, PRESET_NOTE, VOICES_NOTE};
use xl_control_hub::picker;
use xl_control_hub::prk4::{LinkBridge, SharedBridge};
use xl_control_hub::runner;

fn enc(row: u8, col: u8) -> ControlId {
    ControlId::Encoder { row, col }
}

fn btn(row: u8, col: u8) -> ControlId {
    ControlId::Button { row, col }
}

fn fader(col: u8, value: f32) -> InputEvent {
    InputEvent::Absolute { id: ControlId::Fader(col), value, raw: 0 }
}

#[test]
fn lira_hello_is_accepted() {
    let dir = std::env::temp_dir().join(format!("xlch-lira-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("1-1.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        // LIRA-8-rs `link/protocol.rs` hello, verbatim fields.
        let hello = json!({"type": "hello", "v": 1, "plugin": "LIRA-8", "version": "0.3.0", "pid": 1,
            "instance": 1, "track": null});
        write_frame(&mut stream, hello.to_string().as_bytes()).expect("hello");
    });
    let client = LinkClient::connect(&path).expect("LIRA-8 hello accepted");
    thread.join().expect("server");
    assert!(client.instance.is_lira());
    let _ = std::fs::remove_dir_all(&dir);
}

fn instance(key: &str, plugin: &str) -> Instance {
    Instance {
        key: key.into(),
        path: PathBuf::from(format!("/tmp/{key}.sock")),
        pid: 42,
        instance: 1,
        track: None,
        version: "0.1".into(),
        plugin: plugin.into(),
    }
}

#[test]
fn lira_is_routed_listed_and_older_indices_stay() {
    let list = [
        instance("1-1", "PRK-4"),
        instance("1-2", "DFAM COMPANION"),
        instance("1-3", "QUASAR-23"),
        instance("1-4", "LIRA-8"),
    ];
    assert_eq!(for_instances(Route::Prk4("1-4".into()), &list), Route::Lira("1-4".into()));
    assert_eq!(for_instances(Route::Prk4("1-3".into()), &list), Route::Quasar("1-3".into()));
    assert_eq!(for_instances(Route::Prk4("1-2".into()), &list), Route::Dfam("1-2".into()));
    assert_eq!(for_instances(Route::Prk4("1-1".into()), &list), Route::Prk4("1-1".into()));
    let labels: Vec<String> = picker::entries(&list, false).into_iter().map(|e| e.label).collect();
    assert!(labels.contains(&"LIRA-8".to_owned()));
    let only = [instance("1-4", "LIRA-8")];
    let keys: Vec<String> = only.iter().map(|i| i.key.clone()).collect();
    assert_eq!(for_instances(resolve(None, &keys, None, false), &only), Route::Lira("1-4".into()));
    let picked = Target::Prk4("1-4".into());
    assert_eq!(choice::parse(&choice::serialize(Some(&picked))), Some(picked));
    assert_eq!(
        [runner::ECHO, runner::PRK4, runner::DRUMS, runner::DFAM, runner::QUASAR, runner::LIRA],
        [0, 1, 2, 3, 4, 5]
    );
}

#[test]
fn pages_place_the_params_as_the_mockup() {
    let ids = |page, id| control(page, id).map(|c| c.ids.to_vec());
    for page in [VOICES, MOD] {
        assert_eq!(ids(page, enc(0, 0)), Some(vec!["tune-1"]));
        assert_eq!(ids(page, enc(1, 3)), Some(vec!["mod-34"]));
        assert_eq!(ids(page, enc(2, 1)), Some(vec!["hold-1234"]));
        assert_eq!(ids(page, enc(2, 7)), Some(vec!["dst-mix"]));
        assert_eq!(ids(page, ControlId::Fader(0)), Some(vec!["time-1"]));
        assert_eq!(ids(page, ControlId::Fader(6)), Some(vec!["hold-1234", "hold-5678"]), "DRONE = both HOLDs");
        assert_eq!(ids(page, ControlId::Fader(7)), Some(vec!["vol"]));
        assert_eq!(control(page, btn(0, 0)), None, "voice triggers are L3");
    }
    assert_eq!(ids(VOICES, btn(1, 0)), Some(vec!["fast-12"]));
    assert_eq!(ids(VOICES, btn(1, 7)), Some(vec!["link"]));
    assert_eq!(ids(MOD, btn(1, 2)), Some(vec!["source-56"]));
    assert_eq!(ids(MOD, btn(1, 5)), Some(vec!["del-mod"]));
    assert_eq!(control(MOD, enc(1, 0)).map(|c| c.label), Some("SHARP 1-2"));
    assert_eq!(colour(Group::Voice), Rgb(0xe8, 0xa3, 0x3d));
}

fn params() -> Value {
    let knob = |id: &str, value: f64| json!({"id": id, "name": id, "value": value, "text": "64", "steps": null});
    let switch =
        |id: &str, value: f64, steps: u64| json!({"id": id, "name": id, "value": value, "text": "", "steps": steps});
    json!({"type": "params", "params": [knob("tune-1", 0.5), knob("time-1", 0.5), knob("hold-1234", 0.2),
        knob("hold-5678", 0.4), switch("fast-12", 1.0, 2), switch("source-12", 0.0, 3)]})
}

fn linked() -> (LiraProfile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = LiraProfile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(params());
    let now = Instant::now();
    profile.tick(now);
    profile.enter(VOICES);
    (profile, bridge, now)
}

#[test]
fn set_goes_out_and_changed_comes_back() {
    let (mut profile, bridge, now) = linked();
    profile.handle(VOICES, &InputEvent::Relative { id: enc(0, 0), delta: 4 });
    let sets = bridge.borrow_mut().take_sets();
    assert_eq!(sets[0].0, "tune-1");
    assert!((sets[0].1 - (0.5 + 4.0 / 128.0)).abs() < 1e-9);
    bridge.borrow_mut().push(json!({"type": "changed", "id": "tune-1", "value": 0.9}));
    profile.tick(now);
    assert_eq!(bridge.borrow_mut().take_gets(), vec!["tune-1"]);
    bridge.borrow_mut().push(json!({"type": "value", "id": "tune-1", "value": 0.9, "text": "114"}));
    profile.tick(now);
    profile.handle(VOICES, &InputEvent::Touched { id: enc(0, 0), on: true });
    assert_eq!(profile.screen(VOICES).lines(), vec!["LIRA-8", "TUNE 1", "114"]);
    // Switches: a toggle flips, a 3-way steps on.
    profile.handle(VOICES, &InputEvent::Pressed(btn(1, 0)));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("fast-12".to_owned(), 0.0)]);
    profile.handle(MOD, &InputEvent::Pressed(btn(1, 0)));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("source-12".to_owned(), 0.5)]);
}

#[test]
fn faders_take_over_softly_and_drone_moves_both_holds() {
    let (mut profile, bridge, _) = linked();
    profile.handle(VOICES, &fader(0, 0.9));
    assert!(bridge.borrow_mut().take_sets().is_empty(), "far from 0.5: not caught");
    profile.handle(VOICES, &fader(0, 0.5));
    profile.handle(VOICES, &fader(0, 0.6));
    assert_eq!(bridge.borrow_mut().take_sets().last().map(|s| s.0.clone()), Some("time-1".to_owned()));
    profile.handle(VOICES, &fader(6, 0.2));
    profile.handle(VOICES, &fader(6, 0.3));
    let sets = bridge.borrow_mut().take_sets();
    let ids: Vec<&str> = sets.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(ids, vec!["hold-1234", "hold-5678"]);
}

#[test]
fn leds_follow_the_mockup_colours() {
    let (profile, _, _) = linked();
    let leds = profile.leds(VOICES);
    let lit = |c| leds.iter().find(|(id, _)| *id == c).map(|(_, rgb)| *rgb);
    assert_eq!(lit(enc(0, 0)), Some(colour(Group::Voice).scaled(0.575)));
    assert_eq!(lit(btn(1, 0)), Some(colour(Group::Switch)), "FAST 1-2 on: full pink");
    assert_eq!(lit(btn(0, 0)), Some(IDLE), "voice idle: dim amber");
    assert_eq!(lit(enc(1, 0)), None, "param not listed: dark");
    let mod_leds = profile.leds(MOD);
    assert!(mod_leds.contains(&(btn(1, 0), colour(Group::Switch).scaled(0.25))), "SOURCE at PAIR: dim");
}

#[test]
fn preset_event_relists_and_notes_show_on_oled() {
    let (mut profile, bridge, now) = linked();
    let later = now + Duration::from_secs(2);
    bridge.borrow_mut().push(json!({"type": "preset", "rev": 3, "name": "01 Swamp Choir"}));
    profile.tick(later);
    assert!(bridge.borrow_mut().take_relist());
    assert_eq!(profile.screen(MOD).lines(), vec!["LIRA-8 ORIG MOD 01 Swamp Choir"]);
    profile.handle(VOICES, &InputEvent::Pressed(ControlId::Nav(Nav::TrackNext)));
    assert_eq!(profile.screen(VOICES).lines(), vec![PRESET_NOTE]);
    profile.handle(VOICES, &InputEvent::Pressed(ControlId::Nav(Nav::FunctionA)));
    assert_eq!(profile.screen(VOICES).lines(), vec![LATER_NOTE]);
}

fn press(profile: &mut LiraProfile, id: ControlId) {
    profile.handle(VOICES, &InputEvent::Pressed(id));
}

fn release(profile: &mut LiraProfile, id: ControlId) {
    profile.handle(VOICES, &InputEvent::Released(id));
}

const SHIFT: ControlId = ControlId::Nav(Nav::Shift);
const FUNC_B: ControlId = ControlId::Nav(Nav::FunctionB);

#[test]
fn voice_press_and_release_send_touch() {
    let (mut profile, bridge, _) = linked();
    press(&mut profile, btn(0, 2));
    release(&mut profile, btn(0, 2));
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(
        sent,
        vec![json!({"type": "touch", "voice": 3, "on": true}), json!({"type": "touch", "voice": 3, "on": false}),]
    );
}

#[test]
fn shift_press_toggles_a_latch() {
    let (mut profile, bridge, _) = linked();
    press(&mut profile, SHIFT);
    press(&mut profile, btn(0, 0));
    release(&mut profile, btn(0, 0));
    press(&mut profile, btn(0, 0));
    release(&mut profile, SHIFT);
    release(&mut profile, btn(0, 0));
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(
        sent,
        vec![
            json!({"type": "touch", "voice": 1, "on": true, "latch": true}),
            json!({"type": "touch", "voice": 1, "on": false, "latch": true}),
        ]
    );
}

#[test]
fn voice_leds_follow_the_voices_event() {
    let (mut profile, bridge, now) = linked();
    let mut on = [false; 8];
    let mut latched = [false; 8];
    on[0] = true;
    on[1] = true;
    latched[1] = true;
    bridge.borrow_mut().push(json!({"type": "voices", "on": on, "latched": latched}));
    profile.tick(now);
    let leds = profile.leds(VOICES);
    let lit = |c| leds.iter().find(|(id, _)| *id == c).map(|(_, rgb)| *rgb);
    assert_eq!(lit(btn(0, 0)), Some(SOUNDING));
    assert_eq!(lit(btn(0, 1)), Some(LATCHED));
    assert_eq!(lit(btn(0, 2)), Some(IDLE));
    assert_eq!(SOUNDING, Rgb(0xff, 0xd8, 0x4a));
    assert_eq!(LATCHED, Rgb(0x4c, 0xaf, 0x50));
}

#[test]
fn shift_turns_tune_ten_times_finer() {
    let (mut profile, bridge, _) = linked();
    press(&mut profile, SHIFT);
    profile.handle(VOICES, &InputEvent::Relative { id: enc(0, 0), delta: 4 });
    let sets = bridge.borrow_mut().take_sets();
    assert!((sets[0].1 - (0.5 + 4.0 / 128.0 / 10.0)).abs() < 1e-9);
    release(&mut profile, SHIFT);
    profile.handle(VOICES, &InputEvent::Relative { id: enc(0, 0), delta: 4 });
    let sets = bridge.borrow_mut().take_sets();
    assert!((sets[0].1 - (0.5 + 4.0 / 1280.0 + 4.0 / 128.0)).abs() < 1e-9);
}

#[test]
fn func_b_holds_all_and_shift_func_b_releases_latches() {
    let (mut profile, bridge, _) = linked();
    press(&mut profile, FUNC_B);
    release(&mut profile, FUNC_B);
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "hold_all", "on": true}), json!({"type": "hold_all", "on": false}),]
    );
    press(&mut profile, SHIFT);
    press(&mut profile, FUNC_B);
    release(&mut profile, FUNC_B);
    let sent = bridge.borrow_mut().take_requests();
    let expected: Vec<Value> =
        (1..=8).map(|v| json!({"type": "touch", "voice": v, "on": false, "latch": true})).collect();
    assert_eq!(sent, expected);
}

#[test]
fn leaving_releases_momentary_touches_and_hold_all_but_keeps_latches() {
    let (mut profile, bridge, _) = linked();
    press(&mut profile, btn(0, 4));
    press(&mut profile, FUNC_B);
    press(&mut profile, SHIFT);
    press(&mut profile, btn(0, 6));
    bridge.borrow_mut().take_requests();
    profile.leave();
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "touch", "voice": 5, "on": false}), json!({"type": "hold_all", "on": false}),]
    );
    // Buttons let go after leaving send nothing more.
    release(&mut profile, btn(0, 4));
    release(&mut profile, FUNC_B);
    assert!(bridge.borrow_mut().take_requests().is_empty());
}

#[test]
fn older_lira8_error_shows_the_note_once_and_the_rest_works() {
    let (mut profile, bridge, now) = linked();
    press(&mut profile, btn(0, 0));
    let request = bridge.borrow_mut().take_requests().remove(0);
    let error = json!({"type": "error", "message": "unknown request touch", "request": request});
    bridge.borrow_mut().push(error.clone());
    profile.tick(now);
    assert_eq!(profile.screen(VOICES).lines(), vec![VOICES_NOTE]);
    release(&mut profile, btn(0, 0));
    press(&mut profile, btn(0, 1));
    press(&mut profile, FUNC_B);
    assert!(bridge.borrow_mut().take_requests().is_empty(), "no more voice requests");
    profile.tick(now + Duration::from_secs(5));
    bridge.borrow_mut().push(error);
    profile.tick(now + Duration::from_secs(5));
    assert_ne!(profile.screen(VOICES).lines(), vec![VOICES_NOTE], "shown once");
    profile.handle(VOICES, &InputEvent::Relative { id: enc(0, 0), delta: 1 });
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1, "knobs still work");
}
