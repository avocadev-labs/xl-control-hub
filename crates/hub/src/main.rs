//! Headless runner: connects to the Launch Control XL 3, prints a status log, and hands the device
//! back on exit (Ctrl-C). The menu bar app comes in a later task. The instrument is the one picked
//! on the OLED (Mode button, remembered in `choice.json`) while it is available; otherwise PRK-4 if
//! an instance is linked, then AVOCADO DRUMS while its link is up, then the Echo profile. Picking
//! Ableton Live or Generic MIDI hands the controller back; since the hub then cannot see the Mode
//! button, `xl-control-hub --pick auto` (or the menu bar, H10b) takes it back. `--pick <choice>` only
//! rewrites `choice.json` (without `hub.lock`) and exits; the running hub re-reads that file every
//! second and applies a changed, valid choice. A remembered hand-back is applied before the first
//! tick, so the hub never opens the ports Live owns. The hub holds `hub.lock` for its lifetime so
//! AVOCADO DRUMS leaves the controller alone (DECISIONS #7, #9).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use xl_control_hub::choice::{self, ChoiceWatcher, Route, Target};
use xl_control_hub::config::{
    CHOICE_POLL, DRUMS_ADDRESS, DRUMS_RELEASE_POLL, DRUMS_RELEASE_WARN, HUB_TAKEOVER_DELAY, LOOP_PERIOD,
};
use xl_control_hub::drums::{DrumsLink, DrumsProfile, SharedDrums};
use xl_control_hub::echo::EchoProfile;
use xl_control_hub::link::{Instance, LinkService, LinkUpdate, socket_dir};
use xl_control_hub::lock::{HubLock, drums_holds_device, support_dir, wait_for_release};
use xl_control_hub::midi::MidirProvider;
use xl_control_hub::picker;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};
use xl_control_hub::{Hub, ProfileManager};

/// Profile indices in the manager.
const ECHO: usize = 0;
const PRK4: usize = 1;
const DRUMS: usize = 2;

const USAGE: &str = "usage: xl-control-hub [--pick auto|drums|ableton|generic|prk4:<pid>-<instance>]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => {}
        ["--pick", arg] => pick_and_exit(arg),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
    let running = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&running);
    if let Err(e) = ctrlc::set_handler(move || flag.store(false, Ordering::SeqCst)) {
        eprintln!("xl-control-hub: cannot install Ctrl-C handler: {e}");
        std::process::exit(1);
    }
    let Some(dir) = support_dir() else {
        eprintln!("xl-control-hub: cannot take the hub lock: no HOME");
        std::process::exit(1);
    };
    let _lock = match HubLock::acquire(&dir) {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("xl-control-hub: cannot take the hub lock: {e}");
            std::process::exit(1);
        }
    };
    // AVOCADO DRUMS sees the lock and hands the controller back; the hub opens it only once AVOCADO
    // DRUMS' release lock is free (DECISIONS #8). The delay covers builds without that lock.
    std::thread::sleep(HUB_TAKEOVER_DELAY);
    let released = wait_for_release(
        || drums_holds_device(&dir),
        &running,
        DRUMS_RELEASE_WARN,
        DRUMS_RELEASE_POLL,
        |line| {
            println!("xl-control-hub: {line}");
        },
    );
    if !released {
        return;
    }
    let Ok(drums_address) = DRUMS_ADDRESS.parse() else { unreachable!("constant address") };
    let drums: SharedDrums = Rc::new(RefCell::new(DrumsLink::new(drums_address)));
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let Some(profiles) = ProfileManager::new(vec![
        Box::new(EchoProfile::default()),
        Box::new(Prk4Profile::new(Rc::clone(&bridge))),
        Box::new(DrumsProfile::new(Rc::clone(&drums))),
    ]) else {
        unreachable!("profiles are always given");
    };
    let mut hub = Hub::new(MidirProvider::default(), profiles);
    let link = socket_dir().and_then(|dir| match LinkService::start(dir) {
        Ok(link) => Some(link),
        Err(e) => {
            eprintln!("xl-control-hub: no PRK-4 link thread: {e}");
            None
        }
    });
    let mut choice = choice::load(&dir);
    let mut watcher = ChoiceWatcher::default();
    watcher.note(choice.as_ref());
    if let Some(Target::Handback(kind)) = choice {
        hub.hand_back(kind);
    }
    let mut next_choice_poll = Instant::now() + CHOICE_POLL;
    let mut links = Links::default();
    println!("xl-control-hub: waiting for the Launch Control XL 3 (Ctrl-C to quit)");
    while running.load(Ordering::SeqCst) {
        hub.tick(Instant::now());
        hub.take_status().iter().for_each(|line| println!("{line}"));
        if let Some(pick) = hub.take_pick() {
            choice = Some(pick);
            remember(&dir, choice.as_ref());
            watcher.note(choice.as_ref());
        }
        if Instant::now() >= next_choice_poll {
            next_choice_poll = Instant::now() + CHOICE_POLL;
            if let Some(changed) = watcher.poll(&dir) {
                println!("instrument choice changed: {changed:?}");
                choice = changed;
            }
        }
        if let Some(link) = link.as_ref() {
            poll_link(link, &bridge, &mut links);
        }
        drums.borrow_mut().poll(Instant::now());
        drums.borrow_mut().take_status().iter().for_each(|line| println!("{line}"));
        let drums_up = drums.borrow().connected();
        let keys: Vec<String> = links.instances.iter().map(|i| i.key.clone()).collect();
        let route = choice::resolve(choice.as_ref(), &keys, links.picked.as_deref(), drums_up);
        hub.set_instruments(picker::entries(&links.instances, drums_up));
        apply_route(&mut hub, link.as_ref(), &mut links, &route);
        std::thread::sleep(LOOP_PERIOD);
    }
    hub.shutdown();
    hub.take_status().iter().for_each(|line| println!("{line}"));
}

/// What the PRK-4 link last reported: the instances and the picked one.
#[derive(Default)]
struct Links {
    instances: Vec<Instance>,
    picked: Option<String>,
}

/// `--pick`: writes the choice for the running hub to pick up (no `hub.lock`, so it works while the
/// hub runs) and exits.
fn pick_and_exit(arg: &str) -> ! {
    let picked = choice::parse_pick(arg).unwrap_or_else(|e| {
        eprintln!("xl-control-hub: {e}\n{USAGE}");
        std::process::exit(2);
    });
    let Some(dir) = support_dir() else {
        eprintln!("xl-control-hub: cannot save the instrument choice: no HOME");
        std::process::exit(1);
    };
    match choice::save(&dir, picked.as_ref()) {
        Ok(()) => {
            println!("instrument choice saved: {picked:?}; a running hub applies it within a second");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("xl-control-hub: cannot save the instrument choice: {e}");
            std::process::exit(1);
        }
    }
}

/// Saves the choice, reporting (not failing) when the settings file cannot be written.
fn remember(dir: &Path, choice: Option<&Target>) {
    match choice::save(dir, choice) {
        Ok(()) => println!("instrument choice: {choice:?}"),
        Err(e) => eprintln!("xl-control-hub: cannot save the instrument choice: {e}"),
    }
}

/// Makes the hub run `route`: picks the PRK-4 instance, switches profile, or hands the controller back.
fn apply_route(hub: &mut Hub<MidirProvider>, link: Option<&LinkService>, links: &mut Links, route: &Route) {
    let (profile, current) = match route {
        Route::Handback(kind) => {
            // Echo is the idle profile: leaving PRK-4 or AVOCADO DRUMS releases what they hold.
            if hub.profiles().active() != ECHO {
                hub.switch_profile(ECHO);
            }
            hub.hand_back(*kind);
            return;
        }
        Route::Prk4(key) => {
            if links.picked.as_ref() != Some(key) {
                link.inspect(|l| l.pick(key));
                links.picked = Some(key.clone());
            }
            (PRK4, Some(Target::Prk4(key.clone())))
        }
        Route::Drums => (DRUMS, Some(Target::Drums)),
        Route::Echo => (ECHO, None),
    };
    hub.resume();
    hub.set_current(current);
    if hub.profiles().active() != profile {
        hub.switch_profile(profile);
    }
}

/// Prints the link thread's log, records the instance list, and moves values between the link and
/// the PRK-4 profile. Never blocks: the link runs on its own thread.
fn poll_link(link: &LinkService, bridge: &SharedBridge, links: &mut Links) {
    for update in link.poll() {
        match update {
            LinkUpdate::Status(line) => println!("{line}"),
            LinkUpdate::Instances { list, picked } => {
                links.instances = list;
                links.picked = picked;
            }
            LinkUpdate::Connected => bridge.borrow_mut().reconnected(),
            LinkUpdate::Reply(Ok(frame)) | LinkUpdate::Event(frame) => bridge.borrow_mut().push(frame),
            LinkUpdate::Reply(Err(e)) => println!("link: {e}"),
        }
    }
    let mut bridge = bridge.borrow_mut();
    for (id, value) in bridge.take_sets() {
        link.set(&id, value);
    }
    for id in bridge.take_gets() {
        link.request(serde_json::json!({"type": "get", "id": id}));
    }
    for request in bridge.take_requests() {
        link.request(request);
    }
    if bridge.take_relist() {
        link.request(serde_json::json!({"type": "list"}));
    }
}
