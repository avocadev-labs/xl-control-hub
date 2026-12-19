//! The always-present instrument app entries (see [`crate::registry`]): finds which linked instance
//! is an app's standalone, launches the app through LaunchServices when none runs, waits for its
//! link, and brings the app (or a plugin instance's host) to the front. Every process lookup, launch
//! and activation runs on a worker thread so the menu and the session thread never wait (same rule
//! as `settings_dialog`).

use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::registry::{InstrumentApp, Link};

/// How long a launched app gets to link before the menu gives up.
pub const LINK_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the link list is checked while waiting.
pub const LINK_POLL: Duration = Duration::from_millis(200);

/// What the operating system does for us (a trait so tests run without launching anything).
pub trait System: Send + Sync + 'static {
    /// The `.app` bundle path the process `pid` runs from: `Ok(None)` when it has none, `Err` when
    /// the lookup itself failed (worth retrying).
    fn app_bundle(&self, pid: u32) -> Result<Option<String>, String>;
    /// Launches the app with `bundle_id`.
    fn launch(&self, bundle_id: &str) -> Result<(), String>;
    /// Brings the app at `bundle` to the front.
    fn activate(&self, bundle: &str) -> Result<(), String>;
}

/// macOS: `ps` for the executable path, `open` (LaunchServices) to launch and activate.
pub struct MacSystem;

impl System for MacSystem {
    fn app_bundle(&self, pid: u32) -> Result<Option<String>, String> {
        let out = Command::new("/bin/ps")
            .args(["-o", "comm=", "-p", &pid.to_string()])
            .output()
            .map_err(|e| format!("ps: {e}"))?;
        Ok(bundle_of(String::from_utf8_lossy(&out.stdout).trim()).map(str::to_owned))
    }

    fn launch(&self, bundle_id: &str) -> Result<(), String> {
        run_open(&["-b", bundle_id])
    }

    fn activate(&self, bundle: &str) -> Result<(), String> {
        run_open(&[bundle])
    }
}

fn run_open(args: &[&str]) -> Result<(), String> {
    let status = Command::new("/usr/bin/open").args(args).status().map_err(|e| format!("open: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("open {} failed ({status})", args.join(" "))) }
}

/// The outermost `.app` bundle in an executable path (`/A/Live.app/Contents/MacOS/Live` → `/A/Live.app`).
pub fn bundle_of(executable: &str) -> Option<&str> {
    executable.find(".app/").map(|end| &executable[..end + 4])
}

/// The app among `apps` whose standalone runs from `bundle`.
pub fn app_for<'a>(apps: &'a [InstrumentApp], bundle: &str) -> Option<&'a InstrumentApp> {
    apps.iter().find(|a| a.matches(bundle))
}

/// The pid in a link key `<pid>-<instance>`.
pub fn key_pid(key: &str) -> Option<u32> {
    key.split_once('-').and_then(|(pid, _)| pid.parse().ok())
}

/// How a launch-entry click ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchOutcome {
    /// The standalone linked as this choice id (`prk4:<key>` or `drums`); pick it.
    Linked(String),
    /// Launch failed or it never linked; the previous choice stays.
    Failed(String),
}

/// The choice id to pick when a launch finished, or `None` when the user picked something themselves
/// since the click (`clicked` and `now` are user-pick generations): their choice wins.
pub fn linked_pick(outcome: &LaunchOutcome, clicked: u64, now: u64) -> Option<&str> {
    match outcome {
        LaunchOutcome::Linked(key) if clicked == now => Some(key),
        _ => None,
    }
}

/// Picks `app`'s running standalone, or launches it and waits up to `timeout` for it to link.
/// `linked` lists the snapshot's current choice ids. The app is activated once it is known.
pub fn launch_then_link(
    system: &dyn System,
    app: &InstrumentApp,
    linked: &dyn Fn() -> Vec<String>,
    timeout: Duration,
    poll: Duration,
) -> LaunchOutcome {
    let standalone = || linked().into_iter().find_map(|id| standalone_bundle(system, app, &id).map(|b| (id, b)));
    if standalone().is_none()
        && let Err(e) = system.launch(&app.bundle_id)
    {
        return LaunchOutcome::Failed(format!("{} did not start: {e}", app.name));
    }
    let deadline = Instant::now() + timeout;
    loop {
        if let Some((key, bundle)) = standalone() {
            if let Err(e) = system.activate(&bundle) {
                eprintln!("xl-control-hub-app: {} not brought to front: {e}", app.name);
            }
            return LaunchOutcome::Linked(key);
        }
        if Instant::now() >= deadline {
            return LaunchOutcome::Failed(format!("{} did not link within {} s", app.name, timeout.as_secs()));
        }
        thread::sleep(poll);
    }
}

/// The bundle to activate when choice `id` is `app`'s standalone. A drums link has no pid: its one
/// `drums` choice is the app, activated at its discovered bundle path.
fn standalone_bundle(system: &dyn System, app: &InstrumentApp, id: &str) -> Option<String> {
    match app.link {
        Link::DrumsTcp => (id == "drums").then(|| app.bundle.display().to_string()),
        Link::Prk4Socket => id
            .strip_prefix("prk4:")
            .and_then(key_pid)
            .and_then(|pid| system.app_bundle(pid).ok().flatten())
            .filter(|b| app.matches(b)),
    }
}

/// How long a pid's first lookup may hold it out of the menu (a hung or dead lookup thread).
pub const FIRST_LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);

type Spawner = fn(&str, Box<dyn FnOnce() + Send>) -> bool;

/// Where one pid's bundle lookup stands.
enum Lookup {
    /// The pid's first attempt, started at the given time; its entry is held back from the menu
    /// until it answers or [`FIRST_LOOKUP_TIMEOUT`] passes.
    First(Instant),
    /// A retry is running; the pid is listed as a plugin meanwhile.
    Retry,
    /// The lookup failed; retried on the next refresh, meanwhile listed as a plugin.
    Failed,
    /// Answered: the bundle, or none.
    Known(Option<String>),
}

/// What [`AppWorker::standalone_pids`] knows about the linked pids.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Standalones {
    /// Pids known to be an instrument app's standalone, with that app's bundle id.
    pub found: HashMap<u32, String>,
    /// Pids whose first lookup is still running: hold them out of the menu for now.
    pub pending: HashSet<u32>,
}

/// Runs the lookups, launches and activations on short-lived threads; caches each pid's bundle.
pub struct AppWorker {
    system: Arc<dyn System>,
    bundles: Arc<Mutex<HashMap<u32, Lookup>>>,
    launching: Arc<AtomicBool>,
    spawner: Spawner,
}

impl AppWorker {
    /// A worker using `system`.
    pub fn new(system: Arc<dyn System>) -> Self {
        Self::with_spawner(system, spawn_thread)
    }

    /// A worker whose threads are started by `spawner` (tests make it fail).
    pub fn with_spawner(system: Arc<dyn System>, spawner: Spawner) -> Self {
        Self { system, bundles: Arc::default(), launching: Arc::default(), spawner }
    }

    /// Which of `pids` are the standalone of one of `apps`; unknown ones are looked up in the background and
    /// held back (`pending`) until the answer arrives. A failed lookup is retried on the next call,
    /// and that pid counts as a plugin instance meanwhile.
    pub fn standalone_pids(&self, pids: &[u32], apps: &[InstrumentApp]) -> Standalones {
        self.standalone_pids_at(pids, apps, Instant::now())
    }

    /// [`Self::standalone_pids`] at time `now`; a first lookup older than
    /// [`FIRST_LOOKUP_TIMEOUT`] is treated as a retry.
    pub fn standalone_pids_at(&self, pids: &[u32], apps: &[InstrumentApp], now: Instant) -> Standalones {
        let mut bundles = self.bundles.lock().unwrap_or_else(PoisonError::into_inner);
        bundles.retain(|pid, _| pids.contains(pid));
        let mut result = Standalones::default();
        for &pid in pids {
            match bundles.get(&pid) {
                Some(Lookup::Known(bundle)) => {
                    if let Some(app) = bundle.as_deref().and_then(|b| app_for(apps, b)) {
                        result.found.insert(pid, app.bundle_id.clone());
                    }
                    continue;
                }
                Some(&Lookup::First(since)) if now.saturating_duration_since(since) < FIRST_LOOKUP_TIMEOUT => {
                    result.pending.insert(pid);
                    continue;
                }
                Some(Lookup::Retry) => continue,
                Some(Lookup::First(_) | Lookup::Failed) => bundles.insert(pid, Lookup::Retry),
                None => {
                    result.pending.insert(pid);
                    bundles.insert(pid, Lookup::First(now))
                }
            };
            if !self.spawn_lookup(pid) {
                bundles.insert(pid, Lookup::Failed);
                result.pending.remove(&pid);
            }
        }
        result
    }

    fn spawn_lookup(&self, pid: u32) -> bool {
        let (system, cache) = (Arc::clone(&self.system), Arc::clone(&self.bundles));
        self.spawn("hub-app-lookup", move || {
            let lookup = system.app_bundle(pid).map_or(Lookup::Failed, Lookup::Known);
            cache.lock().unwrap_or_else(PoisonError::into_inner).insert(pid, lookup);
        })
    }

    /// Brings the app that runs `pid` to the front: the standalone, or a plugin's host.
    pub fn activate(&self, pid: u32) {
        let system = Arc::clone(&self.system);
        self.spawn("hub-app-activate", move || {
            let result = system.app_bundle(pid).and_then(|b| b.ok_or_else(|| format!("no app for pid {pid}")));
            if let Err(e) = result.and_then(|bundle| system.activate(&bundle)) {
                eprintln!("xl-control-hub-app: not brought to front: {e}");
            }
        });
    }

    /// Brings the app at `bundle` to the front (a picked app with no pid, such as LAUNCHCONTROL DRUMS).
    pub fn activate_bundle(&self, bundle: String) {
        let system = Arc::clone(&self.system);
        self.spawn("hub-app-activate", move || {
            if let Err(e) = system.activate(&bundle) {
                eprintln!("xl-control-hub-app: not brought to front: {e}");
            }
        });
    }

    /// [`launch_then_link`] for `app` on a worker; false if a launch is already running.
    pub fn launch(
        &self,
        app: InstrumentApp,
        linked: impl Fn() -> Vec<String> + Send + 'static,
        done: impl FnOnce(LaunchOutcome) + Send + 'static,
    ) -> bool {
        if self.launching.swap(true, Ordering::SeqCst) {
            return false;
        }
        let (system, launching) = (Arc::clone(&self.system), Arc::clone(&self.launching));
        let started = self.spawn("hub-app-launch", move || {
            let busy = ClearOnDrop(launching);
            let outcome = launch_then_link(system.as_ref(), &app, &linked, LINK_TIMEOUT, LINK_POLL);
            drop(busy);
            done(outcome);
        });
        if !started {
            self.launching.store(false, Ordering::SeqCst);
        }
        started
    }

    fn spawn(&self, name: &str, job: impl FnOnce() + Send + 'static) -> bool {
        (self.spawner)(name, Box::new(job))
    }
}

fn spawn_thread(name: &str, job: Box<dyn FnOnce() + Send>) -> bool {
    match thread::Builder::new().name(name.into()).spawn(job) {
        Ok(_) => true,
        Err(e) => {
            eprintln!("xl-control-hub-app: cannot start {name}: {e}");
            false
        }
    }
}

/// Frees the launch slot even if the job panics (else every later click would be ignored).
struct ClearOnDrop(Arc<AtomicBool>);

impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
