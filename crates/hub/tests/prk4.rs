//! PRK-4 SOUND page: control mapping, value math, and the profile against a fake link bridge.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use avocado_hal::{ControlId, InputEvent, Nav};
use serde_json::json;
use xl_control_hub::Profile;
use xl_control_hub::config::{PRK4_MUTE_PENDING, PRK4_PENDING_SET};
use xl_control_hub::prk4::mapping::{
    MIXER, SOUND, Takeover, Target, VOICE_COLOURS, VoiceButton, label, relative, step, target, voice_button,
};
use xl_control_hub::prk4::mutes::{Flags, MuteState};
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};

fn enc(row: u8, col: u8) -> ControlId {
    ControlId::Encoder { row, col }
}

fn btn(row: u8, col: u8) -> ControlId {
    ControlId::Button { row, col }
}

fn knob(id: &str) -> Option<Target> {
    Some(Target::Knob(id.into()))
}

#[test]
fn columns_map_to_voices_and_params() {
    assert_eq!(target(SOUND, enc(0, 0), false), knob("tune_1"));
    assert_eq!(target(SOUND, enc(0, 1), false), knob("decay_1"));
    assert_eq!(target(SOUND, enc(1, 0), false), knob("p1_1"));
    assert_eq!(target(SOUND, enc(1, 1), false), knob("p2_1"));
    assert_eq!(target(SOUND, enc(2, 0), false), knob("cut_1"));
    assert_eq!(target(SOUND, enc(2, 3), false), knob("drive_2"));
    assert_eq!(target(SOUND, enc(2, 7), true), knob("drive_4"));
    // Brief v2: volume on the left fader of every voice, FX send on the right.
    for voice in 0..4u8 {
        let n = voice + 1;
        assert_eq!(target(SOUND, ControlId::Fader(2 * voice), false), knob(&format!("level_{n}")));
        assert_eq!(target(SOUND, ControlId::Fader(2 * voice + 1), false), knob(&format!("send_{n}")));
    }
    assert_eq!(target(SOUND, btn(0, 2), false), Some(Target::Step("algo_2".into(), 1)));
    assert_eq!(target(SOUND, btn(0, 2), true), Some(Target::Step("algo_2".into(), -1)));
    assert_eq!(target(SOUND, btn(0, 5), false), Some(Target::Step("mode_3".into(), 1)));
    assert_eq!(target(SOUND, btn(0, 5), true), Some(Target::Step("mode_3".into(), -1)));
    assert_eq!(target(SOUND, btn(1, 6), false), Some(Target::Step("filter_4".into(), 1)));
    assert_eq!(label("p1_3"), "PARAM 1");
}

#[test]
fn mute_trig_solo_are_voice_buttons_not_params() {
    assert_eq!(target(SOUND, btn(1, 1), false), None, "MUTE");
    assert_eq!(target(SOUND, btn(1, 0), true), None, "TRIG");
    assert_eq!(target(SOUND, btn(1, 1), true), None, "SOLO");
    assert_eq!(target(SOUND, ControlId::Nav(Nav::PageUp), false), None);
    assert_eq!(voice_button(SOUND, btn(1, 3), false), Some((1, VoiceButton::Mute)));
    assert_eq!(voice_button(SOUND, btn(1, 4), true), Some((2, VoiceButton::Trig)));
    assert_eq!(voice_button(SOUND, btn(1, 7), true), Some((3, VoiceButton::Solo)));
    assert_eq!(voice_button(SOUND, btn(1, 0), false), None, "VCF");
    assert_eq!(voice_button(SOUND, btn(0, 1), false), None);
}

fn known(on: Flags) -> MuteState {
    let mut m = MuteState::default();
    m.report(on);
    m
}

#[test]
fn mute_toggles_and_waits_for_prk4() {
    let now = Instant::now();
    let mut m = MuteState::default();
    assert!(m.toggle_mute(0, now).is_empty(), "nothing before PRK-4 reports mutes");
    m.report([false; 4]);
    assert_eq!(m.toggle_mute(1, now), vec![(1, true)]);
    assert!(m.muted(1));
    m.report([false; 4]); // stale, sent before PRK-4 applied ours
    assert!(m.muted(1));
    m.report([false, true, false, false]);
    assert_eq!(m.toggle_mute(1, now), vec![(1, false)]);
}

#[test]
fn solo_mutes_others_moves_and_restores() {
    let now = Instant::now();
    let mut m = known([false, true, false, false]);
    assert_eq!(m.toggle_solo(2, now), vec![(0, true), (3, true)]);
    assert_eq!(m.solo(), Some(2));
    m.report([true, true, false, false]); // part-way echo
    assert_eq!(m.solo(), Some(2));
    m.report([true, true, false, true]);
    assert_eq!(m.toggle_solo(0, now), vec![(0, false), (2, true)], "solo moves");
    m.report([false, true, true, true]);
    assert_eq!(m.toggle_solo(0, now), vec![(2, false), (3, false)], "un-solo restores");
    assert_eq!(m.solo(), None);
    assert!(m.muted(1) && !m.muted(0) && !m.muted(2) && !m.muted(3), "earlier states restored");
}

#[test]
fn outside_mute_change_ends_solo_without_restoring() {
    let now = Instant::now();
    let mut m = known([false; 4]);
    m.toggle_solo(0, now);
    m.report([false, true, true, true]);
    m.report([false, false, true, true]); // panel unmuted voice 2
    assert_eq!(m.solo(), None);
    assert!(!m.muted(1) && m.muted(2));
    let mut m = known([false; 4]);
    m.toggle_solo(0, now);
    m.toggle_mute(3, now);
    assert_eq!(m.solo(), None, "own MUTE also ends solo");
}

#[test]
fn profile_sends_mute_and_trig_and_lights_leds() {
    let (mut profile, bridge, now) = profile_with_params();
    profile.handle(0, &InputEvent::Pressed(btn(1, 1)));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "dark before mutes");
    assert!(profile.leds(0).iter().all(|(c, _)| *c != btn(1, 1)));
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, false, false, false]}));
    profile.tick(now);
    profile.handle(0, &InputEvent::Pressed(btn(1, 1)));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "mute", "voice": 1, "on": true})]);
    assert!(profile.leds(0).contains(&(btn(1, 1), VOICE_COLOURS[0])));
    profile.handle(0, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(0, &InputEvent::Pressed(btn(1, 2)));
    assert_eq!(bridge.borrow_mut().take_requests(), vec![json!({"type": "trig", "voice": 2, "velocity": 1.0})]);
    assert!(profile.leds(0).contains(&(btn(1, 2), VOICE_COLOURS[1])), "TRIG flashes");
}

#[test]
fn encoders_move_relatively_and_clamp() {
    assert!((relative(0.5, 4) - (0.5 + 4.0 / 128.0)).abs() < 1e-9);
    assert_eq!(relative(0.99, 10), 1.0);
    assert_eq!(relative(0.01, -10), 0.0);
}

#[test]
fn switches_step_through_positions_and_wrap() {
    // ALGO: 4 positions, step_count 3.
    assert!((step(0.0, 3, 1) - 1.0 / 3.0).abs() < 1e-9);
    assert_eq!(step(1.0, 3, 1), 0.0);
    assert_eq!(step(0.0, 3, -1), 1.0);
    // VCF LP/BP/HP: step_count 2.
    assert_eq!(step(0.5, 2, 1), 1.0);
    assert_eq!(step(0.4, 0, 1), 0.4);
}

#[test]
fn fader_catches_only_at_or_across_the_value() {
    let mut t = Takeover::default();
    assert!(!t.feed(0.1, 0.6));
    assert_eq!(t.hint(0.6), Some(true));
    assert!(!t.feed(0.3, 0.6));
    assert!(t.feed(0.7, 0.6), "crossed");
    assert_eq!(t.hint(0.6), None);
    t.param_moved(0.71);
    assert!(t.caught(), "own echo keeps it caught");
    t.param_moved(0.2);
    assert!(!t.caught(), "moved elsewhere releases");
    assert_eq!(t.hint(0.2), Some(false));
    let mut fresh = Takeover::default();
    assert!(fresh.feed(0.61, 0.6), "inside the window");
}

fn profile_with_params() -> (Prk4Profile, SharedBridge, Instant) {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let params = json!({"type": "params", "params": [
        {"id": "tune_1", "name": "Tune", "value": 0.5, "text": "0.50", "steps": null},
        {"id": "level_1", "name": "Level", "value": 0.8, "text": "0.80", "steps": null},
        {"id": "algo_1", "name": "Algo", "value": 0.0, "text": "1", "steps": 3},
    ]});
    bridge.borrow_mut().push(params);
    let now = Instant::now();
    profile.tick(now);
    (profile, bridge, now)
}

#[test]
fn turns_are_coalesced_per_param_and_sent_relative() {
    let (mut profile, bridge, _) = profile_with_params();
    for _ in 0..5 {
        profile.handle(0, &InputEvent::Relative { id: enc(0, 0), delta: 2 });
    }
    let sets = bridge.borrow_mut().take_sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].0, "tune_1");
    assert!((sets[0].1 - (0.5 + 10.0 / 128.0)).abs() < 1e-9);
}

#[test]
fn fader_sends_nothing_until_caught_and_page_entry_sends_nothing() {
    let (mut profile, bridge, _) = profile_with_params();
    profile.enter(0);
    assert!(bridge.borrow_mut().take_sets().is_empty(), "no value on page entry");
    let fader = |value: f32| InputEvent::Absolute { id: ControlId::Fader(0), value, raw: 0 };
    profile.handle(0, &fader(0.2));
    assert!(bridge.borrow_mut().take_sets().is_empty(), "not caught yet");
    profile.handle(0, &fader(0.9));
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("level_1".to_string(), f64::from(0.9f32))]);
}

#[test]
fn algo_steps_with_shift_back_and_link_changes_update_leds() {
    let (mut profile, bridge, now) = profile_with_params();
    profile.handle(0, &InputEvent::Pressed(btn(0, 0)));
    assert!((bridge.borrow_mut().take_sets()[0].1 - 1.0 / 3.0).abs() < 1e-9);
    profile.handle(0, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(0, &InputEvent::Pressed(btn(0, 0)));
    assert_eq!(bridge.borrow_mut().take_sets()[0].1, 0.0);

    bridge.borrow_mut().push(json!({"type": "changed", "id": "tune_1", "value": 1.0}));
    profile.tick(now);
    let leds = profile.leds(0);
    assert!(leds.contains(&(enc(0, 0), VOICE_COLOURS[0])), "full value = full colour");
    let unassigned = |c: ControlId| !leds.iter().any(|(id, _)| *id == c);
    assert!(unassigned(btn(1, 1)), "MUTE dark");
}

#[test]
fn preset_event_asks_for_a_relist() {
    let (mut profile, bridge, now) = profile_with_params();
    bridge.borrow_mut().push(json!({"type": "preset", "rev": 3}));
    profile.tick(now);
    assert!(bridge.borrow_mut().take_relist());
}

#[test]
fn stale_value_after_own_set_does_not_snap_the_encoder_back() {
    let (mut profile, bridge, now) = profile_with_params();
    let turn = InputEvent::Relative { id: enc(0, 0), delta: 1 };
    profile.handle(0, &turn);
    bridge.borrow_mut().take_sets();
    bridge.borrow_mut().push(json!({"type": "value", "id": "tune_1", "value": 0.5, "text": "0.50"}));
    profile.tick(now);
    profile.handle(0, &turn);
    let sets = bridge.borrow_mut().take_sets();
    assert!((sets[0].1 - (0.5 + 2.0 / 128.0)).abs() < 1e-9, "old + 2 steps, got {}", sets[0].1);
}

fn catch_level_at_half(profile: &mut Prk4Profile, bridge: &SharedBridge) {
    let fader = |value: f32| InputEvent::Absolute { id: ControlId::Fader(0), value, raw: 0 };
    profile.handle(0, &fader(0.85));
    profile.handle(0, &fader(0.5));
    assert_eq!(bridge.borrow_mut().take_sets().last().map(|s| s.1), Some(0.5));
}

#[test]
fn stale_changed_keeps_the_fader_caught() {
    let (mut profile, bridge, now) = profile_with_params();
    catch_level_at_half(&mut profile, &bridge);
    bridge.borrow_mut().push(json!({"type": "changed", "id": "level_1", "value": 0.3}));
    profile.tick(now);
    profile.handle(0, &InputEvent::Absolute { id: ControlId::Fader(0), value: 0.45, raw: 0 });
    assert_eq!(bridge.borrow_mut().take_sets(), vec![("level_1".to_string(), f64::from(0.45f32))]);
}

#[test]
fn matching_changed_confirms_and_asks_for_the_text() {
    let (mut profile, bridge, now) = profile_with_params();
    catch_level_at_half(&mut profile, &bridge);
    bridge.borrow_mut().push(json!({"type": "changed", "id": "level_1", "value": 0.5}));
    profile.tick(now);
    assert_eq!(bridge.borrow_mut().take_gets(), vec!["level_1".to_string()]);
    profile.handle(0, &InputEvent::Absolute { id: ControlId::Fader(0), value: 0.55, raw: 0 });
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1, "echo keeps it caught");
}

#[test]
fn external_change_after_pending_timeout_releases_the_fader() {
    let (mut profile, bridge, now) = profile_with_params();
    catch_level_at_half(&mut profile, &bridge);
    bridge.borrow_mut().push(json!({"type": "changed", "id": "level_1", "value": 0.2}));
    profile.tick(now + std::time::Duration::from_millis(250));
    profile.handle(0, &InputEvent::Absolute { id: ControlId::Fader(0), value: 0.55, raw: 0 });
    assert!(bridge.borrow_mut().take_sets().is_empty(), "released: must catch 0.2 again");
}

#[test]
fn preset_within_the_pending_window_is_adopted_and_releases_the_fader() {
    let (mut profile, bridge, now) = profile_with_params();
    catch_level_at_half(&mut profile, &bridge);
    bridge.borrow_mut().push(json!({"type": "preset", "rev": 4}));
    bridge.borrow_mut().push(json!({"type": "params", "params": [
        {"id": "level_1", "name": "Level", "value": 0.2, "text": "0.20", "steps": null},
    ]}));
    profile.tick(now);
    profile.handle(0, &InputEvent::Absolute { id: ControlId::Fader(0), value: 0.55, raw: 0 });
    assert!(bridge.borrow_mut().take_sets().is_empty(), "released: must catch 0.2 again");
    profile.handle(0, &InputEvent::Absolute { id: ControlId::Fader(0), value: 0.15, raw: 0 });
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1, "caught by crossing the preset value");
}

#[test]
fn set_equal_to_the_current_value_is_not_sent_or_pending() {
    let (mut profile, bridge, now) = profile_with_params();
    let fader = |value: f32| InputEvent::Absolute { id: ControlId::Fader(0), value, raw: 0 };
    profile.handle(0, &fader(0.8));
    assert!(bridge.borrow_mut().take_sets().is_empty(), "caught at the same value: nothing to send");
    bridge.borrow_mut().push(json!({"type": "changed", "id": "level_1", "value": 0.3}));
    profile.tick(now);
    profile.handle(0, &fader(0.55));
    assert!(bridge.borrow_mut().take_sets().is_empty(), "external value adopted: fader released");
}

#[test]
fn refused_or_unconfirmed_mute_reverts_to_the_reported_state() {
    let now = Instant::now();
    let mut m = known([false; 4]);
    m.toggle_mute(1, now);
    m.refused(1);
    assert!(!m.muted(1), "busy reply reverts");
    m.toggle_solo(0, now);
    m.refused(2);
    assert_eq!(m.solo(), None, "a refused solo request ends solo");
    assert!(!m.muted(2) && m.muted(1) && m.muted(3));
    let mut m = known([false; 4]);
    m.toggle_mute(3, now);
    m.expire(now + PRK4_PENDING_SET);
    assert!(m.muted(3), "a slow echo is still awaited");
    m.expire(now + PRK4_MUTE_PENDING);
    assert!(!m.muted(3), "never confirmed: reverted");
}

#[test]
fn preset_load_ends_solo_without_restoring() {
    let (mut profile, bridge, now) = profile_with_params();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, false, false, false]}));
    profile.tick(now);
    profile.handle(0, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(0, &InputEvent::Pressed(btn(1, 3)));
    bridge.borrow_mut().take_requests();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, true, true, true]}));
    bridge.borrow_mut().push(json!({"type": "preset"}));
    profile.tick(now);
    assert!(profile.leds(0).iter().all(|(c, _)| *c != btn(1, 3)), "SOLO LED off");
}

#[test]
fn error_reply_to_mute_reverts_the_led() {
    let (mut profile, bridge, now) = profile_with_params();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, false, false, false]}));
    profile.tick(now);
    profile.handle(0, &InputEvent::Pressed(btn(1, 1)));
    let sent = bridge.borrow_mut().take_requests();
    bridge.borrow_mut().push(json!({"type": "error", "message": "busy", "request": sent[0]}));
    profile.tick(now);
    assert!(!profile.leds(0).contains(&(btn(1, 1), VOICE_COLOURS[0])), "MUTE LED back off");
}

#[test]
fn reconnect_forgets_mutes_and_solo() {
    let (mut profile, bridge, now) = profile_with_params();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, false, false, false]}));
    profile.tick(now);
    profile.handle(0, &InputEvent::Pressed(ControlId::Nav(Nav::Shift)));
    profile.handle(0, &InputEvent::Pressed(btn(1, 3)));
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, true, true, true]}));
    profile.tick(now);
    bridge.borrow_mut().take_requests();
    // Another instance is picked: buttons go dark and do nothing until it reports mutes.
    bridge.borrow_mut().reconnected();
    profile.tick(now);
    assert!(profile.leds(0).iter().all(|(c, _)| *c != btn(1, 3)));
    profile.handle(0, &InputEvent::Pressed(btn(1, 3)));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "dark after reconnect");
    // B reports its own mutes; SOLO on B starts fresh and un-solo restores B's flags, not A's.
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [true, false, false, false]}));
    profile.tick(now);
    profile.handle(0, &InputEvent::Pressed(btn(1, 3)));
    bridge.borrow_mut().take_requests();
    profile.handle(0, &InputEvent::Pressed(btn(1, 3)));
    assert_eq!(
        bridge.borrow_mut().take_requests(),
        vec![json!({"type": "mute", "voice": 3, "on": false}), json!({"type": "mute", "voice": 4, "on": false})],
        "voice 1 stays muted (B's flag); A's saved all-off would have unmuted it"
    );
}

#[test]
fn old_mutes_queued_before_reconnect_are_dropped() {
    let (mut profile, bridge, now) = profile_with_params();
    bridge.borrow_mut().push(json!({"type": "mutes", "on": [false, false, false, false]}));
    bridge.borrow_mut().reconnected();
    profile.tick(now);
    profile.handle(0, &InputEvent::Pressed(btn(1, 1)));
    assert!(bridge.borrow_mut().take_requests().is_empty(), "old connection's mutes ignored: still dark");
}

#[test]
fn reset_state_is_unknown_and_unsoloed() {
    let mut m = known([false; 4]);
    m.toggle_solo(0, Instant::now());
    m = MuteState::default();
    assert!(!m.known());
    assert_eq!(m.solo(), None);
}

#[test]
fn mixer_maps_mix_controls_and_leaves_missing_params_dark() {
    assert_eq!(target(MIXER, enc(0, 0), false), knob("drive_1"));
    assert_eq!(target(MIXER, enc(1, 2), false), knob("cut_2"));
    assert_eq!(target(MIXER, enc(2, 4), false), knob("decay_3"));
    assert_eq!(target(MIXER, enc(0, 7), false), knob("send_4"));
    assert_eq!(target(MIXER, enc(1, 1), false), None, "no per-voice LFO depth in PRK-4");
    assert_eq!(target(MIXER, enc(2, 1), false), knob("tune_1"));
    assert_eq!(target(MIXER, ControlId::Fader(2), false), knob("level_2"));
    assert_eq!(target(MIXER, ControlId::Fader(3), false), knob("send_2"));
    assert_eq!(target(MIXER, btn(1, 5), false), Some(Target::Step("filter_3".into(), 1)));
    assert_eq!(target(MIXER, btn(1, 5), true), None, "no VCF off in PRK-4");
    assert_eq!(target(MIXER, btn(0, 0), false), None, "no ALGO on MIXER");
    assert_eq!(voice_button(MIXER, btn(0, 2), false), Some((1, VoiceButton::Mute)));
    assert_eq!(voice_button(MIXER, btn(0, 3), false), Some((1, VoiceButton::Solo)));
    assert_eq!(voice_button(MIXER, btn(0, 4), true), Some((2, VoiceButton::MuteAll)));
    assert_eq!(voice_button(MIXER, btn(0, 5), true), Some((2, VoiceButton::SoloClear)));
    assert_eq!(voice_button(MIXER, btn(1, 6), false), Some((3, VoiceButton::Trig)));
    assert_eq!(voice_button(MIXER, btn(1, 6), true), Some((3, VoiceButton::Trig)));
    assert_eq!(voice_button(MIXER, btn(1, 7), true), None);
}

#[test]
fn mute_all_toggles_and_ends_solo() {
    let now = Instant::now();
    let mut m = known([false, true, false, false]);
    assert_eq!(m.toggle_all(now), vec![(0, true), (2, true), (3, true)]);
    assert!(m.all_muted());
    assert_eq!(m.toggle_all(now), vec![(0, false), (1, false), (2, false), (3, false)]);
    m.toggle_solo(1, now);
    m.toggle_all(now);
    assert_eq!(m.solo(), None, "MUTE all ends solo");
    assert!(m.all_muted());
}

#[test]
fn solo_clear_restores_and_is_a_no_op_without_solo() {
    let now = Instant::now();
    let mut m = known([false, false, true, false]);
    assert!(m.clear_solo(now).is_empty());
    m.toggle_solo(0, now);
    assert_eq!(m.clear_solo(now), vec![(1, false), (3, false)]);
    assert_eq!(m.solo(), None);
    assert!(m.muted(2) && !m.muted(1));
}

#[test]
fn encoder_on_mixer_send_releases_the_send_fader() {
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let mut profile = Prk4Profile::new(Rc::clone(&bridge));
    let params = json!({"type": "params", "params": [{"id": "send_1", "value": 0.5, "steps": null}]});
    bridge.borrow_mut().push(params);
    profile.tick(Instant::now());
    profile.enter(MIXER);
    let fader = |value: f32| InputEvent::Absolute { id: ControlId::Fader(1), value, raw: 0 };
    profile.handle(MIXER, &fader(0.51));
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1, "fader caught send_1");
    profile.handle(MIXER, &InputEvent::Relative { id: enc(0, 1), delta: 20 });
    bridge.borrow_mut().take_sets();
    profile.handle(MIXER, &fader(0.45));
    assert!(bridge.borrow_mut().take_sets().is_empty(), "encoder moved send: fader must catch again");
    profile.handle(MIXER, &fader(0.7));
    assert_eq!(bridge.borrow_mut().take_sets().len(), 1, "caught after crossing the new value");
}

#[test]
fn preset_load_drops_sets_queued_before_it() {
    let (mut profile, bridge, now) = profile_with_params();
    profile.handle(0, &InputEvent::Relative { id: enc(0, 0), delta: 2 });
    bridge.borrow_mut().push(json!({"type": "preset", "rev": 4}));
    profile.tick(now);
    assert!(bridge.borrow_mut().take_sets().is_empty(), "a set from before the load would overwrite the preset");
}
