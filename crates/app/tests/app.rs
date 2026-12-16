//! The app's boundary and view models: IPC validation, the status item menu, the mapping JSON and
//! the shared state the window reads.

use serde_json::json;
use xl_control_hub::choice::{Handback, Target};
use xl_control_hub::config::SNAPSHOT_LOG_LINES;
use xl_control_hub_app::hub_thread::Shared;
use xl_control_hub_app::ipc::{self, MAX_MESSAGE, Request};
use xl_control_hub_app::menu::{self, Entry};
use xl_control_hub_app::view::mapping_json;

#[test]
fn ipc_accepts_valid_messages() {
    assert_eq!(ipc::parse(r#"{"type":"pick","choice":"auto"}"#), Ok(Request::Pick(None)));
    assert_eq!(
        ipc::parse(r#"{"type":"pick","choice":"prk4:12-0"}"#),
        Ok(Request::Pick(Some(Target::Prk4("12-0".into()))))
    );
    assert_eq!(
        ipc::parse(r#"{"type":"pick","choice":"ableton"}"#),
        Ok(Request::Pick(Some(Target::Handback(Handback::Ableton))))
    );
    assert_eq!(ipc::parse(r#"{"type":"restoreDefaults"}"#), Ok(Request::RestoreDefaults));
    assert_eq!(ipc::parse(r#"{"type":"hide"}"#), Ok(Request::Hide));
    assert_eq!(ipc::parse(r#"{"type":"quit"}"#), Ok(Request::Quit));
}

#[test]
fn ipc_rejects_anything_else() {
    for bad in [
        "",
        "not json",
        "[]",
        r#"{"type":5}"#,
        r#"{"type":"pick"}"#,
        r#"{"type":"pick","choice":"prk4:../../etc"}"#,
        r#"{"type":"pick","choice":"prk4:12"}"#,
        r#"{"type":"pick","choice":7}"#,
        r#"{"type":"eval","code":"x"}"#,
    ] {
        assert!(ipc::parse(bad).is_err(), "accepted {bad:?}");
    }
    let long = format!(r#"{{"type":"hide","pad":"{}"}}"#, "x".repeat(MAX_MESSAGE));
    assert!(ipc::parse(&long).is_err());
}

#[test]
fn menu_lists_choices_with_the_current_one_checked() {
    let snapshot = json!({
        "connected": true, "handedBack": null, "profile": "PRK-4", "choice": "drums",
        "choices": [{"id": "auto", "label": "Automatic"}, {"id": "drums", "label": "AVOCADO DRUMS"}, {"bad": 1}],
    });
    let entries = menu::entries(Some(&snapshot));
    assert_eq!(entries[0], Entry::Info("Launch Control XL 3: connected · PRK-4".into()));
    let picks: Vec<_> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Pick { id, checked, .. } => Some((id.as_str(), *checked)),
            _ => None,
        })
        .collect();
    assert_eq!(picks, vec![("pick:auto", false), ("pick:drums", true)]);
    assert!(entries.contains(&Entry::Command { id: menu::QUIT, label: "Quit" }));
    assert_eq!(menu::entries(None)[0], Entry::Info("Launch Control XL 3: starting…".into()));
    let handed = json!({"connected": false, "handedBack": "ABLETON LIVE", "profile": "Echo"});
    assert_eq!(menu::device_line(Some(&handed)), "Launch Control XL 3: handed back to ABLETON LIVE");
}

#[test]
fn icon_is_the_declared_size() {
    let (w, h) = menu::ICON_SIZE;
    let rgba = menu::icon_rgba();
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    assert!(rgba.chunks(4).any(|p| p[3] == 255));
}

#[test]
fn mapping_json_has_every_page_with_labels_and_colours() {
    let map = mapping_json();
    let pages = map["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 6);
    assert_eq!(pages[0]["name"], "SOUND");
    assert_eq!(pages[0]["controls"]["e0-0"], json!({"label": "TUNE", "colour": "#ff7a1a"}));
    assert_eq!(pages[0]["shift"]["b0-0"]["label"], "◂ ALGO");
    assert_eq!(pages[5]["controls"]["f7"]["label"], "VOLUME");
}

#[test]
fn shared_state_keeps_recent_lines_and_the_latest_snapshot() {
    let mut shared = Shared::default();
    assert!(shared.window_json()["snapshot"].is_null());
    for i in 0..SNAPSHOT_LOG_LINES + 5 {
        shared.status(&format!("line {i}"));
    }
    shared.error("boom");
    shared.publish(json!({"connected": true}));
    let window = shared.window_json();
    assert_eq!(window["log"].as_array().unwrap().len(), SNAPSHOT_LOG_LINES);
    assert_eq!(window["errors"], json!(["boom"]));
    assert_eq!(window["snapshot"]["connected"], true);
}
