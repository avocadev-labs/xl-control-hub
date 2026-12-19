//! Instrument picker state machine, the remembered-choice file, and how a choice overrides the
//! automatic order.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use avocado_hal::{ControlId, InputEvent, Nav};
use xl_control_hub::choice::{self, Handback, Route, Target};
use xl_control_hub::config::PICKER_TIMEOUT;
use xl_control_hub::link::Instance;
use xl_control_hub::picker::{self, Outcome, Picker};

fn instance(key: &str, track: Option<&str>) -> Instance {
    Instance {
        key: key.into(),
        path: PathBuf::from(format!("/tmp/{key}.sock")),
        pid: 42,
        instance: 1,
        track: track.map(Into::into),
        version: "1".into(),
        plugin: "PRK-4".into(),
    }
}

fn press(nav: Nav) -> InputEvent {
    InputEvent::Pressed(ControlId::Nav(nav))
}

fn open_picker(drums_up: bool) -> (Picker, Instant) {
    let mut picker = Picker::default();
    picker.set_entries(picker::entries(&[instance("42-1", Some("Drums A")), instance("42-2", None)], drums_up));
    let now = Instant::now();
    picker.open(None, now);
    (picker, now)
}

#[test]
fn lists_instances_drums_then_handbacks() {
    let labels: Vec<String> = picker::entries(&[instance("42-1", Some("Drums A")), instance("42-2", None)], true)
        .into_iter()
        .map(|e| e.label)
        .collect();
    assert_eq!(labels, ["PRK-4 \"Drums A\"", "PRK-4 pid 42", "LAUNCHCONTROL DRUMS", "ABLETON LIVE", "GENERIC MIDI"]);
    let without_drums = picker::entries(&[], false);
    assert_eq!(without_drums.len(), 2, "AVOCADO DRUMS is listed only while its link is up");
}

#[test]
fn labels_are_ascii_and_fit_one_row() {
    let entry = picker::Entry::prk4(&instance("42-1", Some("Très long track name über alles")));
    assert!(entry.label.is_ascii());
    assert!(entry.label.len() <= 21);
}

#[test]
fn encoder_and_buttons_move_within_bounds_and_select() {
    let (mut picker, now) = open_picker(true);
    assert_eq!(picker.handle(&press(Nav::PageUp), now), Outcome::None);
    assert_eq!(picker.cursor().map(|e| e.target.clone()), Some(Target::Prk4("42-1".into())));
    picker.handle(&InputEvent::Relative { id: ControlId::Encoder { row: 0, col: 0 }, delta: 5 }, now);
    picker.handle(&press(Nav::TrackNext), now);
    picker.handle(&press(Nav::PageDown), now);
    picker.handle(&press(Nav::PageDown), now);
    picker.handle(&press(Nav::PageDown), now);
    assert_eq!(picker.handle(&press(Nav::Play), now), Outcome::Selected(Target::Handback(Handback::Generic)));
    assert!(!picker.is_open());
}

#[test]
fn grid_button_selects() {
    let (mut picker, now) = open_picker(false);
    let got = picker.handle(&InputEvent::Pressed(ControlId::Button { row: 1, col: 3 }), now);
    assert_eq!(got, Outcome::Selected(Target::Prk4("42-1".into())));
}

#[test]
fn times_out_without_input_and_input_extends_it() {
    let (mut picker, now) = open_picker(false);
    let later = now + PICKER_TIMEOUT - Duration::from_millis(1);
    picker.handle(&press(Nav::PageDown), later);
    picker.tick(now + PICKER_TIMEOUT);
    assert!(picker.is_open(), "input restarts the timeout");
    picker.tick(later + PICKER_TIMEOUT);
    assert!(!picker.is_open());
    assert_eq!(picker.handle(&press(Nav::Play), later), Outcome::None, "closed picker ignores input");
}

#[test]
fn opens_on_current_and_keeps_cursor_when_list_changes() {
    let mut picker = Picker::default();
    picker.set_entries(picker::entries(&[instance("42-1", None), instance("42-2", None)], true));
    picker.open(Some(&Target::Drums), Instant::now());
    assert_eq!(picker.cursor().map(|e| e.target.clone()), Some(Target::Drums));
    picker.set_entries(picker::entries(&[instance("42-2", None)], true));
    assert_eq!(picker.cursor().map(|e| e.target.clone()), Some(Target::Drums));
}

#[test]
fn settings_round_trip_and_reject_invalid() {
    let all = [
        None,
        Some(Target::Prk4("123-4".into())),
        Some(Target::Drums),
        Some(Target::Handback(Handback::Ableton)),
        Some(Target::Handback(Handback::Generic)),
    ];
    for choice in all {
        assert_eq!(choice::parse(&choice::serialize(choice.as_ref())), choice);
    }
    for bad in [
        "",
        "not json",
        "[]",
        r#"{"choice": 3}"#,
        r#"{"choice": "live"}"#,
        r#"{"choice": "prk4"}"#,
        r#"{"choice": "prk4", "instance": "../../etc"}"#,
        r#"{"choice": "prk4", "instance": "12-"}"#,
        r#"{"choice": "prk4", "instance": "1-2-3"}"#,
    ] {
        assert_eq!(choice::parse(bad), None, "{bad}");
    }
}

#[test]
fn settings_file_saves_and_loads() {
    let dir = std::env::temp_dir().join(format!("xlch-choice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(choice::load(&dir), None, "missing file = automatic");
    choice::save(&dir, Some(&Target::Drums)).expect("save");
    assert_eq!(choice::load(&dir), Some(Target::Drums));
    std::fs::write(dir.join("choice.json"), "{garbage").expect("write");
    assert_eq!(choice::load(&dir), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn choice_overrides_automatic_order_while_available() {
    let keys = vec!["1-1".to_string(), "2-1".to_string()];
    assert_eq!(choice::resolve(None, &keys, None, true), Route::Prk4("1-1".into()));
    assert_eq!(choice::resolve(None, &keys, Some("2-1"), true), Route::Prk4("2-1".into()));
    assert_eq!(choice::resolve(None, &[], None, true), Route::Drums);
    assert_eq!(choice::resolve(None, &[], None, false), Route::Echo);
    assert_eq!(choice::resolve(Some(&Target::Drums), &keys, None, true), Route::Drums);
    assert_eq!(choice::resolve(Some(&Target::Prk4("2-1".into())), &keys, Some("1-1"), true), Route::Prk4("2-1".into()));
    let ableton = Target::Handback(Handback::Ableton);
    assert_eq!(choice::resolve(Some(&ableton), &keys, None, true), Route::Handback(Handback::Ableton));
}

#[test]
fn gone_choice_falls_back_to_automatic() {
    let keys = vec!["1-1".to_string()];
    assert_eq!(choice::resolve(Some(&Target::Drums), &keys, None, false), Route::Prk4("1-1".into()));
    assert_eq!(choice::resolve(Some(&Target::Prk4("9-9".into())), &[], None, true), Route::Drums);
}

#[test]
fn pick_argument_parses_every_choice() {
    assert_eq!(choice::parse_pick("auto"), Ok(None));
    assert_eq!(choice::parse_pick("drums"), Ok(Some(Target::Drums)));
    assert_eq!(choice::parse_pick("ableton"), Ok(Some(Target::Handback(Handback::Ableton))));
    assert_eq!(choice::parse_pick("generic"), Ok(Some(Target::Handback(Handback::Generic))));
    assert_eq!(choice::parse_pick("prk4:42-1"), Ok(Some(Target::Prk4("42-1".into()))));
    assert!(choice::parse_pick("prk4:x").is_err());
    assert!(choice::parse_pick("live").is_err());
}
