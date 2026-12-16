//! Export/import settings from the window: the native save/open panel and the file I/O run on a
//! short-lived worker thread, never inside the webview's IPC callback (same rule as PRK-4 DECISIONS
//! §32); the result comes back as an [`Outcome`]. An import is only validated here: it is applied
//! after the user confirms the listed changes ([`ImportGate`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use xl_control_hub::settings::{self, Settings};

/// File name the save panel suggests.
pub const SUGGESTED_NAME: &str = "xl-control-hub-settings.json";

/// The native panels (a trait so tests run without AppKit).
pub trait FileDialogs: Send + Sync + 'static {
    /// Where to save, or `None` if cancelled.
    fn save_path(&self) -> Option<PathBuf>;
    /// Which file to open, or `None` if cancelled.
    fn open_path(&self) -> Option<PathBuf>;
}

/// rfd's panels; on macOS rfd runs them on the main thread, which is free because the IPC callback returned.
pub struct NativeDialogs;

impl FileDialogs for NativeDialogs {
    fn save_path(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Export XL Control Hub settings")
            .set_file_name(SUGGESTED_NAME)
            .add_filter("JSON", &["json"])
            .save_file()
    }

    fn open_path(&self) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title("Import XL Control Hub settings").add_filter("JSON", &["json"]).pick_file()
    }
}

/// What a dialog run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The user closed the panel.
    Cancelled,
    /// Settings were written to this file.
    Exported(PathBuf),
    /// A valid import file, not applied yet.
    Import { path: PathBuf, settings: Settings },
    /// Reading, validating or writing failed.
    Failed(String),
}

/// Runs one dialog at a time on its own thread; a second request while one is open is ignored.
pub struct DialogWorker {
    dialogs: Arc<dyn FileDialogs>,
    busy: Arc<AtomicBool>,
}

impl DialogWorker {
    /// A worker using `dialogs`.
    pub fn new(dialogs: Arc<dyn FileDialogs>) -> Self {
        Self { dialogs, busy: Arc::new(AtomicBool::new(false)) }
    }

    /// Asks where to save, then writes `current` there. False if a dialog is already open.
    pub fn export(&self, current: Settings, done: impl FnOnce(Outcome) + Send + 'static) -> bool {
        self.spawn(
            move |d| match d.save_path() {
                None => Outcome::Cancelled,
                Some(path) => match settings::write_file(&path, &current) {
                    Ok(()) => Outcome::Exported(path),
                    Err(e) => Outcome::Failed(e),
                },
            },
            done,
        )
    }

    /// Asks which file to import, then reads and validates it. False if a dialog is already open.
    pub fn import(&self, done: impl FnOnce(Outcome) + Send + 'static) -> bool {
        self.spawn(|d| d.open_path().map_or(Outcome::Cancelled, |path| read(&path)), done)
    }

    fn spawn(
        &self,
        job: impl FnOnce(&dyn FileDialogs) -> Outcome + Send + 'static,
        done: impl FnOnce(Outcome) + Send + 'static,
    ) -> bool {
        if self.busy.swap(true, Ordering::SeqCst) {
            return false;
        }
        let (dialogs, busy) = (Arc::clone(&self.dialogs), Arc::clone(&self.busy));
        let spawned = std::thread::Builder::new().name("hub-settings-dialog".into()).spawn(move || {
            let outcome = job(dialogs.as_ref());
            busy.store(false, Ordering::SeqCst);
            done(outcome);
        });
        if let Err(e) = spawned {
            self.busy.store(false, Ordering::SeqCst);
            eprintln!("xl-control-hub-app: cannot start the dialog thread: {e}");
            return false;
        }
        true
    }
}

fn read(path: &Path) -> Outcome {
    match settings::read_file(path) {
        Ok(settings) => Outcome::Import { path: path.to_owned(), settings },
        Err(e) => Outcome::Failed(format!("import refused: {e}")),
    }
}

/// Holds a validated import until the user confirms it, so a stray "apply" message changes nothing.
#[derive(Debug, Default)]
pub struct ImportGate {
    pending: Option<Settings>,
}

impl ImportGate {
    /// Remembers `settings` (replacing any earlier pending import).
    pub fn hold(&mut self, settings: Settings) {
        self.pending = Some(settings);
    }

    /// The pending import, used up; `None` if none was held.
    pub fn confirm(&mut self) -> Option<Settings> {
        self.pending.take()
    }

    /// Drops the pending import.
    pub fn cancel(&mut self) {
        self.pending = None;
    }
}
