//! Runs the `LinkManager` on its own thread so a slow or stuck PRK-4 instance can never stall the
//! 5 ms controller loop. Commands go in and updates come out over channels; neither side blocks.

use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

use super::client::Instance;
use super::manager::LinkManager;
use crate::config::LINK_IDLE;

enum Command {
    Pick(String),
    Request(Value),
}

/// What the link thread reports.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkUpdate {
    /// A status log line.
    Status(String),
    /// The instance list after a scan that changed it, and the picked key.
    Instances { list: Vec<Instance>, picked: Option<String> },
    /// The reply to a `request`, or the error text (the connection is then dropped).
    Reply(Result<Value, String>),
}

/// Handle to the link thread; dropping it stops and joins the thread.
pub struct LinkService {
    commands: Option<Sender<Command>>,
    updates: Receiver<LinkUpdate>,
    thread: Option<JoinHandle<()>>,
}

impl LinkService {
    /// Starts the link thread watching `dir`.
    pub fn start(dir: PathBuf) -> std::io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let (outbox, updates) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("xlch-link".into())
            .spawn(move || run(LinkManager::new(dir), &inbox, &outbox))?;
        Ok(Self { commands: Some(commands), updates, thread: Some(thread) })
    }

    /// Asks the thread to pick an instance by key.
    pub fn pick(&self, key: &str) {
        self.send(Command::Pick(key.to_owned()));
    }

    /// Sends a request to the picked instance; the answer arrives as `LinkUpdate::Reply`.
    pub fn request(&self, request: Value) {
        self.send(Command::Request(request));
    }

    /// Updates since the last call (never blocks).
    pub fn poll(&self) -> Vec<LinkUpdate> {
        self.updates.try_iter().collect()
    }

    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

impl Drop for LinkService {
    /// Closing the command channel ends the thread within one `LINK_IDLE` or one link timeout.
    fn drop(&mut self) {
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(mut link: LinkManager, inbox: &Receiver<Command>, outbox: &Sender<LinkUpdate>) {
    let mut shown: Option<(Vec<Instance>, Option<String>)> = None;
    loop {
        match inbox.recv_timeout(LINK_IDLE) {
            Ok(Command::Pick(key)) => {
                link.pick(&key);
            }
            Ok(Command::Request(request)) => {
                let reply = link.request(&request).map_err(|e| e.to_string());
                let _ = outbox.send(LinkUpdate::Reply(reply));
            }
            Err(RecvTimeoutError::Timeout) => link.tick(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => return,
        }
        for line in link.take_status() {
            let _ = outbox.send(LinkUpdate::Status(line));
        }
        let now = (link.instances().to_vec(), link.picked().map(str::to_owned));
        if shown.as_ref() != Some(&now) {
            let _ = outbox.send(LinkUpdate::Instances { list: now.0.clone(), picked: now.1.clone() });
            shown = Some(now);
        }
    }
}
