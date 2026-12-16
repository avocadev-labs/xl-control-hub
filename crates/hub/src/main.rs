//! Headless runner: connects to the Launch Control XL 3, prints a status log, and hands the device
//! back on exit (Ctrl-C). The menu bar app (`crates/app`) runs the same session. The instrument is the one picked
//! on the OLED (Mode button, remembered in `choice.json`) while it is available; otherwise PRK-4 if
//! an instance is linked, then AVOCADO DRUMS while its link is up, then the Echo profile. Picking
//! Ableton Live or Generic MIDI hands the controller back; since the hub then cannot see the Mode
//! button, `xl-control-hub --pick auto` (or the menu bar, H10b) takes it back. `--pick <choice>` only
//! rewrites `choice.json` (without `hub.lock`) and exits; the running hub re-reads that file every
//! second and applies a changed, valid choice. A remembered hand-back is applied before the first
//! tick, so the hub never opens the ports Live owns. The hub holds `hub.lock` for its lifetime so
//! AVOCADO DRUMS leaves the controller alone (DECISIONS #7, #9). `--export <path>` / `--import <path>`
//! write or apply a settings file (DECISIONS #11); like `--pick` they need no `hub.lock`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use xl_control_hub::choice;
use xl_control_hub::lock::{HubLock, support_dir};
use xl_control_hub::session::{self, SessionIo};
use xl_control_hub::settings;

const USAGE: &str = "usage: xl-control-hub [--pick auto|drums|ableton|generic|prk4:<pid>-<instance> | --export <path> | --import <path>]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => {}
        ["--pick", arg] => pick_and_exit(arg),
        ["--export", path] => exit_with(export(std::path::Path::new(path))),
        ["--import", path] => exit_with(import(std::path::Path::new(path))),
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
    session::run(&dir, &running, &mut Stdout);
}

/// Session output for the terminal.
struct Stdout;

impl SessionIo for Stdout {
    fn status(&mut self, line: &str) {
        println!("{line}");
    }

    fn error(&mut self, line: &str) {
        eprintln!("xl-control-hub: {line}");
    }

    fn notice(&mut self, line: &str) {
        println!("xl-control-hub: {line}");
    }

    fn ready(&mut self) {
        println!("xl-control-hub: waiting for the Launch Control XL 3 (Ctrl-C to quit)");
    }

    fn link_error(&mut self, line: &str) {
        println!("{line}");
    }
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

/// The support folder, or an error naming what needs it.
fn settings_dir() -> Result<std::path::PathBuf, String> {
    support_dir().ok_or_else(|| "no HOME, so no settings folder".into())
}

/// `--export`: writes the current settings to `path`.
fn export(path: &std::path::Path) -> Result<String, String> {
    settings::write_file(path, &settings::current(&settings_dir()?))?;
    Ok(format!("settings exported to {}", path.display()))
}

/// `--import`: validates `path`, prints what changes, and applies it (a running hub follows within a second).
fn import(path: &std::path::Path) -> Result<String, String> {
    let dir = settings_dir()?;
    let new = settings::read_file(path)?;
    let changes = settings::changes(&settings::current(&dir), &new);
    if changes.is_empty() {
        return Ok("settings imported: nothing changes".into());
    }
    settings::apply(&dir, &new)?;
    Ok(format!("settings imported:\n  {}", changes.join("\n  ")))
}

/// Prints the outcome and exits (1 on error).
fn exit_with(result: Result<String, String>) -> ! {
    match result {
        Ok(line) => {
            println!("{line}");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("xl-control-hub: {e}");
            std::process::exit(1);
        }
    }
}
