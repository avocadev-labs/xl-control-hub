//! The always-present instrument app entries (PRK-4 and others) and the launch-then-pick logic,
//! with a fake system.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use xl_control_hub_app::instrument_app::{self, AppWorker, LaunchOutcome, System, launch_then_link, linked_pick};
use xl_control_hub_app::menu::{self, Entry};
use xl_control_hub_app::registry::{self, InstrumentApp, Link};

const STANDALONE: &str = "/Applications/PRK-4.app";
const LIVE: &str = "/Applications/Ableton Live 12 Suite.app";

const LAUNCH_PRK4: &str = "launch:com.avocado.prk4";

fn prk4_only() -> Vec<InstrumentApp> {
    registry::with_fallback(Vec::new())
}

fn snapshot(prk4: &[(&str, &str)], current: &str) -> serde_json::Value {
    let mut choices = vec![json!({"id": "auto", "label": "Automatic"})];
    choices.extend(prk4.iter().map(|(key, label)| json!({"id": format!("prk4:{key}"), "label": label})));
    choices.push(json!({"id": "ableton", "label": "ABLETON LIVE"}));
    json!({"connected": true, "profile": "Echo", "choice": current, "choices": choices})
}

fn picks(entries: &[Entry]) -> Vec<(String, String, bool)> {
    entries
        .iter()
        .filter_map(|e| match e {
            Entry::Pick { id, label, checked } => Some((id.clone(), label.clone(), *checked)),
            _ => None,
        })
        .collect()
}

fn pick(id: &str, label: &str, checked: bool) -> (String, String, bool) {
    (id.into(), label.into(), checked)
}

#[test]
fn prk4_is_listed_even_when_nothing_runs() {
    let entries = menu::entries(Some(&snapshot(&[], "auto")), None, &prk4_only(), &|_| None);
    assert_eq!(
        picks(&entries),
        vec![
            pick("pick:auto", "Automatic", true),
            pick(LAUNCH_PRK4, "PRK-4", false),
            pick("pick:ableton", "ABLETON LIVE", false)
        ]
    );
}

#[test]
fn a_running_standalone_replaces_the_launch_entry_and_plugins_stay() {
    let snap = snapshot(&[("7-1", "PRK-4 \"Bass\""), ("9-1", "PRK-4 pid 9")], "prk4:9-1");
    let entries =
        menu::entries(Some(&snap), None, &prk4_only(), &|pid| (pid == 9).then(|| registry::PRK4_BUNDLE_ID.into()));
    assert_eq!(
        picks(&entries),
        vec![
            pick("pick:auto", "Automatic", false),
            pick("pick:prk4:7-1", "PRK-4 \"Bass\"", false),
            pick("pick:prk4:9-1", "PRK-4", true),
            pick("pick:ableton", "ABLETON LIVE", false),
        ]
    );
    assert_eq!(menu::prk4_pids(Some(&snap)), vec![7, 9]);
}

#[test]
fn only_plugin_instances_still_get_the_launch_entry() {
    let snap = snapshot(&[("7-1", "PRK-4 \"Bass\"")], "auto");
    let ids: Vec<String> =
        picks(&menu::entries(Some(&snap), None, &prk4_only(), &|_| None)).into_iter().map(|p| p.0).collect();
    assert_eq!(ids, ["pick:auto", LAUNCH_PRK4, "pick:prk4:7-1", "pick:ableton"]);
}

#[test]
fn bundle_paths_and_keys() {
    assert_eq!(instrument_app::bundle_of("/Applications/PRK-4.app/Contents/MacOS/PRK-4"), Some(STANDALONE));
    assert_eq!(instrument_app::bundle_of("/usr/bin/true"), None);
    let apps = prk4_only();
    assert_eq!(instrument_app::app_for(&apps, STANDALONE).map(|a| a.name.as_str()), Some("PRK-4"));
    assert!(instrument_app::app_for(&apps, "/Users/x/Applications/PRK-4.app").is_none(), "other path, other app");
    assert!(instrument_app::app_for(&apps, LIVE).is_none());
    assert_eq!(instrument_app::key_pid("123-4"), Some(123));
    assert_eq!(instrument_app::key_pid("x"), None);
}

/// Fake: pid 7 is a plugin in Live, pid 9 the standalone; records launches and activations.
#[derive(Default)]
struct Fake {
    launch_fails: bool,
    calls: Mutex<Vec<String>>,
}

impl System for Fake {
    fn app_bundle(&self, pid: u32) -> Result<Option<String>, String> {
        Ok(match pid {
            7 => Some(LIVE.into()),
            9 => Some(STANDALONE.into()),
            _ => None,
        })
    }
    fn launch(&self, bundle_id: &str) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("launch {bundle_id}"));
        if self.launch_fails { Err("no such app".into()) } else { Ok(()) }
    }
    fn activate(&self, bundle: &str) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("activate {bundle}"));
        Ok(())
    }
}

const FAST: Duration = Duration::from_millis(1);

#[test]
fn launches_then_picks_once_the_standalone_links() {
    let fake = Fake::default();
    let polls = Mutex::new(0);
    let linked = || {
        let mut n = polls.lock().unwrap();
        *n += 1;
        if *n > 3 { vec!["prk4:7-1".to_string(), "prk4:9-1".to_string()] } else { vec!["prk4:7-1".to_string()] }
    };
    assert_eq!(
        launch_then_link(&fake, &registry::prk4_fallback(), &linked, Duration::from_secs(5), FAST),
        LaunchOutcome::Linked("prk4:9-1".into())
    );
    assert_eq!(
        *fake.calls.lock().unwrap(),
        [format!("launch {}", registry::PRK4_BUNDLE_ID), format!("activate {STANDALONE}")]
    );
}

#[test]
fn a_running_standalone_is_not_launched_again() {
    let fake = Fake::default();
    let linked = || vec!["prk4:9-1".to_string()];
    assert_eq!(
        launch_then_link(&fake, &registry::prk4_fallback(), &linked, Duration::from_secs(5), FAST),
        LaunchOutcome::Linked("prk4:9-1".into())
    );
    assert_eq!(*fake.calls.lock().unwrap(), [format!("activate {STANDALONE}")]);
}

#[test]
fn never_linking_or_failing_to_launch_reports_and_picks_nothing() {
    let fake = Fake::default();
    let linked = || vec!["prk4:7-1".to_string()];
    let outcome = launch_then_link(&fake, &registry::prk4_fallback(), &linked, Duration::from_millis(20), FAST);
    assert!(matches!(outcome, LaunchOutcome::Failed(ref why) if why.contains("did not link")), "{outcome:?}");
    let failing = Fake { launch_fails: true, ..Fake::default() };
    let outcome = launch_then_link(&failing, &registry::prk4_fallback(), &linked, Duration::from_secs(5), FAST);
    assert!(matches!(outcome, LaunchOutcome::Failed(ref why) if why.contains("did not start")), "{outcome:?}");
}

#[test]
fn a_pick_made_during_the_launch_wait_is_not_overwritten() {
    let linked = LaunchOutcome::Linked("prk4:9-1".into());
    assert_eq!(linked_pick(&linked, 3, 3), Some("prk4:9-1"));
    // click at generation 3, the user then picks another instrument (generation 4), then the link arrives
    assert_eq!(linked_pick(&linked, 3, 4), None);
    assert_eq!(linked_pick(&LaunchOutcome::Failed("x".into()), 3, 3), None);
}

/// pid 9's first lookup fails, later ones succeed.
struct FlakyPs(Mutex<u32>);

impl System for FlakyPs {
    fn app_bundle(&self, _pid: u32) -> Result<Option<String>, String> {
        let mut calls = self.0.lock().unwrap();
        *calls += 1;
        if *calls == 1 { Err("ps: spawn failed".into()) } else { Ok(Some(STANDALONE.into())) }
    }
    fn launch(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn activate(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn a_failed_lookup_is_retried_and_a_new_pid_is_held_back_until_answered() {
    let worker = AppWorker::new(Arc::new(FlakyPs(Mutex::new(0))));
    let first = worker.standalone_pids(&[9], &prk4_only());
    assert_eq!(first.pending, HashSet::from([9]), "the new pid is held back, not listed as a plugin");
    assert!(first.found.is_empty());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let now = worker.standalone_pids(&[9], &prk4_only());
        if now.found.contains_key(&9) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the failed lookup was never retried");
        std::thread::sleep(FAST);
    }
}

#[test]
fn pending_pids_are_left_out_of_the_menu_snapshot() {
    let snap = snapshot(&[("7-1", "a"), ("9-1", "b")], "auto");
    let held = menu::without_pids(&snap, &HashSet::from([9]));
    assert_eq!(menu::prk4_pids(Some(&held)), vec![7]);
}

fn never_spawns(_: &str, _: Box<dyn FnOnce() + Send>) -> bool {
    false
}

#[test]
fn a_lookup_that_cannot_start_is_listed_at_once() {
    let worker = AppWorker::with_spawner(Arc::new(Fake::default()), never_spawns);
    let result = worker.standalone_pids(&[9], &prk4_only());
    assert!(result.pending.is_empty(), "a pid whose lookup never started must not stay hidden");
    assert!(result.found.is_empty());
}

/// `app_bundle` blocks until the test drops the sender (a hung `ps`).
struct Stuck(Mutex<std::sync::mpsc::Receiver<()>>);

impl System for Stuck {
    fn app_bundle(&self, _pid: u32) -> Result<Option<String>, String> {
        let _ = self.0.lock().unwrap().recv();
        Ok(None)
    }
    fn launch(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn activate(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn a_stuck_first_lookup_is_listed_after_the_timeout() {
    let (release, gate) = std::sync::mpsc::channel();
    let worker = AppWorker::new(Arc::new(Stuck(Mutex::new(gate))));
    let start = std::time::Instant::now();
    assert_eq!(worker.standalone_pids_at(&[9], &prk4_only(), start).pending, HashSet::from([9]));
    let almost = start + instrument_app::FIRST_LOOKUP_TIMEOUT - FAST;
    assert_eq!(worker.standalone_pids_at(&[9], &prk4_only(), almost).pending, HashSet::from([9]), "still held back");
    let late = start + instrument_app::FIRST_LOOKUP_TIMEOUT;
    assert!(
        worker.standalone_pids_at(&[9], &prk4_only(), late).pending.is_empty(),
        "listed as a plugin after the timeout"
    );
    drop(release);
}

fn app(name: &str, bundle_id: &str, folder: &str) -> InstrumentApp {
    InstrumentApp { name: name.into(), bundle_id: bundle_id.into(), bundle: folder.into(), link: Link::Prk4Socket }
}

fn three_apps() -> Vec<InstrumentApp> {
    registry::with_fallback(vec![
        app("TRI BASS", "com.avocado.tribass", "/Applications/TRI BASS.app"),
        app("ZED", "com.avocado.zed", "/Users/x/Applications/ZED.app"),
    ])
}

#[test]
fn every_app_gets_an_entry_and_a_linked_standalone_takes_its_place_once() {
    // pid 9 = PRK-4 standalone, pid 11 = TRI BASS standalone, linked twice (two instances), pid 7 a plugin
    let snap = snapshot(&[("7-1", "PRK-4 \"Bass\""), ("11-1", "PRK-4 pid 11"), ("11-2", "PRK-4 pid 11 #2")], "auto");
    let standalone = |pid| (pid == 11).then(|| "com.avocado.tribass".to_string());
    let entries = menu::entries(Some(&snap), None, &three_apps(), &standalone);
    assert_eq!(
        picks(&entries),
        vec![
            pick("pick:auto", "Automatic", true),
            pick(LAUNCH_PRK4, "PRK-4", false),
            pick("launch:com.avocado.zed", "ZED", false),
            pick("pick:prk4:7-1", "PRK-4 \"Bass\"", false),
            pick("pick:prk4:11-1", "TRI BASS", false),
            pick("pick:prk4:11-2", "PRK-4 pid 11 #2", false),
            pick("pick:ableton", "ABLETON LIVE", false),
        ]
    );
    let labels: Vec<String> = picks(&entries).into_iter().map(|p| p.1).collect();
    for name in ["PRK-4", "TRI BASS", "ZED"] {
        assert_eq!(labels.iter().filter(|l| *l == name).count(), 1, "{name} listed exactly once");
    }
}

#[test]
fn launch_ids_resolve_only_to_listed_apps() {
    let apps = three_apps();
    assert_eq!(menu::launch_target("launch:com.avocado.zed", &apps).map(|a| a.name.as_str()), Some("ZED"));
    assert!(menu::launch_target("launch:com.evil", &apps).is_none());
    assert!(menu::launch_target("pick:auto", &apps).is_none());
}

#[test]
fn the_worker_maps_each_pid_to_its_app() {
    struct Two;
    impl System for Two {
        fn app_bundle(&self, pid: u32) -> Result<Option<String>, String> {
            Ok(Some(if pid == 11 { "/Applications/TRI BASS.app".into() } else { STANDALONE.into() }))
        }
        fn launch(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn activate(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    let worker = AppWorker::new(Arc::new(Two));
    let apps = three_apps();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let known = worker.standalone_pids(&[9, 11], &apps);
        if known.found.len() == 2 {
            assert_eq!(known.found[&9], registry::PRK4_BUNDLE_ID);
            assert_eq!(known.found[&11], "com.avocado.tribass");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "lookups never answered");
        std::thread::sleep(FAST);
    }
}

const DRUMS_BUNDLE: &str = "/Applications/AVOCADO DRUMS.app";
const DRUMS_ID: &str = "com.avocadev.avocado-drums";

fn drums_app() -> InstrumentApp {
    InstrumentApp {
        name: "LAUNCHCONTROL DRUMS".into(),
        bundle_id: DRUMS_ID.into(),
        bundle: DRUMS_BUNDLE.into(),
        link: Link::DrumsTcp,
    }
}

fn drums_snapshot(up: bool) -> serde_json::Value {
    let mut choices = vec![json!({"id": "auto", "label": "Automatic"})];
    if up {
        choices.push(json!({"id": "drums", "label": "LAUNCHCONTROL DRUMS"}));
    }
    choices.push(json!({"id": "ableton", "label": "ABLETON LIVE"}));
    json!({"connected": true, "profile": "Echo", "choice": "auto", "choices": choices})
}

#[test]
fn drums_builtin_entry_stays_until_a_marked_app_is_found() {
    let entries = menu::entries(Some(&drums_snapshot(true)), None, &prk4_only(), &|_| None);
    assert!(picks(&entries).contains(&pick("pick:drums", "LAUNCHCONTROL DRUMS", false)));
    let entries = menu::entries(Some(&drums_snapshot(false)), None, &prk4_only(), &|_| None);
    assert!(!picks(&entries).iter().any(|(_, label, _)| label.contains("DRUMS")));
}

#[test]
fn a_marked_drums_app_swaps_launch_and_pick_without_duplicates() {
    let apps = registry::with_fallback(vec![drums_app()]);
    let down = picks(&menu::entries(Some(&drums_snapshot(false)), None, &apps, &|_| None));
    let launch = format!("launch:{DRUMS_ID}");
    assert!(down.contains(&pick(&launch, "LAUNCHCONTROL DRUMS", false)), "{down:?}");
    let up = picks(&menu::entries(Some(&drums_snapshot(true)), None, &apps, &|_| None));
    let drums: Vec<_> = up.iter().filter(|(_, label, _)| label == "LAUNCHCONTROL DRUMS").collect();
    assert_eq!(drums, [&pick("pick:drums", "LAUNCHCONTROL DRUMS", false)], "one entry, same menu id as built-in");
    assert_eq!(menu::launch_target(&launch, &apps), Some(&drums_app()));
}

#[test]
fn drums_launches_then_picks_once_its_link_is_up() {
    let fake = Fake::default();
    let polls = Mutex::new(0);
    let linked = || {
        let mut n = polls.lock().unwrap();
        *n += 1;
        if *n > 2 { vec!["auto".to_string(), "drums".to_string()] } else { vec!["auto".to_string()] }
    };
    let outcome = launch_then_link(&fake, &drums_app(), &linked, Duration::from_secs(5), FAST);
    assert_eq!(outcome, LaunchOutcome::Linked("drums".into()));
    assert_eq!(*fake.calls.lock().unwrap(), [format!("launch {DRUMS_ID}"), format!("activate {DRUMS_BUNDLE}")]);
}

#[test]
fn running_drums_is_picked_and_activated_not_launched() {
    let fake = Fake::default();
    let linked = || vec!["prk4:9-1".to_string(), "drums".to_string()];
    let outcome = launch_then_link(&fake, &drums_app(), &linked, Duration::from_secs(5), FAST);
    assert_eq!(outcome, LaunchOutcome::Linked("drums".into()));
    assert_eq!(*fake.calls.lock().unwrap(), [format!("activate {DRUMS_BUNDLE}")]);
}

fn infos(entries: &[Entry]) -> Vec<String> {
    entries.iter().filter_map(|e| if let Entry::Info(t) = e { Some(t.clone()) } else { None }).collect()
}

#[test]
fn quasar_sits_under_dfam_and_is_greyed_out_while_not_running() {
    let apps = registry::with_fallback(vec![app("DFAM COMPANION", "com.avocado.dfam", "/Applications/DFAM.app")]);
    let entries = menu::entries(Some(&snapshot(&[], "auto")), None, &apps, &|_| None);
    let at = entries.iter().position(|e| *e == Entry::Info("QUASAR-23 not running".into())).expect("greyed line");
    assert!(matches!(&entries[at - 1], Entry::Pick { label, .. } if label == "DFAM COMPANION"));

    let snap = snapshot(&[("7-1", "PRK-4 \"Bass\""), ("8-1", "QUASAR-23")], "prk4:8-1");
    let entries = menu::entries(Some(&snap), None, &apps, &|_| None);
    let labels: Vec<String> = picks(&entries).into_iter().map(|p| p.1).collect();
    let dfam = labels.iter().position(|l| l == "DFAM COMPANION").expect("dfam");
    assert_eq!(labels[dfam + 1], "QUASAR-23");
    assert!(picks(&entries).contains(&pick("pick:prk4:8-1", "QUASAR-23", true)));
    assert!(!infos(&entries).iter().any(|t| t.contains("not running")));
}
