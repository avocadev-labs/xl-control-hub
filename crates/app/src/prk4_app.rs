//! The always-present "PRK-4" menu entry: finds which linked PRK-4 instance is the standalone app,
//! launches it through LaunchServices when none runs, waits for its link, and brings the app (or a
//! plugin instance's host) to the front. Every process lookup, launch and activation runs on a
//! worker thread so the menu and the session thread never wait (same rule as `settings_dialog`).

use std::collections::{HashMap, HashSet};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// PRK-4's bundle id (`~/github/prk4/scripts/install.sh`).
pub const BUNDLE_ID: &str = "com.avocado.prk4";
/// Bundle folder name of the standalone app.
pub const APP_NAME: &str = "PRK-4.app";
/// How long a launched PRK-4 gets to link before the menu gives up.
pub const LINK_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the link list is checked while waiting.
pub const LINK_POLL: Duration = Duration::from_millis(200);

/// What the operating system does for us (a trait so tests run without launching anything).
pub trait System: Send + Sync + 'static {
    /// The `.app` bundle path the process `pid` runs from: `Ok(None)` when it has none, `Err` when
    /// the lookup itself failed (worth retrying).
    fn app_bundle(&self, pid: u32) -> Result<Option<String>, String>;
    /// Launches PRK-4 by bundle id.
    fn launch(&self) -> Result<(), String>;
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

    fn launch(&self) -> Result<(), String> {
        run_open(&["-b", BUNDLE_ID])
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

/// True for the standalone PRK-4 bundle.
pub fn is_standalone(bundle: &str) -> bool {
    bundle.rsplit('/').next() == Some(APP_NAME)
}

/// The pid in a link key `<pid>-<instance>`.
pub fn key_pid(key: &str) -> Option<u32> {
    key.split_once('-').and_then(|(pid, _)| pid.parse().ok())
}

/// How a "PRK-4" click ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchOutcome {
    /// The standalone linked as this key; pick it.
    Linked(String),
    /// Launch failed or it never linked; the previous choice stays.
    Failed(String),
}

/// The key to pick when a launch finished, or `None` when the user picked something themselves
/// since the click (`clicked` and `now` are user-pick generations): their choice wins.
pub fn linked_pick(outcome: &LaunchOutcome, clicked: u64, now: u64) -> Option<&str> {
    match outcome {
        LaunchOutcome::Linked(key) if clicked == now => Some(key),
        _ => None,
    }
}

/// Picks the running standalone, or launches PRK-4 and waits up to `timeout` for it to link.
/// `linked` lists the current link keys. The app is activated once it is known.
pub fn launch_then_link(
    system: &dyn System,
    linked: &dyn Fn() -> Vec<String>,
    timeout: Duration,
    poll: Duration,
) -> LaunchOutcome {
    let standalone = || linked().into_iter().find_map(|key| standalone_bundle(system, &key).map(|b| (key, b)));
    if standalone().is_none()
        && let Err(e) = system.launch()
    {
        return LaunchOutcome::Failed(format!("PRK-4 did not start: {e}"));
    }
    let deadline = Instant::now() + timeout;
    loop {
        if let Some((key, bundle)) = standalone() {
            if let Err(e) = system.activate(&bundle) {
                eprintln!("xl-control-hub-app: PRK-4 not brought to front: {e}");
            }
            return LaunchOutcome::Linked(key);
        }
        if Instant::now() >= deadline {
            return LaunchOutcome::Failed(format!("PRK-4 did not link within {} s", timeout.as_secs()));
        }
        thread::sleep(poll);
    }
}

fn standalone_bundle(system: &dyn System, key: &str) -> Option<String> {
    key_pid(key).and_then(|pid| system.app_bundle(pid).ok().flatten()).filter(|b| is_standalone(b))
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
    /// Pids known to be the standalone app.
    pub found: HashSet<u32>,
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

    /// Which of `pids` are the standalone app; unknown ones are looked up in the background and
    /// held back (`pending`) until the answer arrives. A failed lookup is retried on the next call,
    /// and that pid counts as a plugin instance meanwhile.
    pub fn standalone_pids(&self, pids: &[u32]) -> Standalones {
        self.standalone_pids_at(pids, Instant::now())
    }

    /// [`Self::standalone_pids`] at time `now`; a first lookup older than
    /// [`FIRST_LOOKUP_TIMEOUT`] is treated as a retry.
    pub fn standalone_pids_at(&self, pids: &[u32], now: Instant) -> Standalones {
        let mut bundles = self.bundles.lock().unwrap_or_else(PoisonError::into_inner);
        bundles.retain(|pid, _| pids.contains(pid));
        let mut result = Standalones::default();
        for &pid in pids {
            match bundles.get(&pid) {
                Some(Lookup::Known(bundle)) => {
                    if bundle.as_deref().is_some_and(is_standalone) {
                        result.found.insert(pid);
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
        self.spawn("hub-prk4-lookup", move || {
            let lookup = system.app_bundle(pid).map_or(Lookup::Failed, Lookup::Known);
            cache.lock().unwrap_or_else(PoisonError::into_inner).insert(pid, lookup);
        })
    }

    /// Brings the app that runs `pid` to the front: the standalone, or a plugin's host.
    pub fn activate(&self, pid: u32) {
        let system = Arc::clone(&self.system);
        self.spawn("hub-prk4-activate", move || {
            let result = system.app_bundle(pid).and_then(|b| b.ok_or_else(|| format!("no app for pid {pid}")));
            if let Err(e) = result.and_then(|bundle| system.activate(&bundle)) {
                eprintln!("xl-control-hub-app: not brought to front: {e}");
            }
        });
    }

    /// [`launch_then_link`] on a worker; false if one is already running.
    pub fn launch(
        &self,
        linked: impl Fn() -> Vec<String> + Send + 'static,
        done: impl FnOnce(LaunchOutcome) + Send + 'static,
    ) -> bool {
        if self.launching.swap(true, Ordering::SeqCst) {
            return false;
        }
        let (system, launching) = (Arc::clone(&self.system), Arc::clone(&self.launching));
        let started = self.spawn("hub-prk4-launch", move || {
            let busy = ClearOnDrop(launching);
            let outcome = launch_then_link(system.as_ref(), &linked, LINK_TIMEOUT, LINK_POLL);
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
