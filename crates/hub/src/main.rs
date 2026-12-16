//! Headless runner: connects to the Launch Control XL 3, prints a status log, and hands the device
//! back on exit (Ctrl-C). The menu bar app comes in a later task. PRK-4 instances found over the
//! link are listed in the log; with none picked, the first one is picked (the instance menu is
//! H10). The PRK-4 profile runs while an instance is picked; otherwise the AVOCADO DRUMS profile
//! while AVOCADO DRUMS answers on its link; the Echo profile otherwise. The instrument picker (H10)
//! will make this a user choice. The hub holds `hub.lock` for its lifetime so AVOCADO DRUMS leaves
//! the controller alone (DECISIONS #7).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use xl_control_hub::config::{DRUMS_ADDRESS, DRUMS_RELEASE_POLL, DRUMS_RELEASE_WARN, HUB_TAKEOVER_DELAY, LOOP_PERIOD};
use xl_control_hub::drums::{DrumsLink, DrumsProfile, SharedDrums};
use xl_control_hub::echo::EchoProfile;
use xl_control_hub::link::{LinkService, LinkUpdate, socket_dir};
use xl_control_hub::lock::{HubLock, drums_holds_device, support_dir, wait_for_release};
use xl_control_hub::midi::MidirProvider;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};
use xl_control_hub::{Hub, ProfileManager};

/// Profile indices in the manager.
const ECHO: usize = 0;
const PRK4: usize = 1;
const DRUMS: usize = 2;

fn main() {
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
    let mut prk4_linked = false;
    println!("xl-control-hub: waiting for the Launch Control XL 3 (Ctrl-C to quit)");
    while running.load(Ordering::SeqCst) {
        hub.tick(Instant::now());
        hub.take_status().iter().for_each(|line| println!("{line}"));
        if let Some(link) = link.as_ref() {
            prk4_linked = poll_link(link, &bridge).unwrap_or(prk4_linked);
        }
        drums.borrow_mut().poll(Instant::now());
        drums.borrow_mut().take_status().iter().for_each(|line| println!("{line}"));
        let want = choose_profile(prk4_linked, drums.borrow().connected());
        if hub.profiles().active() != want {
            hub.switch_profile(want);
        }
        std::thread::sleep(LOOP_PERIOD);
    }
    hub.shutdown();
    hub.take_status().iter().for_each(|line| println!("{line}"));
}

/// PRK-4 wins while an instance is linked, then AVOCADO DRUMS while its link is up, else Echo.
fn choose_profile(prk4_linked: bool, drums_linked: bool) -> usize {
    match (prk4_linked, drums_linked) {
        (true, _) => PRK4,
        (false, true) => DRUMS,
        (false, false) => ECHO,
    }
}

/// Prints the link thread's log, picks the first instance when none (or a gone one) is picked,
/// and moves values between the link and the PRK-4 profile. Never blocks: the link runs on its own
/// thread. Returns whether any PRK-4 instance is listed, if the list changed.
fn poll_link(link: &LinkService, bridge: &SharedBridge) -> Option<bool> {
    let mut linked = None;
    for update in link.poll() {
        match update {
            LinkUpdate::Status(line) => println!("{line}"),
            LinkUpdate::Instances { list, picked } => {
                let listed = picked.as_ref().is_some_and(|k| list.iter().any(|i| &i.key == k));
                if let Some(first) = list.first().filter(|_| !listed) {
                    link.pick(&first.key);
                }
                linked = Some(!list.is_empty());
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
    linked
}
