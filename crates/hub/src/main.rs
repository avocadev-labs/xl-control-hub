//! Headless runner: connects to the Launch Control XL 3, runs the Echo profile, prints a status
//! log, and hands the device back on exit (Ctrl-C). The menu bar app comes in a later task.
//! PRK-4 instances found over the link are listed in the log; with none picked, the first one
//! is picked (the instance menu is H10).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use xl_control_hub::config::LOOP_PERIOD;
use xl_control_hub::echo::EchoProfile;
use xl_control_hub::link::{LinkService, LinkUpdate, socket_dir};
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
            poll_link(link);
        }
        std::thread::sleep(LOOP_PERIOD);
    }
    hub.shutdown();
    hub.take_status().iter().for_each(|line| println!("{line}"));
}

/// Prints the link thread's log and picks the first instance when none (or a gone one) is picked.
/// Never blocks: the link runs on its own thread.
fn poll_link(link: &LinkService) {
    for update in link.poll() {
        match update {
            LinkUpdate::Status(line) => println!("{line}"),
            LinkUpdate::Instances { list, picked } => {
                let unpicked = picked.is_none_or(|k| list.iter().all(|i| i.key != k));
                if let Some(first) = list.first().filter(|_| unpicked) {
                    link.pick(&first.key);
                }
            }
            LinkUpdate::Reply(_) => {}
        }
    }
}
