//! Runs the Hub session on its own thread (the profiles hold `Rc`s, so the session is built there)
//! and shares what the window needs: the latest snapshot and recent status and error lines.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use serde_json::{Value, json};
use xl_control_hub::config::SNAPSHOT_LOG_LINES;
use xl_control_hub::session::{self, Command, SessionIo};
use xl_control_hub::snapshot::Snapshot;

/// What the session thread last reported.
#[derive(Default)]
pub struct Shared {
    snapshot: Option<Value>,
    log: VecDeque<String>,
    errors: VecDeque<String>,
}

impl Shared {
    /// Adds a status line, keeping the last `SNAPSHOT_LOG_LINES`.
    pub fn status(&mut self, line: &str) {
        push_bounded(&mut self.log, line);
    }

    /// Adds an error line (also kept in the log).
    pub fn error(&mut self, line: &str) {
        push_bounded(&mut self.errors, line);
        push_bounded(&mut self.log, &format!("error: {line}"));
    }

    /// Stores the latest snapshot.
    pub fn publish(&mut self, snapshot: Value) {
        self.snapshot = Some(snapshot);
    }

    /// The latest snapshot, `None` before the session started.
    pub fn snapshot(&self) -> Option<&Value> {
        self.snapshot.as_ref()
    }

    /// Everything the window shows: snapshot (or null), log, errors, app version.
    pub fn window_json(&self) -> Value {
        json!({
            "snapshot": self.snapshot,
            "log": self.log,
            "errors": self.errors,
            "version": env!("CARGO_PKG_VERSION"),
        })
    }
}

fn push_bounded(lines: &mut VecDeque<String>, line: &str) {
    if lines.len() == SNAPSHOT_LOG_LINES {
        lines.pop_front();
    }
    lines.push_back(line.to_owned());
}

/// Locks `shared`, recovering from a panicked holder (the data is display-only).
pub fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Handles to the running session.
pub struct HubThread {
    /// Sends picks and restore-defaults to the session.
    pub commands: Sender<Command>,
    /// What the session last reported.
    pub shared: Arc<Mutex<Shared>>,
    /// Joined on quit, after `running` is cleared, so the controller is handed back first.
    pub handle: JoinHandle<()>,
}

/// Starts the session in `dir` until `running` clears. The caller holds `hub.lock`.
pub fn spawn(dir: PathBuf, running: Arc<AtomicBool>) -> std::io::Result<HubThread> {
    let (commands, inbox) = channel();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let mut io = AppIo { shared: Arc::clone(&shared), inbox };
    let handle =
        std::thread::Builder::new().name("hub-session".into()).spawn(move || session::run(&dir, &running, &mut io))?;
    Ok(HubThread { commands, shared, handle })
}

struct AppIo {
    shared: Arc<Mutex<Shared>>,
    inbox: Receiver<Command>,
}

impl SessionIo for AppIo {
    fn status(&mut self, line: &str) {
        lock(&self.shared).status(line);
    }

    fn error(&mut self, line: &str) {
        lock(&self.shared).error(line);
    }

    fn take_commands(&mut self) -> Vec<Command> {
        self.inbox.try_iter().collect()
    }

    fn wants_snapshots(&self) -> bool {
        true
    }

    fn publish(&mut self, snapshot: Snapshot) {
        lock(&self.shared).publish(snapshot.to_json());
    }
}
