//! Headless runner: connects to the Launch Control XL 3, runs the Echo profile, prints a status
//! log, and hands the device back on exit (Ctrl-C). The menu bar app comes in a later task.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use xl_control_hub::config::LOOP_PERIOD;
use xl_control_hub::echo::EchoProfile;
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
    println!("xl-control-hub: waiting for the Launch Control XL 3 (Ctrl-C to quit)");
    while running.load(Ordering::SeqCst) {
        hub.tick(Instant::now());
        hub.take_status().iter().for_each(|line| println!("{line}"));
        std::thread::sleep(LOOP_PERIOD);
    }
    hub.shutdown();
    hub.take_status().iter().for_each(|line| println!("{line}"));
}
