//! The app's boundary and view models: IPC validation, the status item menu, the mapping JSON and
//! the shared state the window reads.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use serde_json::json;
use tao::event::{Event, StartCause};
use xl_control_hub::choice::{Handback, Target};
use xl_control_hub::config::SNAPSHOT_LOG_LINES;
use xl_control_hub::settings::Settings;
use xl_control_hub_app::hub_thread::{self, Shared};
use xl_control_hub_app::ipc::{self, MAX_MESSAGE, RESTORE_CONFIRM_WINDOW, Request, RestoreGate};
use xl_control_hub_app::menu::{self, Entry};
use xl_control_hub_app::quit;
use xl_control_hub_app::settings_dialog::{DialogWorker, FileDialogs, ImportGate, Outcome};
use xl_control_hub_app::view::{REPUSH, UpdateFilter, mapping_json};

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
    assert_eq!(ipc::parse(r#"{"type":"restoreDefaultsRequest"}"#), Ok(Request::RestoreDefaultsRequest));
    assert_eq!(ipc::parse(r#"{"type":"restoreDefaults","confirm":true}"#), Ok(Request::RestoreDefaults));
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
        r#"{"type":"restoreDefaults"}"#,
        r#"{"type":"restoreDefaults","confirm":false}"#,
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
        "choices": [{"id": "auto", "label": "Automatic"}, {"id": "drums", "label": "LAUNCHCONTROL DRUMS"}, {"bad": 1}],
    });
    let entries =
        menu::entries(Some(&snapshot), None, &xl_control_hub_app::registry::with_fallback(Vec::new()), &|_| None);
    assert_eq!(entries[0], Entry::Info("Launch Control XL 3: connected · PRK-4".into()));
    let picks: Vec<_> = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Pick { id, checked, .. } => Some((id.as_str(), *checked)),
            _ => None,
        })
        .collect();
    assert_eq!(picks, vec![("pick:auto", false), ("launch:com.avocado.prk4", false), ("pick:drums", true)]);
    assert!(entries.contains(&Entry::Command { id: menu::QUIT, label: "Quit" }));
    assert_eq!(
        menu::entries(None, None, &xl_control_hub_app::registry::with_fallback(Vec::new()), &|_| None)[0],
        Entry::Info("Launch Control XL 3: starting…".into())
    );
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
    assert_eq!(pages.len(), 7);
    assert_eq!(pages[0]["name"], "SOUND");
    assert_eq!(pages[0]["controls"]["e0-0"], json!({"label": "TUNE", "colour": "#ff1818"}));
    assert_eq!(map["voices"], json!(["#ff1818", "#ff8000", "#a030ff", "#00e0ff"]));
    assert_eq!(pages[0]["shift"]["b0-0"]["label"], "◂ ALGO");
    assert_eq!(pages[6]["controls"]["f7"]["label"], "VOLUME");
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

#[test]
fn restore_defaults_needs_a_recent_request() {
    let now = Instant::now();
    let mut gate = RestoreGate::default();
    assert!(!gate.confirm(now), "no request yet");
    gate.request(now);
    assert!(gate.confirm(now + Duration::from_secs(5)));
    assert!(!gate.confirm(now + Duration::from_secs(6)), "a request is used up");
    gate.request(now);
    assert!(!gate.confirm(now + RESTORE_CONFIRM_WINDOW + Duration::from_secs(1)), "too late");
}

#[test]
fn navigation_stays_on_the_inline_page() {
    assert!(ipc::navigation_allowed("about:blank"));
    assert!(ipc::navigation_allowed("about:blank#voices"));
    for url in [
        "https://example.com",
        "http://localhost",
        "file:///etc/passwd",
        "data:text/html,x",
        "javascript:alert(1)",
        "about:blankx",
        "",
    ] {
        assert!(!ipc::navigation_allowed(url), "{url}");
    }
}

#[test]
fn unchanged_window_updates_are_skipped_but_repushed_after_a_while() {
    let now = Instant::now();
    let mut filter = UpdateFilter::default();
    assert!(filter.should_push("a", now));
    assert!(!filter.should_push("a", now + Duration::from_millis(100)));
    assert!(filter.should_push("b", now + Duration::from_millis(200)));
    assert!(filter.should_push("b", now + Duration::from_millis(200) + REPUSH));
    filter.reset();
    assert!(filter.should_push("b", now + Duration::from_millis(300) + REPUSH));
}

#[test]
fn a_stopped_session_shows_in_the_menu_and_window() {
    let mut shared = Shared::default();
    assert_eq!(shared.window_json()["stopped"], serde_json::Value::Null);
    shared.stop("boom");
    assert_eq!(shared.stopped(), Some("boom"));
    assert_eq!(shared.window_json()["stopped"], "boom");
    assert_eq!(
        menu::entries(None, shared.stopped(), &xl_control_hub_app::registry::with_fallback(Vec::new()), &|_| None)[0],
        Entry::Info("Hub stopped: boom".into())
    );
}

#[test]
fn panic_reasons_are_readable() {
    let payload = std::panic::catch_unwind(|| panic!("bad {}", 1)).unwrap_err();
    assert_eq!(hub_thread::panic_reason(payload.as_ref()), "bad 1");
    let payload = std::panic::catch_unwind(|| std::panic::panic_any(7_u8)).unwrap_err();
    assert_eq!(hub_thread::panic_reason(payload.as_ref()), "the session panicked");
}

#[test]
fn session_join_is_bounded() {
    let quick = std::thread::spawn(|| 3);
    assert_eq!(hub_thread::join_within(quick, Duration::from_secs(3)).map(Result::ok), Some(Some(3)));
    let slow = std::thread::spawn(|| std::thread::sleep(Duration::from_secs(2)));
    let start = Instant::now();
    assert!(hub_thread::join_within(slow, Duration::from_millis(50)).is_none());
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn every_quit_path_shuts_down() {
    let init: Event<'_, ()> = Event::NewEvents(StartCause::Init);
    assert!(!quit::must_shut_down(&init, true));
    assert!(quit::must_shut_down(&init, false), "menu, window and SIGTERM clear running");
    assert!(quit::must_shut_down(&Event::<()>::LoopDestroyed, true), "NSApplication terminate");
}

#[test]
fn ipc_settings_messages() {
    assert_eq!(ipc::parse(r#"{"type":"exportSettings"}"#), Ok(Request::ExportSettings));
    assert_eq!(ipc::parse(r#"{"type":"importSettings"}"#), Ok(Request::ImportSettings));
    assert_eq!(ipc::parse(r#"{"type":"importApply","confirm":true}"#), Ok(Request::ImportApply));
    assert_eq!(ipc::parse(r#"{"type":"importCancel"}"#), Ok(Request::ImportCancel));
    for bad in [r#"{"type":"importApply"}"#, r#"{"type":"importApply","confirm":"yes"}"#, r#"{"type":"importFile"}"#] {
        assert!(ipc::parse(bad).is_err(), "{bad}");
    }
}

/// Fake panels: fixed answers, no AppKit.
struct FakeDialogs(Option<PathBuf>);

impl FileDialogs for FakeDialogs {
    fn save_path(&self) -> Option<PathBuf> {
        self.0.clone()
    }
    fn open_path(&self) -> Option<PathBuf> {
        self.0.clone()
    }
}

fn run(worker_path: Option<PathBuf>, job: impl FnOnce(&DialogWorker, mpsc::Sender<Outcome>) -> bool) -> Outcome {
    let worker = DialogWorker::new(Arc::new(FakeDialogs(worker_path)));
    let (tx, rx) = mpsc::channel();
    assert!(job(&worker, tx));
    rx.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
fn dialog_worker_exports_imports_and_refuses() {
    let dir = std::env::temp_dir().join(format!("xlch-app-dialog-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("s.json");
    let current = Settings { choice: Some(Target::Drums), macros: None };
    let out = run(Some(path.clone()), |w, tx| w.export(current.clone(), move |o| tx.send(o).unwrap()));
    assert_eq!(out, Outcome::Exported(path.clone()));
    let out = run(Some(path.clone()), |w, tx| w.import(move |o| tx.send(o).unwrap()));
    assert_eq!(out, Outcome::Import { path: path.clone(), settings: Box::new(current) });
    std::fs::write(&path, "{\"format\":\"x\"}").unwrap();
    let out = run(Some(path), |w, tx| w.import(move |o| tx.send(o).unwrap()));
    assert!(matches!(out, Outcome::ImportFailed(e) if e.starts_with("import refused")));
    assert_eq!(run(None, |w, tx| w.import(move |o| tx.send(o).unwrap())), Outcome::Cancelled);
}

#[test]
fn import_gate_applies_only_a_held_import_once() {
    let mut gate = ImportGate::default();
    assert_eq!(gate.confirm(), None);
    gate.hold(Settings { choice: None, macros: None });
    assert_eq!(gate.confirm(), Some(Settings { choice: None, macros: None }));
    assert_eq!(gate.confirm(), None);
    gate.hold(Settings { choice: None, macros: None });
    gate.cancel();
    assert_eq!(gate.confirm(), None);
}

/// Panels that panic: the worker must free itself and report a failure, not lock the dialogs.
struct PanickingDialogs;

impl FileDialogs for PanickingDialogs {
    fn save_path(&self) -> Option<PathBuf> {
        panic!("panel crashed")
    }
    fn open_path(&self) -> Option<PathBuf> {
        panic!("panel crashed")
    }
}

#[test]
fn dialog_worker_survives_a_panicking_panel() {
    let worker = DialogWorker::new(Arc::new(PanickingDialogs));
    let (tx, rx) = mpsc::channel();
    assert!(worker.export(Settings { choice: None, macros: None }, move |o| tx.send(o).unwrap()));
    assert!(matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Outcome::ExportFailed(_)));
    let (tx, rx) = mpsc::channel();
    assert!(worker.import(move |o| tx.send(o).unwrap()), "busy flag must be cleared");
    assert!(matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), Outcome::ImportFailed(_)));
}
