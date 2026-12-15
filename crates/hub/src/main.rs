//! Headless runner: connects to the Launch Control XL 3, runs the Echo profile, prints a status
//! log, and hands the device back on exit (Ctrl-C). The menu bar app comes in a later task.
//! PRK-4 instances found over the link are listed in the log; with none picked, the first one
//! is picked (the instance menu is H10).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use xl_control_hub::config::LOOP_PERIOD;
use xl_control_hub::echo::EchoProfile;
use xl_control_hub::link::{LinkManager, socket_dir};
use xl_control_hub::midi::MidirProvider;
use xl_control_hub::{Hub, ProfileManager};

fn main() {
    let running = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&running);
    if let Err(e) = ctrlc::set_handler(move || flag.store(false, Ordering::SeqCst)) {
        eprintln!("xl-control-hub: cannot install Ctrl-C handler: {e}");
        std::process::exit(1);
    }
    let Some(profiles) = ProfileManager::new(vec![Box::new(EchoProfile::default())]) else {
        unreachable!("one profile is always given");
    };
    let mut hub = Hub::new(MidirProvider::default(), profiles);
    let mut link = socket_dir().map(LinkManager::new);
    println!("xl-control-hub: waiting for the Launch Control XL 3 (Ctrl-C to quit)");
    while running.load(Ordering::SeqCst) {
        hub.tick(Instant::now());
        hub.take_status().iter().for_each(|line| println!("{line}"));
        if let Some(link) = link.as_mut() {
            tick_link(link, Instant::now());
        }
        std::thread::sleep(LOOP_PERIOD);
    }
    hub.shutdown();
    hub.take_status().iter().for_each(|line| println!("{line}"));
}

/// Rescans PRK-4 instances, picks the first one when none is picked, prints the log.
fn tick_link(link: &mut LinkManager, now: Instant) {
    link.tick(now);
    let unpicked = link.picked().is_none_or(|k| link.instances().iter().all(|i| i.key != k));
    if let Some(first) = link.instances().first().filter(|_| unpicked) {
        let key = first.key.clone();
        link.pick(&key);
    }
    link.take_status().iter().for_each(|line| println!("{line}"));
}
