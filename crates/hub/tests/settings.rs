//! Settings import/export: round trip, strict validation, applying through `choice.json`, and the
//! `--export` / `--import` CLI flags.

use std::path::{Path, PathBuf};
use std::process::Command;

use xl_control_hub::choice::{self, ChoiceWatcher, Handback, Target};
use xl_control_hub::settings::{self, MAX_FILE, Settings};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xlch-settings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn file(choice: &str) -> String {
    format!(r#"{{"format":"xl-control-hub-settings","schema":1,"app_version":"0.1.0","choice":"{choice}"}}"#)
}

#[test]
fn round_trip_keeps_every_choice() {
    for choice in [
        None,
        Some(Target::Drums),
        Some(Target::Prk4("123-4".into())),
        Some(Target::Handback(Handback::Ableton)),
        Some(Target::Handback(Handback::Generic)),
    ] {
        let s = Settings { choice, macros: None };
        assert_eq!(settings::parse(&settings::to_json(&s)), Ok(s));
    }
}

#[test]
fn export_names_format_schema_and_version() {
    let text = settings::to_json(&Settings { choice: Some(Target::Drums), macros: None });
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["format"], "xl-control-hub-settings");
    assert_eq!(value["schema"], 1);
    assert_eq!(value["app_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["choice"], "drums");
}

#[test]
fn validation_refuses_bad_files() {
    let cases = [
        ("bad version", file("auto").replace(r#""schema":1"#, r#""schema":2"#), "schema 2"),
        ("schema type", file("auto").replace(r#""schema":1"#, r#""schema":"1""#), "schema"),
        ("unknown key", file("auto").replace('{', r#"{"mappings":[],"#), "unknown key"),
        ("wrong format", file("auto").replace("xl-control-hub-settings", "prk4-preset"), "not an XL Control Hub"),
        ("bad choice", file("launchpad"), "unknown choice"),
        ("bad key", file("prk4:12-x"), "unknown choice"),
        ("missing choice", r#"{"format":"xl-control-hub-settings","schema":1,"app_version":"1"}"#.into(), "choice"),
        ("long version", file("auto").replace("0.1.0", &"9".repeat(33)), "too long"),
        ("not object", "[1]".into(), "not JSON"),
        ("not json", "{".into(), "not JSON"),
        ("oversize", format!("{}{}", file("auto"), " ".repeat(MAX_FILE as usize)), "too large"),
    ];
    for (name, text, expected) in cases {
        let err = settings::parse(&text).expect_err(name);
        assert!(err.contains(expected), "{name}: {err}");
    }
}

#[test]
fn read_file_refuses_oversize_without_reading_it_all() {
    let dir = temp_dir("oversize");
    let path = dir.join("big.json");
    std::fs::write(&path, " ".repeat(10 * MAX_FILE as usize)).unwrap();
    assert!(settings::read_file(&path).unwrap_err().contains("too large"));
}

#[test]
fn apply_writes_choice_and_a_running_hub_sees_it() {
    let dir = temp_dir("apply");
    let mut watcher = ChoiceWatcher::default();
    watcher.note(None);
    let new = Settings { choice: Some(Target::Handback(Handback::Generic)), macros: None };
    assert_eq!(settings::changes(&settings::current(&dir), &new), ["instrument: auto -> generic"]);
    settings::apply(&dir, &new).unwrap();
    assert_eq!(choice::load(&dir), new.choice);
    assert_eq!(watcher.poll(&dir), Some(new.choice.clone()));
    assert!(settings::changes(&settings::current(&dir), &new).is_empty());
}

fn cli(home: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_xl-control-hub")).args(args).env("HOME", home).output().unwrap()
}

#[test]
fn cli_export_then_import_on_another_home() {
    let (a, b) = (temp_dir("cli-a"), temp_dir("cli-b"));
    let support = |home: &Path| home.join("Library/Application Support/XLControlHub");
    choice::save(&support(&a), Some(&Target::Drums)).unwrap();
    let path = a.join("export.json");
    let out = cli(&a, &["--export", path.to_str().unwrap()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = cli(&b, &["--import", path.to_str().unwrap()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("instrument: auto -> drums"));
    assert_eq!(choice::load(&support(&b)), Some(Target::Drums));
    assert!(!support(&b).join("hub.lock").exists(), "import must not take the hub lock");
}

#[test]
fn cli_import_refuses_an_invalid_file_and_changes_nothing() {
    let home = temp_dir("cli-bad");
    let path = home.join("bad.json");
    std::fs::write(&path, file("auto").replace(r#""schema":1"#, r#""schema":9"#)).unwrap();
    let out = cli(&home, &["--import", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("schema 9"));
    assert!(!home.join("Library/Application Support/XLControlHub/choice.json").exists());
    assert_eq!(cli(&home, &["--import"]).status.code(), Some(2));
}

#[test]
fn duplicate_keys_are_refused() {
    let text =
        r#"{"format":"xl-control-hub-settings","schema":1,"app_version":"0.1.0","choice":"auto","choice":"drums"}"#;
    assert!(settings::parse(text).unwrap_err().contains("duplicate key \"choice\""));
}

#[test]
fn read_file_refuses_directories_and_devices() {
    let dir = temp_dir("not-regular");
    assert!(settings::read_file(&dir).unwrap_err().contains("not a regular file"));
    assert!(settings::read_file(Path::new("/dev/null")).unwrap_err().contains("not a regular file"));
}

#[test]
fn write_file_round_trips_replaces_and_leaves_no_tmp() {
    let dir = temp_dir("write");
    let path = dir.join("out.json");
    std::fs::write(&path, "old").unwrap();
    let s = Settings { choice: Some(Target::Drums), macros: None };
    settings::write_file(&path, &s).unwrap();
    assert_eq!(settings::read_file(&path), Ok(s));
    let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, vec![std::ffi::OsString::from("out.json")]);
    let missing = dir.join("no-such-folder").join("out.json");
    assert!(settings::write_file(&missing, &Settings { choice: None, macros: None }).is_err());
}
