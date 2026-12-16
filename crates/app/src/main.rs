//! XL Control Hub menu bar app: takes `hub.lock` (only one Hub), starts the Hub session on its own
//! thread, then runs the status item and the window on the main thread until Quit, which hands the
//! controller back before the app exits.

mod shell;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use xl_control_hub::lock::{HubLock, support_dir};
use xl_control_hub_app::hub_thread;

fn main() {
    let Some(dir) = support_dir() else { fail("cannot take the hub lock: no HOME") };
    let lock = HubLock::acquire(&dir).unwrap_or_else(|e| fail(&format!("cannot take the hub lock: {e}")));
    let running = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&running);
    // SIGTERM (install script, logout) quits like the menu: the shell sees `running` clear.
    if let Err(e) = ctrlc::set_handler(move || flag.store(false, Ordering::SeqCst)) {
        fail(&format!("cannot install the quit handler: {e}"));
    }
    let hub = hub_thread::spawn(dir.clone(), Arc::clone(&running))
        .unwrap_or_else(|e| fail(&format!("cannot start the hub thread: {e}")));
    shell::run(hub, running, lock, dir)
}

fn fail(message: &str) -> ! {
    eprintln!("xl-control-hub-app: {message}");
    std::process::exit(1);
}
