//! Which instrument apps the Instrument menu always lists: `.app` bundles in the Applications
//! folders whose Info.plist carries the `AvocadoHubInstrument` marker (`docs/INSTRUMENT_APPS.md`),
//! plus the built-in PRK-4 entry while no marked PRK-4 is installed. Scans run on a worker thread;
//! the main thread only compares two directory mtimes now and then.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// The Info.plist key an instrument app declares itself with.
pub const MARKER_KEY: &str = "AvocadoHubInstrument";
/// How often the Applications folders' mtimes are compared.
pub const POLL: Duration = Duration::from_secs(5);
/// Longest accepted menu name.
pub const MAX_NAME: usize = 40;

/// PRK-4's bundle id (`~/github/prk4/packaging/Info.plist`).
pub const PRK4_BUNDLE_ID: &str = "com.avocado.prk4";

/// How the Hub talks to an instrument app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// PRK-4 Unix-socket link protocol v1 (`docs/LINK_PROTOCOL.md`); instances show up as `prk4:<key>`.
    Prk4Socket,
}

impl Link {
    /// The `link` value of the marker, or `None` for a link this Hub does not speak.
    pub fn parse(value: &str) -> Option<Self> {
        (value == "prk4-socket").then_some(Self::Prk4Socket)
    }
}

/// One always-present Instrument menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstrumentApp {
    /// Menu label (`name` in the marker).
    pub name: String,
    /// `CFBundleIdentifier`: launch target and menu id.
    pub bundle_id: String,
    /// The `.app` bundle; a linked pid whose app bundle has the same folder name is this app.
    pub bundle: PathBuf,
    pub link: Link,
}

impl InstrumentApp {
    /// True when `bundle` (a running process's `.app`) is this app.
    pub fn matches(&self, bundle: &str) -> bool {
        self.bundle.file_name().and_then(|n| n.to_str()).is_some_and(|name| bundle.rsplit('/').next() == Some(name))
    }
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

/// The marked apps directly inside `roots`, sorted by name; one per bundle id (earlier root wins).
pub fn scan(roots: &[PathBuf]) -> Vec<InstrumentApp> {
    let mut apps: Vec<InstrumentApp> = Vec::new();
    for root in roots {
        let Ok(dir) = fs::read_dir(root) else { continue };
        let mut bundles: Vec<PathBuf> =
            dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "app")).collect();
        bundles.sort();
        for app in bundles.iter().filter_map(|b| read_app(b)) {
            if !apps.iter().any(|a| a.bundle_id == app.bundle_id) {
                apps.push(app);
            }
        }
    }
    apps.sort_by(|a, b| a.name.cmp(&b.name));
    apps
}

/// The instrument declared by `bundle`'s Info.plist, or `None` (no marker, or an invalid one).
pub fn read_app(bundle: &Path) -> Option<InstrumentApp> {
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
    let out = Command::new("/usr/bin/plutil").args(["-extract", key, format, "-o", "-"]).arg(plist).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The discovered apps, rescanned on a worker thread when an Applications folder's mtime changes
/// (installs replace bundles with `rm` + `cp`, which touches the folder).
pub struct Registry {
    roots: Vec<PathBuf>,
    stamps: Vec<Option<SystemTime>>,
    next_check: Option<Instant>,
    apps: Arc<Mutex<Vec<InstrumentApp>>>,
    scanning: Arc<AtomicBool>,
}

impl Registry {
    /// A registry over `roots`; nothing is scanned until the first [`Registry::poll`].
    pub fn new(roots: Vec<PathBuf>) -> Self {
        let stamps = vec![None; roots.len()];
        Self { roots, stamps, next_check: None, apps: Arc::default(), scanning: Arc::default() }
    }

    /// Starts a background scan when [`POLL`] has passed and a folder changed (always on the first call).
    pub fn poll(&mut self, now: Instant) {
        if self.next_check.is_some_and(|at| now < at) || self.scanning.load(Ordering::SeqCst) {
            return;
        }
        self.next_check = Some(now + POLL);
        let stamps: Vec<Option<SystemTime>> =
            self.roots.iter().map(|r| fs::metadata(r).and_then(|m| m.modified()).ok()).collect();
        if stamps == self.stamps && self.stamps.iter().any(Option::is_some) {
            return;
        }
        self.stamps = stamps;
        self.scanning.store(true, Ordering::SeqCst);
        let (roots, apps, scanning) = (self.roots.clone(), Arc::clone(&self.apps), Arc::clone(&self.scanning));
        let spawned = thread::Builder::new().name("hub-app-scan".into()).spawn(move || {
            let found = scan(&roots);
            *apps.lock().unwrap_or_else(PoisonError::into_inner) = found;
            scanning.store(false, Ordering::SeqCst);
        });
        if let Err(e) = spawned {
            eprintln!("xl-control-hub-app: cannot start hub-app-scan: {e}");
            self.scanning.store(false, Ordering::SeqCst);
            self.stamps = vec![None; self.roots.len()];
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
