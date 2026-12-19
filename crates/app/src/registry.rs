//! Which instrument apps the Instrument menu always lists: `.app` bundles in the Applications
//! folders whose Info.plist carries the `AvocadoHubInstrument` marker (`docs/INSTRUMENT_APPS.md`),
//! plus the built-in PRK-4 entry while no marked PRK-4 is installed. Scans run on a worker thread;
//! the main thread only compares folder mtimes now and then.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// The Info.plist key an instrument app declares itself with.
pub const MARKER_KEY: &str = "AvocadoHubInstrument";
/// How often the Applications folders' mtimes are compared.
pub const POLL: Duration = Duration::from_secs(5);
/// Longest wait for one `plutil` call before the bundle is skipped.
pub const PLUTIL_TIMEOUT: Duration = Duration::from_secs(2);
/// Extra scans after one that met a half-installed bundle, one per poll.
pub const MAX_RETRIES: u8 = 3;
/// Folder levels below an Applications root that are scanned (`/Applications/A/B/C/X.app` is the deepest).
pub const MAX_DEPTH: usize = 3;
/// Longest accepted menu name.
pub const MAX_NAME: usize = 40;

/// PRK-4's bundle id (`~/github/prk4/packaging/Info.plist`).
pub const PRK4_BUNDLE_ID: &str = "com.avocado.prk4";

/// How the Hub talks to an instrument app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// PRK-4 Unix-socket link protocol v1 (`docs/LINK_PROTOCOL.md`); instances show up as `prk4:<key>`.
    Prk4Socket,
    /// LAUNCHCONTROL DRUMS' TCP editor link (`127.0.0.1:47620`, DECISIONS #7); while it is up the
    /// snapshot lists the one `drums` choice, so this app has a single instance and no pids.
    DrumsTcp,
}

impl Link {
    /// The `link` value of the marker, or `None` for a link this Hub does not speak.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "prk4-socket" => Some(Self::Prk4Socket),
            "drums-tcp" => Some(Self::DrumsTcp),
            _ => None,
        }
    }
}

/// One always-present Instrument menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstrumentApp {
    /// Menu label (`name` in the marker).
    pub name: String,
    /// `CFBundleIdentifier`: launch target and menu id.
    pub bundle_id: String,
    /// The `.app` bundle; a linked pid whose app bundle is at this path is this app.
    pub bundle: PathBuf,
    pub link: Link,
}

impl InstrumentApp {
    /// True when `bundle` (a running process's `.app` path) is this app's bundle; the full path, so
    /// same-named apps in two places are not mixed up. Both sides are compared resolved, since the OS
    /// reports a pid's real path while a scan may have walked a symlinked root.
    pub fn matches(&self, bundle: &str) -> bool {
        resolved(&self.bundle) == resolved(Path::new(bundle))
    }
}

/// `path` with symlinks resolved, or `path` itself when it cannot be (missing, no permission).
fn resolved(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The hard-coded PRK-4 entry used until a PRK-4 with the marker is installed (DECISIONS #26).
pub fn prk4_fallback() -> InstrumentApp {
    InstrumentApp {
        name: "PRK-4".into(),
        bundle_id: PRK4_BUNDLE_ID.into(),
        bundle: PathBuf::from("/Applications/PRK-4.app"),
        link: Link::Prk4Socket,
    }
}

/// `discovered` plus the PRK-4 fallback when no discovered app is PRK-4.
pub fn with_fallback(mut discovered: Vec<InstrumentApp>) -> Vec<InstrumentApp> {
    if !discovered.iter().any(|a| a.bundle_id == PRK4_BUNDLE_ID) {
        discovered.insert(0, prk4_fallback());
    }
    discovered
}

/// `/Applications` and `~/Applications`, in that order (the first copy of a bundle id wins).
pub fn default_roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(Path::new(&home).join("Applications"));
    }
    roots
}

/// What one scan found.
#[derive(Debug, Default)]
pub struct Scan {
    pub apps: Vec<InstrumentApp>,
    /// An `.app` had no readable Info.plist: probably an install still copying, so scan again soon.
    pub incomplete: bool,
}

/// The marked apps inside `roots` and their plain subfolders (see [`bundles_and_folders`]), sorted by name; one per bundle id (earlier root wins).
pub fn scan(roots: &[PathBuf]) -> Vec<InstrumentApp> {
    scan_report(roots).apps
}

/// [`scan`] plus whether a bundle looked half-installed.
pub fn scan_report(roots: &[PathBuf]) -> Scan {
    let mut incomplete = false;
    let mut apps: Vec<InstrumentApp> = Vec::new();
    for root in roots {
        let mut bundles = bundles_and_folders(root).0;
        bundles.sort();
        incomplete |= bundles.iter().any(|b| fs::metadata(b.join("Contents/Info.plist")).is_err());
        for app in bundles.iter().filter_map(|b| read_app(b)) {
            if !apps.iter().any(|a| a.bundle_id == app.bundle_id) {
                apps.push(app);
            }
        }
    }
    apps.sort_by(|a, b| a.name.cmp(&b.name));
    Scan { apps, incomplete }
}

/// The `.app` bundles under `root` and every folder scanned on the way (`root` included), down to
/// [`MAX_DEPTH`] levels. Never descends into a bundle; hidden entries (an installer's `.X.new.app`
/// temp copy) and symlinked folders (a link to `/` or `~`, or a loop, must not fan out) are skipped.
pub fn bundles_and_folders(root: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut bundles, mut folders) = (Vec::new(), vec![root.to_path_buf()]);
    let mut level = vec![root.to_path_buf()];
    for _ in 0..=MAX_DEPTH {
        let mut next = Vec::new();
        for dir in &level {
            let Ok(entries) = fs::read_dir(dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.file_name().and_then(|n| n.to_str()).is_none_or(|n| n.starts_with('.')) {
                    continue;
                }
                if path.extension().is_some_and(|e| e == "app") {
                    bundles.push(path);
                } else if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    next.push(path);
                }
            }
        }
        folders.extend(next.iter().cloned());
        level = next;
    }
    (bundles, folders)
}

/// The mtime of every folder [`scan`] reads, in a stable order; any install or removal changes it.
pub fn folder_stamps(roots: &[PathBuf]) -> Vec<(PathBuf, Option<SystemTime>)> {
    let mut stamps: Vec<_> = roots
        .iter()
        .flat_map(|root| bundles_and_folders(root).1)
        .map(|dir| {
            let stamp = fs::metadata(&dir).and_then(|m| m.modified()).ok();
            (dir, stamp)
        })
        .collect();
    stamps.sort();
    stamps
}

/// The instrument declared by `bundle`'s Info.plist, or `None` (no marker, or an invalid one).
pub fn read_app(bundle: &Path) -> Option<InstrumentApp> {
    let bundle = resolved(bundle);
    let bundle = bundle.as_path();
    let plist = bundle.join("Contents/Info.plist");
    // Cheap pre-filter (XML and binary plists both store keys as ASCII): no `plutil` per app.
    let bytes = fs::read(&plist).ok()?;
    if !bytes.windows(MARKER_KEY.len()).any(|w| w == MARKER_KEY.as_bytes()) {
        return None;
    }
    let marker: serde_json::Value = serde_json::from_str(&plutil(&plist, MARKER_KEY, "json")?).ok()?;
    let name = marker.get("name").and_then(serde_json::Value::as_str).map(str::trim).unwrap_or_default();
    let link = marker.get("link").and_then(serde_json::Value::as_str).unwrap_or_default();
    let bundle_id = plutil(&plist, "CFBundleIdentifier", "raw")?.trim().to_owned();
    let valid = !name.is_empty() && name.chars().count() <= MAX_NAME && !bundle_id.is_empty();
    match Link::parse(link) {
        Some(link) if valid => Some(InstrumentApp { name: name.to_owned(), bundle_id, bundle: bundle.into(), link }),
        _ => {
            eprintln!(
                "xl-control-hub-app: {} ignored: invalid {MARKER_KEY} (name {name:?}, link {link:?})",
                bundle.display()
            );
            None
        }
    }
}

fn plutil(plist: &Path, key: &str, format: &str) -> Option<String> {
    let mut command = Command::new("/usr/bin/plutil");
    command.args(["-extract", key, format, "-o", "-"]).arg(plist);
    stdout_within(command, PLUTIL_TIMEOUT)
}

/// The stdout of `command` if it succeeds within `timeout`; a slower child is killed and gives `None`.
pub fn stdout_within(mut command: Command, timeout: Duration) -> Option<String> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    // Read on a side thread so a full pipe cannot stall the child past the deadline.
    let reader = thread::spawn(move || {
        let mut out = String::new();
        let mut raw = Vec::new();
        if pipe.read_to_end(&mut raw).is_ok() {
            out = String::from_utf8_lossy(&raw).into_owned();
        }
        out
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().ok()?;
    status.filter(|s| s.success()).map(|_| out)
}

/// Clears `scanning` when the worker ends, even by panic; a panic also asks for a retry.
struct ScanGuard {
    scanning: Arc<AtomicBool>,
    incomplete: Arc<AtomicBool>,
}

impl Drop for ScanGuard {
    fn drop(&mut self) {
        if thread::panicking() {
            self.incomplete.store(true, Ordering::SeqCst);
        }
        self.scanning.store(false, Ordering::SeqCst);
    }
}

/// The discovered apps, rescanned on a worker thread when the mtime of any scanned folder changes
/// (installs replace bundles with `rm` + `cp`, which touches the folder).
pub struct Registry {
    roots: Vec<PathBuf>,
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    next_check: Option<Instant>,
    apps: Arc<Mutex<Vec<InstrumentApp>>>,
    scanning: Arc<AtomicBool>,
    /// Set by the worker when the last scan met a half-installed bundle (or panicked).
    incomplete: Arc<AtomicBool>,
    retries_left: u8,
    scanner: fn(&[PathBuf]) -> Scan,
}

impl Registry {
    /// A registry over `roots`; nothing is scanned until the first [`Registry::poll`].
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self::with_scanner(roots, scan_report)
    }

    /// A registry with its own scan function (tests inject failures).
    pub fn with_scanner(roots: Vec<PathBuf>, scanner: fn(&[PathBuf]) -> Scan) -> Self {
        Self {
            roots,
            stamps: Vec::new(),
            next_check: None,
            apps: Arc::default(),
            scanning: Arc::default(),
            incomplete: Arc::default(),
            retries_left: 0,
            scanner,
        }
    }

    /// Starts a background scan when [`POLL`] has passed and a folder changed (always on the first call),
    /// or, up to [`MAX_RETRIES`] times, when the last scan saw a bundle still being installed.
    pub fn poll(&mut self, now: Instant) {
        if self.next_check.is_some_and(|at| now < at) || self.scanning.load(Ordering::SeqCst) {
            return;
        }
        self.next_check = Some(now + POLL);
        let stamps = folder_stamps(&self.roots);
        let changed = stamps != self.stamps || !self.stamps.iter().any(|(_, t)| t.is_some());
        if changed {
            self.retries_left = MAX_RETRIES;
        } else if self.incomplete.load(Ordering::SeqCst) && self.retries_left > 0 {
            self.retries_left -= 1;
        } else {
            return;
        }
        self.stamps = stamps;
        self.scanning.store(true, Ordering::SeqCst);
        self.incomplete.store(false, Ordering::SeqCst);
        let (roots, apps) = (self.roots.clone(), Arc::clone(&self.apps));
        let guard = ScanGuard { scanning: Arc::clone(&self.scanning), incomplete: Arc::clone(&self.incomplete) };
        let scanner = self.scanner;
        let spawned = thread::Builder::new().name("hub-app-scan".into()).spawn(move || {
            let found = scanner(&roots);
            *apps.lock().unwrap_or_else(PoisonError::into_inner) = found.apps;
            guard.incomplete.store(found.incomplete, Ordering::SeqCst);
        });
        if let Err(e) = spawned {
            eprintln!("xl-control-hub-app: cannot start hub-app-scan: {e}");
            self.scanning.store(false, Ordering::SeqCst);
            self.stamps.clear();
        }
    }

    /// True while a scan runs (tests wait on it).
    pub fn scanning(&self) -> bool {
        self.scanning.load(Ordering::SeqCst)
    }

    /// The menu's apps: the last scan's result plus the PRK-4 fallback.
    pub fn apps(&self) -> Vec<InstrumentApp> {
        with_fallback(self.apps.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }
}
