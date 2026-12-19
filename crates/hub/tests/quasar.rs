//! QUASAR-23 profile (H20b): `hello` accepted, page mapping as the approved mock-up, set/changed
//! round trip and voice triggers through a fake link bridge, mute and switch buttons; routing,
//! picker entry, Automatic and the settings file (H20c).

use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Rgb};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::choice::{self, Route, Target, for_instances, resolve};
use xl_control_hub::link::{Instance, LinkClient, write_frame};
use xl_control_hub::picker;
use xl_control_hub::prk4::{LinkBridge, SharedBridge};
use xl_control_hub::quasar::QuasarProfile;
use xl_control_hub::quasar::mapping::{Button, MIX, MOD, button, colour, param};

fn enc(row: u8, col: u8) -> ControlId {
    ControlId::Encoder { row, col }
}

fn btn(row: u8, col: u8) -> ControlId {
    ControlId::Button { row, col }
}

#[test]
fn quasar_hello_is_accepted() {
    let dir = std::env::temp_dir().join(format!("xlch-quasar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("1-1.sock");
    let listener = UnixListener::bind(&path).expect("bind");
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let hello = json!({"type": "hello", "v": 1, "plugin": "QUASAR-23", "version": "0.1", "pid": 1,
            "instance": 1, "track": null});
        write_frame(&mut stream, hello.to_string().as_bytes()).expect("hello");
    });
    let client = LinkClient::connect(&path).expect("QUASAR hello accepted");
    thread.join().expect("server");
    assert!(client.instance.is_quasar());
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
fn quasar_is_routed_listed_and_picked_automatically() {
    let list = [instance("1-1", "PRK-4"), instance("1-2", "DFAM COMPANION"), instance("1-3", "QUASAR-23")];
    assert_eq!(for_instances(Route::Prk4("1-3".into()), &list), Route::Quasar("1-3".into()));
    assert_eq!(for_instances(Route::Prk4("1-2".into()), &list), Route::Dfam("1-2".into()));
    let labels: Vec<String> = picker::entries(&list, false).into_iter().map(|e| e.label).collect();
    assert_eq!(labels[2], "QUASAR-23");
    // QUASAR alone: Automatic picks it.
    let only = [instance("1-3", "QUASAR-23")];
    let keys: Vec<String> = only.iter().map(|i| i.key.clone()).collect();
    assert_eq!(for_instances(resolve(None, &keys, None, false), &only), Route::Quasar("1-3".into()));
    // The settings file keeps the link-key form PRK-4 and DFAM use, so old files still load.
    let picked = Target::Prk4("1-3".into());
    assert_eq!(choice::parse(&choice::serialize(Some(&picked))), Some(picked));
}

#[test]
fn pages_place_the_params_as_the_mockup() {
    let p = |page, id| param(page, id);
    for page in 0..6 {
        assert_eq!(p(page, ControlId::Fader(0)).as_deref(), Some("bd.vol"));
        assert_eq!(p(page, ControlId::Fader(7)).as_deref(), Some("master.volume"));
        assert_eq!(button(page, btn(1, 2)), Some(Button::Trig(2)));
        assert_eq!(button(page, btn(1, 7)), Some(Button::Shift));
        assert_eq!(button(page, btn(1, 4)), None, "global Rec/Play has no param");
    }
    assert_eq!(p(MIX, enc(0, 1)).as_deref(), Some("bass.fx"));
    assert_eq!(p(MIX, enc(2, 6)).as_deref(), Some("shaos.freq"));
    assert_eq!(p(1, enc(0, 0)).as_deref(), Some("bd.k2a"));
    assert_eq!(p(1, enc(0, 4)), None, "BD k2b ext is a jack");
    assert_eq!(p(2, enc(0, 4)).as_deref(), Some("bass.shape"));
    assert_eq!(p(3, enc(0, 5)).as_deref(), Some("sd.amt"));
    assert_eq!(p(4, enc(1, 1)).as_deref(), Some("hht.rel"));
    assert_eq!(p(4, enc(2, 3)).as_deref(), Some("fx.clkmod"));
    assert_eq!(p(MOD, enc(0, 2)).as_deref(), Some("att1.knob"));
    assert_eq!(p(MOD, enc(2, 3)), None);
    assert_eq!(button(MIX, btn(0, 3)), Some(Button::Mute("hht.recplay")));
    assert_eq!(button(2, btn(0, 3)), Some(Button::Cycle("bass.recplay")));
    for mode in 0..3 {
        assert_eq!(button(2, btn(0, mode)), Some(Button::Select("bass.mode", usize::from(mode))));
    }
    assert_eq!(button(MOD, btn(0, 2)), Some(Button::Select("lfo.range", 2)));
    assert_eq!(button(MOD, btn(0, 7)), Some(Button::Cycle("clk.source")));
    assert_eq!(colour("bd.vol"), Rgb(0xe4, 0x00, 0x2b));
}

fn params() -> Value {
    let knob =
        |id: &str, value: f64| json!({"id": id, "name": id.to_uppercase(), "value": value, "text": "", "steps": 0});
    let switch =
        |id: &str, value: f64| json!({"id": id, "name": id.to_uppercase(), "value": value, "text": "", "steps": 3});
    json!({"type": "params", "params": [knob("bd.k2a", 0.5), knob("bd.vol", 0.8), switch("bd.recplay", 1.0),
        switch("lfo.range", 0.0)]})
}

fn linked() -> (QuasarProfile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = QuasarProfile::new(Rc::clone(&bridge));
    bridge.borrow_mut().push(params());
    let now = Instant::now();
    profile.tick(now);
    profile.enter(1);
    (profile, bridge, now)
}

#[test]
fn set_goes_out_changed_comes_back_and_buttons_trigger() {
    let (mut profile, bridge, now) = linked();
    profile.handle(1, &InputEvent::Relative { id: enc(0, 0), delta: 4 });
    let sets = bridge.borrow_mut().take_sets();
    assert_eq!(sets[0].0, "bd.k2a");
    assert!((sets[0].1 - (0.5 + 4.0 / 128.0)).abs() < 1e-9);
    bridge.borrow_mut().push(json!({"type": "changed", "id": "bd.k2a", "value": 0.9}));
    profile.tick(now);
    assert_eq!(bridge.borrow_mut().take_gets(), vec!["bd.k2a"]);
    bridge.borrow_mut().push(json!({"type": "value", "id": "bd.k2a", "value": 0.9, "text": "TUNE 9"}));
    profile.tick(now);
    profile.handle(1, &InputEvent::Touched { id: enc(0, 0), on: true });
    assert_eq!(profile.screen(1).lines(), vec!["QUASAR-23", "BD.K2A", "TUNE 9"]);

    profile.handle(1, &InputEvent::Pressed(btn(1, 1)));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "trig", "voice": 2, "velocity": 1.0})]);
    // MIX mute: PLAY -> MUTE.
    profile.handle(MIX, &InputEvent::Pressed(btn(0, 0)));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("bd.recplay".to_owned(), 0.5)]);
    profile.handle(MOD, &InputEvent::Pressed(btn(0, 2)));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("lfo.range".to_owned(), 1.0)]);
}

#[test]
fn home_line_names_the_page_and_leds_use_voice_colours() {
    let (mut profile, _, now) = linked();
    profile.tick(now);
    assert_eq!(profile.screen(MOD).lines(), vec!["QUASAR-23 > MOD (6/6)"]);
    let leds = profile.leds(1);
    assert!(leds.contains(&(btn(1, 0), Rgb(0xe4, 0x00, 0x2b))), "Trig BD is red");
    assert!(leds.iter().any(|(c, _)| *c == enc(0, 0)), "bd.k2a lit");
    assert!(!leds.iter().any(|(c, _)| *c == enc(0, 4)), "dark control stays dark");
}
