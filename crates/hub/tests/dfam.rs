//! DFAM Companion profile (H19b): selection by `hello`, page mapping, set/changed round trip
//! through a fake link bridge, the one-step playhead, and EXTERNAL's hand-set marker.

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{Bitmap, ControlId, InputEvent, Nav, Rgb};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::choice::{Route, for_instances};
use xl_control_hub::dfam::DfamProfile;
use xl_control_hub::dfam::mapping::{Button, PANEL, STEPS, button, param};
use xl_control_hub::link::{Instance, LinkClient, write_frame};
use xl_control_hub::picker;
use xl_control_hub::prk4::{LinkBridge, SharedBridge};

fn enc(row: u8, col: u8) -> ControlId {
    ControlId::Encoder { row, col }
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
fn dfam_hello_is_accepted_and_selects_the_dfam_profile() {
    let dir = std::env::temp_dir().join(format!("xlch-dfam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("1-1.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let hello = json!({"type": "hello", "v": 1, "plugin": "DFAM COMPANION", "version": "0.4", "pid": 1,
            "instance": 1, "track": null});
        write_frame(&mut stream, hello.to_string().as_bytes()).expect("hello");
    });
    let client = LinkClient::connect(&path).expect("DFAM hello accepted");
    thread.join().expect("server");
    assert!(client.instance.is_dfam());
    let list = [instance("1-1", "PRK-4"), instance("1-2", "DFAM COMPANION")];
    assert_eq!(for_instances(Route::Prk4("1-2".into()), &list), Route::Dfam("1-2".into()));
    assert_eq!(for_instances(Route::Prk4("1-1".into()), &list), Route::Prk4("1-1".into()));
    let labels: Vec<String> = picker::entries(&list, false).into_iter().map(|e| e.label).collect();
    assert_eq!(labels[1], "DFAM COMPANION");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pages_place_the_panel_and_the_steps_as_the_mockup() {
    let p = |page, id| param(page, id);
    assert_eq!(p(PANEL, enc(0, 0)).as_deref(), Some("vco_decay"));
    assert_eq!(p(PANEL, enc(0, 7)).as_deref(), Some("tempo"));
    assert_eq!(p(PANEL, enc(1, 3)).as_deref(), Some("vcf_cutoff"));
    assert_eq!(p(PANEL, enc(1, 7)).as_deref(), Some("vca_decay"));
    assert_eq!(p(PANEL, enc(2, 4)).as_deref(), Some("pitch_5"));
    assert_eq!(p(PANEL, ControlId::Fader(0)).as_deref(), Some("velocity_1"));
    assert_eq!(p(STEPS, enc(0, 2)).as_deref(), Some("pitch_3"));
    assert_eq!(p(STEPS, enc(1, 7)).as_deref(), Some("velocity_8"));
    assert_eq!(p(STEPS, enc(2, 7)).as_deref(), Some("volume"));
    assert_eq!(p(STEPS, enc(2, 0)), None, "PITCH ROW is not on the link");
    assert_eq!(p(STEPS, ControlId::Fader(7)).as_deref(), Some("pitch_8"));
    assert_eq!(button(ControlId::Button { row: 0, col: 3 }), Some(Button::Step(3)));
    assert_eq!(button(ControlId::Button { row: 1, col: 3 }), Some(Button::Switch("seq_pitch_mod")));
    assert_eq!(button(ControlId::Button { row: 1, col: 6 }), Some(Button::Trigger));
}

fn params() -> Value {
    let mut list = vec![
        json!({"id": "vco_decay", "name": "VCO DECAY", "value": 0.25, "text": "2.50", "steps": null}),
        json!({"id": "tempo", "name": "TEMPO", "value": 0.35, "text": "3.53", "steps": null}),
        json!({"id": "vcf_mode", "name": "VCF", "value": 1.0, "text": "LP", "steps": 2}),
    ];
    for n in 1..=8 {
        list.push(json!({"id": format!("pitch_{n}"), "name": format!("PITCH {n}"), "value": 0.5, "text": "+0.0 V", "steps": null}));
        list.push(json!({"id": format!("velocity_{n}"), "name": format!("VELOCITY {n}"), "value": f64::from(n) / 10.0, "text": "", "steps": null}));
    }
    json!({"type": "params", "params": list})
}

fn linked() -> (DfamProfile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = DfamProfile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(params());
    let now = Instant::now();
    profile.tick(now);
    profile.enter(PANEL);
    (profile, bridge, now)
}

fn turn(profile: &mut DfamProfile, page: usize, id: ControlId, delta: i16) {
    profile.handle(page, &InputEvent::Relative { id, delta });
}

#[test]
fn set_goes_out_and_changed_comes_back() {
    let (mut profile, bridge, now) = linked();
    turn(&mut profile, PANEL, enc(0, 0), 4);
    let sets = bridge.borrow_mut().take_sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].0, "vco_decay");
    assert!((sets[0].1 - (0.25 + 4.0 / 128.0)).abs() < 1e-9);
    // Another source moves it: the value follows, and the text is read again.
    bridge.borrow_mut().push(json!({"type": "changed", "id": "vco_decay", "value": 0.9}));
    profile.tick(now);
    assert_eq!(bridge.borrow_mut().take_gets(), vec!["vco_decay"]);
    bridge.borrow_mut().push(json!({"type": "value", "id": "vco_decay", "value": 0.9, "text": "9.00"}));
    profile.tick(now);
    profile.handle(PANEL, &InputEvent::Touched { id: enc(0, 0), on: true });
    assert_eq!(profile.screen(PANEL).lines(), vec!["DFAM", "VCO DECAY", "9.00"]);
    // A switch steps through the Companion's choice count.
    profile.handle(PANEL, &InputEvent::Pressed(ControlId::Button { row: 1, col: 4 }));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("vcf_mode".to_owned(), 0.0)]);
}

#[test]
fn control_all_and_held_steps_move_several_steps() {
    let (mut profile, bridge, _) = linked();
    profile.handle(PANEL, &InputEvent::Pressed(ControlId::Nav(Nav::FunctionB)));
    turn(&mut profile, PANEL, enc(2, 0), 1);
    assert_eq!(bridge.borrow_mut().take_sets().len(), 8, "all eight pitches");
    profile.handle(PANEL, &InputEvent::Released(ControlId::Nav(Nav::FunctionB)));
    profile.handle(STEPS, &InputEvent::Pressed(ControlId::Button { row: 0, col: 1 }));
    profile.handle(STEPS, &InputEvent::Pressed(ControlId::Button { row: 0, col: 5 }));
    turn(&mut profile, STEPS, enc(1, 0), 1);
    let ids: Vec<String> = bridge.borrow_mut().take_sets().into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, vec!["velocity_2", "velocity_6"]);
}

#[test]
fn playhead_reads_one_step_and_lights_its_button() {
    let (mut profile, bridge, now) = linked();
    bridge.borrow_mut().push(json!({"type": "playhead", "pos": [3]}));
    profile.tick(now);
    assert_eq!(profile.playhead(), Some(3));
    let leds = profile.leds(PANEL);
    assert!(leds.contains(&(ControlId::Button { row: 0, col: 3 }, Rgb::WHITE)));
    bridge.borrow_mut().push(json!({"type": "playhead", "pos": [-1]}));
    profile.tick(now);
    assert_eq!(profile.playhead(), None);
    let mut bitmap = Bitmap::new(128, 64);
    profile.draw(PANEL, &mut bitmap, true);
}

#[test]
fn external_marks_knobs_set_by_hand_but_not_tempo() {
    let (mut profile, bridge, now) = linked();
    bridge.borrow_mut().push(json!({"type": "status", "playing": false, "clock": "internal", "mode": "external",
        "hand_set": true, "bpm": null}));
    profile.tick(now);
    profile.handle(PANEL, &InputEvent::Touched { id: enc(0, 0), on: true });
    assert_eq!(profile.screen(PANEL).lines()[0], "EXT: SET BY HAND");
    profile.handle(PANEL, &InputEvent::Touched { id: enc(0, 7), on: true });
    assert_eq!(profile.screen(PANEL).lines()[0], "DFAM");
    // The Companion keeps the patch sheet, so the set still goes out (mock-up: the Hub edits the sheet).
    turn(&mut profile, PANEL, enc(0, 0), 1);
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1);
}
