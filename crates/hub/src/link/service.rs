//! Runs the `LinkManager` on its own thread so a slow or stuck PRK-4 instance can never stall the
//! 5 ms controller loop. Commands go in and updates come out over channels; neither side blocks.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

use super::client::Instance;
use super::manager::LinkManager;
use crate::config::LINK_IDLE;

/// A command for the link thread.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Pick an instance by key.
    Pick(String),
    /// Send a request; its reply comes back as `LinkUpdate::Reply`.
    Request(Value),
    /// Set a parameter (normalized). PRK-4 applies it later, so no `get` follows (it would return the
    /// old value); the applied value comes back as a `changed` event.
    Set(String, f64),
}

/// Keeps one `Set` per parameter (the latest value, at the place of the first one) so fast knob
/// turns queued while the link was busy cost one round trip each, not one per detent.
pub fn coalesce(commands: Vec<Command>) -> Vec<Command> {
    let mut out: Vec<Command> = Vec::with_capacity(commands.len());
    for command in commands {
        if let Command::Set(id, value) = &command {
            let earlier = out.iter_mut().find(|c| matches!(c, Command::Set(other, _) if other == id));
            if let Some(Command::Set(_, old)) = earlier {
                *old = *value;
                continue;
            }
        }
        out.push(command);
    }
    out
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
    /// A new connection to the picked instance (sent before its first replies).
    Connected,
    /// A `changed` or `preset` event from the picked instance (subscribed on every connect).
    Event(Value),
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
        Self::start_queued(LinkManager::new(dir), Vec::new())
    }

    /// Starts the link thread on `link` with `queued` already in its inbox, so the first loop
    /// drains them as one batch (tests use this to make batch ordering deterministic).
    /// - `link`: the manager the thread owns (it may have scanned already).
    /// - `queued`: commands handed to the thread before it starts.
    pub fn start_queued(link: LinkManager, queued: Vec<Command>) -> std::io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let (outbox, updates) = mpsc::channel();
        for command in queued {
            let _ = commands.send(command);
        }
        let thread = std::thread::Builder::new().name("xlch-link".into()).spawn(move || run(link, &inbox, &outbox))?;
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

    /// Sets a parameter of the picked instance; queued sets of one id are coalesced.
    pub fn set(&self, id: &str, value: f64) {
        self.send(Command::Set(id.to_owned(), value));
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
    let mut last_tick: Option<Instant> = None;
    let mut seen_generation = 0;
    loop {
        let first = match inbox.recv_timeout(LINK_IDLE) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let batch: Vec<Command> = first.into_iter().chain(inbox.try_iter()).collect();
        for command in coalesce(batch) {
            let pick = matches!(command, Command::Pick(_));
            execute(&mut link, command, outbox);
            // Announce a picked connection before any later command's reply, or the profile's
            // reconnected() would clear that reply (#3).
            if pick {
                announce_new_connection(&mut link, &mut seen_generation, outbox);
            }
        }
        // Tick on time even under steady command traffic (knob turns), so rescans and
        // reconnects are never starved.
        let now = Instant::now();
        if last_tick.is_none_or(|t| now.duration_since(t) >= LINK_IDLE) {
            link.tick(now);
            last_tick = Some(now);
        }
        announce_new_connection(&mut link, &mut seen_generation, outbox);
        for event in link.events() {
            let _ = outbox.send(LinkUpdate::Event(event));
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

fn execute(link: &mut LinkManager, command: Command, outbox: &Sender<LinkUpdate>) {
    match command {
        Command::Pick(key) => {
            link.pick(&key);
        }
        Command::Request(request) => {
            let reply = link.request(&request).map(|mut reply| {
                // An `error` names no request; attach it so the profile can tell which one failed.
                if reply["type"] == "error" {
                    reply["request"] = request;
                }
                reply
            });
            let reply = reply.map_err(|e| e.to_string());
            let _ = outbox.send(LinkUpdate::Reply(reply));
        }
        Command::Set(id, value) => {
            let failure = match link.request(&json!({"type": "set", "id": id, "value": value})) {
                Ok(reply) if reply["type"] == "ok" => return,
                Ok(reply) => reply["message"].to_string(),
                Err(e) => e.to_string(),
            };
            let _ = outbox.send(LinkUpdate::Status(format!("link: set {id}: {failure}")));
        }
    }
}

/// A new generation means a new connection (a reconnect, or a pick that swapped instances
/// without the client ever being absent between loops).
fn announce_new_connection(link: &mut LinkManager, seen_generation: &mut u64, outbox: &Sender<LinkUpdate>) {
    if link.client().is_some() && link.generation() != *seen_generation {
        *seen_generation = link.generation();
        on_connect(link, outbox);
    }
}

/// A fresh connection: subscribe to changes and read every parameter (value, text, steps).
fn on_connect(link: &mut LinkManager, outbox: &Sender<LinkUpdate>) {
    let _ = outbox.send(LinkUpdate::Connected);
    for request in [json!({"type": "subscribe", "on": true}), json!({"type": "list"})] {
        let reply = link.request(&request).map_err(|e| e.to_string());
        let _ = outbox.send(LinkUpdate::Reply(reply));
    }
}
