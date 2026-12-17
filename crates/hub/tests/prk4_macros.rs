//! PRK-4 PERFORM macros (H15a): sums per cell, neutral returns the sound, ASSIGN gesture, storage.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::{Value, json};
use xl_control_hub::Profile;
use xl_control_hub::ProfileManager;
use xl_control_hub::prk4::macros::{self, Bank, Dest, Touch};
use xl_control_hub::prk4::mapping::{PERFORM, SOUND};
use xl_control_hub::prk4::perform::{GLOBAL, GLOBAL_PARAMS};
use xl_control_hub::prk4::routes;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};
use xl_control_hub::settings;

fn fader(col: u8, value: f32) -> InputEvent {
    InputEvent::Absolute { id: ControlId::Fader(col), value, raw: 0 }
}

fn press(nav: Nav) -> InputEvent {
    InputEvent::Pressed(ControlId::Nav(nav))
}

fn release(nav: Nav) -> InputEvent {
    InputEvent::Released(ControlId::Nav(nav))
}

fn touch(id: ControlId) -> InputEvent {
    InputEvent::Touched { id, on: true }
}

fn known() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let now = Instant::now();
    profile.tick(now);
    profile.enter(PERFORM);
    let zeros: Vec<Vec<f64>> = vec![vec![0.0; 8]; 4];
    bridge.borrow_mut().push(json!({"type": "offsets", "values": zeros}));
    profile.tick(now);
    (profile, bridge, now)
}

fn offset(voice: usize, param: &str, value: f64) -> Value {
    json!({"type": "offset", "voice": voice, "param": param, "value": value})
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xlch-macros-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn defaults_match_the_approved_list() {
    let bank = Bank::default();
    assert_eq!(macros::NAMES[2], "GLOBAL PITCH");
    assert!(bank.dests.iter().all(|l| l.len() == 4), "four destinations each");
    // M4 DESTRUCTION: kick/tom drive (5), snare/hat P1 (2).
    let m4: Vec<_> = bank.dests[3].iter().map(|t| (t.voice, t.param)).collect();
    assert_eq!(m4, vec![(0, 5), (1, 5), (2, 2), (3, 2)]);
    // M5 DELAY THROW: kick/snare FX send (6), then BBD feedback (1) and master send (5) (H18b).
    let m5: Vec<_> = bank.dests[4].iter().map(|t| (t.voice, t.param)).collect();
    assert_eq!(m5, vec![(0, 6), (2, 6), (GLOBAL, 1), (GLOBAL, 5)]);
}

#[test]
fn macros_on_one_cell_are_summed_and_clamped() {
    let mut bank = Bank { dests: Default::default(), scenes: [None; 2] };
    bank.dests[0] = vec![Dest { voice: 0, param: 4, depth: 128 }];
    bank.dests[1] = vec![Dest { voice: 0, param: 4, depth: 256 }];
    let mut pos = [0; macros::MACROS];
    pos[0] = 256;
    pos[1] = 128;
    let sum = bank.contribution(&pos);
    assert_eq!(sum[0][4], 256);
    let mut manual_up = [[0; 8]; 5];
    manual_up[0][4] = 100;
    assert_eq!(macros::totals(&manual_up, &sum)[0][4], 256, "clamped at +1");
}

#[test]
fn macro_fader_sends_totals_and_neutral_restores() {
    let (mut profile, bridge, _) = known();
    // V2 manual cutoff offset first (PERFORM encoder row 1 col 2).
    profile.handle(PERFORM, &InputEvent::Relative { id: ControlId::Encoder { row: 0, col: 2 }, delta: 8 });
    bridge.borrow_mut().take_requests();
    // M1 GLOBAL FILTER: catch at 0, then half way: +0.25 on every cutoff, V2 adds its manual 16/256.
    profile.handle(PERFORM, &fader(0, 0.0));
    profile.handle(PERFORM, &fader(0, 0.5));
    let sent = bridge.borrow_mut().take_requests();
    assert_eq!(sent.len(), 4);
    assert!(sent.contains(&offset(1, "cut", 0.25)));
    assert!(sent.contains(&offset(2, "cut", 0.25 + 16.0 / 256.0)));
    assert_eq!(profile.screen(PERFORM).lines(), vec!["M1 GLOBAL FILTER", "4 DEST", "50%"]);
    // Back to neutral: only the manual offset stays.
    profile.handle(PERFORM, &fader(0, 0.0));
    let sent = bridge.borrow_mut().take_requests();
    assert!(sent.contains(&offset(1, "cut", 0.0)));
    assert!(sent.contains(&offset(2, "cut", 16.0 / 256.0)));
}

#[test]
fn m5_has_no_bbd_marker_any_more() {
    let (mut profile, _, _) = known();
    profile.handle(PERFORM, &touch(ControlId::Fader(4)));
    assert_eq!(profile.screen(PERFORM).lines()[1], "4 DEST");
}

#[test]
fn assign_adds_sets_depth_and_removes() {
    let (mut profile, bridge, _) = known();
    profile.handle(PERFORM, &press(Nav::Shift));
    profile.handle(PERFORM, &press(Nav::FunctionA));
    profile.handle(PERFORM, &release(Nav::Shift));
    assert_eq!(profile.screen(PERFORM).lines()[0], "ASSIGN");
    // Touch M3, go to SOUND and touch V2 TUNE; M3 already has it (default +30).
    profile.handle(PERFORM, &touch(ControlId::Fader(2)));
    profile.enter(SOUND);
    let v2_tune = ControlId::Encoder { row: 0, col: 2 };
    profile.handle(SOUND, &touch(v2_tune));
    assert_eq!(profile.screen(SOUND).lines(), vec!["M3 GLOBAL PITCH", "V2 TOM > TUNE", "+30"]);
    profile.handle(SOUND, &InputEvent::Relative { id: v2_tune, delta: -23 });
    assert_eq!(profile.screen(SOUND).lines()[2], "+12");
    // Full: a fifth destination is refused.
    let v1_p1 = ControlId::Encoder { row: 1, col: 0 };
    profile.handle(SOUND, &touch(v1_p1));
    assert_eq!(profile.screen(SOUND).lines()[2], "4 DEST MAX");
    // SHIFT + touch removes.
    profile.handle(SOUND, &press(Nav::Shift));
    profile.handle(SOUND, &touch(v2_tune));
    assert_eq!(profile.screen(SOUND).lines()[2], "REMOVED");
    profile.handle(SOUND, &release(Nav::FunctionA));
    profile.handle(SOUND, &release(Nav::Shift));
    assert!(bridge.borrow_mut().take_sets().is_empty(), "no sound values written");
}

#[test]
fn bank_touch_and_json_validate() {
    let mut bank = Bank::default();
    assert_eq!(bank.touch(0, 0, 4, true), Touch::Removed);
    assert_eq!(bank.touch(0, 0, 0, true), Touch::NotOn);
    assert_eq!(bank.touch(0, 0, 0, false), Touch::Selected(Dest { voice: 0, param: 0, depth: 0 }));
    assert_eq!(Bank::from_json(&bank.to_json()), Ok(bank.clone()));
    let mut bad = bank.to_json();
    bad["macros"][0][0]["param"] = json!("pitch");
    assert!(Bank::from_json(&bad).is_err(), "no invented params");
    let mut bad = bank.to_json();
    bad["macros"][0][0]["depth"] = json!(300);
    assert!(Bank::from_json(&bad).is_err());
}

#[test]
fn assignments_are_saved_and_exported() {
    let dir = temp_dir("store");
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge)).with_store(&dir);
    profile.tick(Instant::now());
    profile.handle(PERFORM, &press(Nav::Shift));
    profile.handle(PERFORM, &press(Nav::FunctionA));
    profile.handle(PERFORM, &touch(ControlId::Fader(0)));
    profile.handle(PERFORM, &touch(ControlId::Encoder { row: 0, col: 0 }));
    profile.handle(PERFORM, &release(Nav::FunctionA));
    let saved = macros::load(&dir);
    assert_eq!(saved.dests[0].len(), 3, "SHIFT touch removed V1 cutoff");
    let current = settings::current(&dir);
    let text = settings::to_json(&current);
    assert_eq!(settings::parse(&text), Ok(current));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Neutral after M1 at half: every cutoff goes back to 0 cell by cell, never a global reset.
fn assert_cells_restored(sent: &[Value]) {
    assert!(!sent.iter().any(|r| r["type"] == "offset_reset"), "no reset: {sent:?}");
    for v in 1..=4 {
        assert!(sent.contains(&offset(v, "cut", 0.0)), "{sent:?}");
    }
}

/// M1 caught at 0 and pushed to half way (four cutoff offsets sent).
fn m1_half(profile: &mut Prk4Profile, bridge: &SharedBridge) {
    profile.handle(PERFORM, &fader(0, 0.0));
    profile.handle(PERFORM, &fader(0, 0.5));
    assert_eq!(bridge.borrow_mut().take_requests().len(), 4);
}

/// After neutral: our cells restored, and M1 must catch at 0 again (no jump).
fn assert_neutral(profile: &mut Prk4Profile, bridge: &SharedBridge) {
    assert_cells_restored(&bridge.borrow_mut().take_requests());
    profile.handle(PERFORM, &fader(0, 0.6));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "takeover reset: no jump from 0");
    profile.handle(PERFORM, &touch(ControlId::Fader(0)));
    assert_eq!(profile.screen(PERFORM).lines()[2], "0%");
}

#[test]
fn neutral_restores_exactly_after_a_saturated_nudge() {
    let (mut profile, bridge, _) = known();
    // M4 (+0.6) and M6 (+0.5) both on V1 KICK drive: 1.1 clamps at +1.
    for col in [3, 5] {
        profile.handle(PERFORM, &fader(col, 0.0));
        profile.handle(PERFORM, &fader(col, 1.0));
    }
    let v1_drive = ControlId::Encoder { row: 1, col: 0 };
    profile.handle(PERFORM, &InputEvent::Relative { id: v1_drive, delta: 1 });
    profile.handle(PERFORM, &InputEvent::Relative { id: v1_drive, delta: -1 });
    bridge.borrow_mut().take_requests();
    profile.handle(PERFORM, &fader(3, 0.0));
    profile.handle(PERFORM, &fader(5, 0.0));
    let sent = bridge.borrow_mut().take_requests();
    let last = sent.iter().rev().find(|r| r["voice"] == 1 && r["param"] == "drive");
    assert_eq!(last, Some(&offset(1, "drive", 0.0)));
}

#[test]
fn preset_change_returns_macros_to_neutral() {
    let (mut profile, bridge, now) = known();
    m1_half(&mut profile, &bridge);
    bridge.borrow_mut().push(json!({"type": "preset"}));
    profile.tick(now);
    assert_neutral(&mut profile, &bridge);
}

#[test]
fn reconnect_forgets_macros_and_sends_nothing() {
    let (mut profile, bridge, now) = known();
    m1_half(&mut profile, &bridge);
    bridge.borrow_mut().reconnected();
    profile.tick(now);
    assert!(bridge.borrow_mut().take_requests().is_empty(), "reconnect must not restore cells");
    // Offsets are unknown again until PRK-4 reports them; then M1 must catch at 0.
    let zeros: Vec<Vec<f64>> = vec![vec![0.0; 8]; 4];
    bridge.borrow_mut().push(json!({"type": "offsets", "values": zeros}));
    profile.tick(now);
    profile.handle(PERFORM, &fader(0, 0.6));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "takeover reset: no jump from 0");
}

#[test]
fn leaving_the_profile_returns_macros_to_neutral() {
    let (mut profile, bridge, _) = known();
    m1_half(&mut profile, &bridge);
    profile.leave();
    profile.enter(PERFORM);
    assert_neutral(&mut profile, &bridge);
}

#[test]
fn every_default_destination_name_resolves() {
    for (voice, name, _) in macros::DEFAULTS.iter().flatten() {
        let names = if *voice == GLOBAL { &GLOBAL_PARAMS } else { &routes::DESTS };
        assert!(*voice <= GLOBAL);
        assert!(names.contains(name), "{name} is not a destination");
    }
}

#[test]
fn imported_macros_are_reloaded_before_the_next_assign() {
    let dir = temp_dir("reload");
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge)).with_store(&dir);
    profile.tick(Instant::now());
    let mut imported = Bank::default();
    imported.dests[0].clear();
    settings::apply(&dir, &settings::Settings { choice: None, macros: Some(imported) }).unwrap();
    bridge.borrow_mut().reload_macros();
    profile.tick(Instant::now());
    // ASSIGN on M1 adds V1 cutoff to the imported (empty) M1, not to the stale default.
    profile.handle(PERFORM, &press(Nav::Shift));
    profile.handle(PERFORM, &press(Nav::FunctionA));
    profile.handle(PERFORM, &release(Nav::Shift));
    profile.handle(PERFORM, &touch(ControlId::Fader(0)));
    profile.handle(PERFORM, &touch(ControlId::Encoder { row: 0, col: 0 }));
    profile.handle(PERFORM, &release(Nav::FunctionA));
    assert_eq!(macros::load(&dir).dests[0].len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_applies_nothing_when_a_write_fails() {
    let dir = temp_dir("atomic");
    std::fs::create_dir_all(&dir).unwrap();
    // A folder where the macro tmp file goes makes that write fail after choice.json's tmp worked.
    std::fs::create_dir(dir.join(format!("{}.json.{}.tmp", "prk4_macros", std::process::id()))).unwrap();
    let new = settings::Settings { choice: None, macros: Some(Bank::default()) };
    assert!(settings::apply(&dir, &new).is_err());
    assert!(!dir.join("choice.json").exists(), "choice not applied alone");
    assert!(!dir.join(macros::MACROS_FILE).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

fn panel_offsets(v1_cut: f64) -> Value {
    let mut values: Vec<Vec<f64>> = vec![vec![0.0; 8]; 4];
    values[0][4] = v1_cut; // V1 cut
    json!({"type": "offsets", "values": values})
}

#[test]
fn leaving_keeps_offsets_set_on_the_prk4_panel() {
    let (mut profile, bridge, now) = known();
    bridge.borrow_mut().push(panel_offsets(0.5));
    profile.tick(now);
    profile.leave();
    let sent = bridge.borrow_mut().take_requests();
    assert!(!sent.iter().any(|r| r["type"] == "offset_reset"), "no reset: {sent:?}");
    assert!(sent.is_empty(), "the panel value is not ours to touch: {sent:?}");
}

#[test]
fn leaving_after_a_macro_puts_the_panel_value_back() {
    let (mut profile, bridge, now) = known();
    bridge.borrow_mut().push(panel_offsets(0.25));
    profile.tick(now);
    m1_half(&mut profile, &bridge);
    profile.leave();
    let sent = bridge.borrow_mut().take_requests();
    assert!(!sent.iter().any(|r| r["type"] == "offset_reset"), "no reset: {sent:?}");
    assert!(sent.contains(&offset(1, "cut", 0.25)), "{sent:?}");
    assert!(sent.contains(&offset(2, "cut", 0.0)), "{sent:?}");
}

#[test]
fn reloaded_macros_resend_and_cancel_assign() {
    let dir = temp_dir("reload-resend");
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge)).with_store(&dir);
    let now = Instant::now();
    profile.tick(now);
    profile.enter(PERFORM);
    bridge.borrow_mut().push(json!({"type": "offsets", "values": vec![vec![0.0; 8]; 4]}));
    profile.tick(now);
    m1_half(&mut profile, &bridge);
    // ASSIGN in progress on M1 when the import lands.
    profile.handle(PERFORM, &press(Nav::Shift));
    profile.handle(PERFORM, &press(Nav::FunctionA));
    profile.handle(PERFORM, &release(Nav::Shift));
    profile.handle(PERFORM, &touch(ControlId::Fader(0)));
    let mut imported = Bank::default();
    imported.dests[0].clear();
    settings::apply(&dir, &settings::Settings { choice: None, macros: Some(imported) }).unwrap();
    bridge.borrow_mut().reload_macros();
    profile.tick(now);
    let sent = bridge.borrow_mut().take_requests();
    for v in 1..=4 {
        assert!(sent.contains(&offset(v, "cut", 0.0)), "{sent:?}");
    }
    // The cancelled ASSIGN neither edits nor saves the imported bank.
    profile.handle(PERFORM, &touch(ControlId::Encoder { row: 0, col: 0 }));
    profile.handle(PERFORM, &release(Nav::FunctionA));
    assert!(macros::load(&dir).dests[0].is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quitting_neutralises_the_active_profile() {
    let (mut profile, bridge, _) = known();
    m1_half(&mut profile, &bridge);
    let Some(mut manager) = ProfileManager::new(vec![Box::new(profile)]) else {
        panic!("one profile");
    };
    manager.leave_active();
    assert_cells_restored(&bridge.borrow_mut().take_requests());
}

/// #11: PRK-4 applies each `offset` before its `ok` and reports `offsets` after the requests it has
/// read (DECISIONS #17), but sends still in the socket are not in that report. A report that shows
/// an older send must not fold our part into the outside base: neutral still restores exactly.
#[test]
fn report_before_our_latest_send_keeps_neutral_exact() {
    let (mut profile, bridge, now) = known();
    profile.handle(PERFORM, &fader(0, 0.0));
    profile.handle(PERFORM, &fader(0, 0.5));
    profile.handle(PERFORM, &fader(0, 1.0));
    // Cut values sent: 0.25 (fader at half) then 0.5 (fader at top). PRK-4 has read the 0.25 send
    // but not yet the 0.5 one.
    let mut values: Vec<Vec<f64>> = vec![vec![0.0; 8]; 4];
    values.iter_mut().for_each(|row| row[4] = 0.25);
    bridge.borrow_mut().push(json!({"type": "offsets", "values": values}));
    profile.tick(now);
    profile.handle(PERFORM, &fader(0, 0.0));
    let sent = bridge.borrow_mut().take_requests();
    for v in 1..=4 {
        let last = sent.iter().rev().find(|r| r["voice"] == v && r["param"] == "cut");
        assert_eq!(last, Some(&offset(v, "cut", 0.0)), "{sent:?}");
    }
}

/// Issue #13: PRK-4 confirms our send only after the pending timeout. The late report is our send,
/// not an outside change: neutral must still put every cell back to 0.
#[test]
fn late_report_after_expiry_keeps_neutral_exact() {
    let (mut profile, bridge, now) = known();
    m1_half(&mut profile, &bridge);
    profile.tick(now + std::time::Duration::from_millis(1100));
    let mut values: Vec<Vec<f64>> = vec![vec![0.0; 8]; 4];
    values.iter_mut().for_each(|row| row[4] = 0.25);
    bridge.borrow_mut().push(json!({"type": "offsets", "values": values}));
    profile.tick(now + std::time::Duration::from_millis(1200));
    profile.leave();
    assert_cells_restored(&bridge.borrow_mut().take_requests());
}

/// Two sends both expire; PRK-4 then confirms them in order. Matching the older one must keep the
/// newer one remembered, so neither lands in base and neutral restores exactly.
#[test]
fn late_reports_of_two_expired_sends_are_both_ours() {
    use std::time::Duration;
    let (mut profile, bridge, now) = known();
    m1_half(&mut profile, &bridge);
    profile.tick(now + Duration::from_millis(1100));
    profile.handle(PERFORM, &fader(0, 0.6));
    let second = bridge.borrow_mut().take_requests()[0]["value"].as_f64().unwrap();
    assert_ne!(second, 0.25, "a second, different send");
    profile.tick(now + Duration::from_millis(2200));
    for (value, at) in [(0.25, 2300), (second, 2400)] {
        let mut values: Vec<Vec<f64>> = vec![vec![0.0; 8]; 4];
        values.iter_mut().for_each(|row| row[4] = value);
        bridge.borrow_mut().push(json!({"type": "offsets", "values": values}));
        profile.tick(now + Duration::from_millis(at));
    }
    profile.leave();
    assert_cells_restored(&bridge.borrow_mut().take_requests());
}

/// After an expired send, a report matching nothing we sent is still an outside change: kept.
#[test]
fn outside_change_after_expiry_stays_outside() {
    let (mut profile, bridge, now) = known();
    m1_half(&mut profile, &bridge);
    profile.tick(now + std::time::Duration::from_millis(1100));
    bridge.borrow_mut().push(panel_offsets(0.1));
    profile.tick(now + std::time::Duration::from_millis(1200));
    profile.leave();
    let sent = bridge.borrow_mut().take_requests();
    assert!(sent.is_empty(), "the panel value is not ours to touch: {sent:?}");
}
