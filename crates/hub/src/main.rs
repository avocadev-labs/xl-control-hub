//! Headless runner: connects to the Launch Control XL 3, prints a status log, and hands the device
//! back on exit (Ctrl-C). The menu bar app comes in a later task. PRK-4 instances found over the
//! link are listed in the log; with none picked, the first one is picked (the instance menu is
//! H10). The PRK-4 profile runs while an instance is picked, the Echo profile otherwise.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use xl_control_hub::config::LOOP_PERIOD;
use xl_control_hub::echo::EchoProfile;
use xl_control_hub::link::{LinkService, LinkUpdate, socket_dir};
use xl_control_hub::midi::MidirProvider;
use xl_control_hub::prk4::{LinkBridge, Prk4Profile, SharedBridge};
use xl_control_hub::{Hub, PortProvider, ProfileManager};

/// Profile indices in the manager.
const ECHO: usize = 0;
const PRK4: usize = 1;

fn main() {
    let running = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&running);
    if let Err(e) = ctrlc::set_handler(move || flag.store(false, Ordering::SeqCst)) {
        eprintln!("xl-control-hub: cannot install Ctrl-C handler: {e}");
        std::process::exit(1);
    }
    let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
    let Some(profiles) =
        ProfileManager::new(vec![Box::new(EchoProfile::default()), Box::new(Prk4Profile::new(Rc::clone(&bridge)))])
    else {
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
    println!("xl-control-hub: waiting for the Launch Control XL 3 (Ctrl-C to quit)");
    while running.load(Ordering::SeqCst) {
        hub.tick(Instant::now());
        hub.take_status().iter().for_each(|line| println!("{line}"));
        if let Some(link) = link.as_ref() {
            poll_link(link, &mut hub, &bridge);
        }
        std::thread::sleep(LOOP_PERIOD);
    }
    hub.shutdown();
    hub.take_status().iter().for_each(|line| println!("{line}"));
}

/// Prints the link thread's log, picks the first instance when none (or a gone one) is picked,
/// runs the PRK-4 profile while one is picked, and moves values between the link and the profile.
/// Never blocks: the link runs on its own thread.
fn poll_link<P: PortProvider>(link: &LinkService, hub: &mut Hub<P>, bridge: &SharedBridge) {
    for update in link.poll() {
        match update {
            LinkUpdate::Status(line) => println!("{line}"),
            LinkUpdate::Instances { list, picked } => {
                let listed = picked.as_ref().is_some_and(|k| list.iter().any(|i| &i.key == k));
                if let Some(first) = list.first().filter(|_| !listed) {
                    link.pick(&first.key);
                }
                let want = if list.is_empty() { ECHO } else { PRK4 };
                if hub.profiles().active() != want {
                    hub.switch_profile(want);
                }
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
