//! Instance discovery and the picker: rescans the socket folder, removes stale sockets, keeps the
//! picked instance connected and reconnects when it reappears under the same key. Known instances
//! are kept while their file exists and their pid runs; only new files are connected to (each
//! connection makes the plugin send a `hello`). A picked instance whose socket refuses a reconnect
//! crashed inside a running host and is dropped from the list.

use serde_json::Value;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::client::{Instance, LinkClient};
use super::stale::{is_stale, pid_alive};
use crate::config::LINK_SCAN;

/// Known PRK-4 instances and the picked one.
pub struct LinkManager {
    dir: PathBuf,
    instances: Vec<Instance>,
    picked: Option<String>,
    client: Option<LinkClient>,
    generation: u64,
    next_scan: Option<Instant>,
    status: Vec<String>,
}

impl LinkManager {
    /// Watches `dir` (see `link::socket_dir`).
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            instances: Vec::new(),
            picked: None,
            client: None,
            generation: 0,
            next_scan: None,
            status: Vec::new(),
        }
    }

    /// Instances seen at the last scan, sorted by key.
    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    /// The picked instance's key, if any.
    pub fn picked(&self) -> Option<&str> {
        self.picked.as_deref()
    }

    /// The connection to the picked instance, when it is up.
    pub fn client(&mut self) -> Option<&mut LinkClient> {
        self.client.as_mut()
    }

    /// Counts successful connections (reconnects and picks), so a caller can tell a new connection
    /// from the same one even when a pick swaps instances within one call.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Sends a request to the picked instance. Any error drops the connection (the stream may be
    /// mid-frame); the next tick reconnects.
    pub fn request(&mut self, request: &Value) -> io::Result<Value> {
        let client = self.client.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        let reply = client.request(request);
        if let Err(e) = &reply {
            self.client = None;
            self.status.push(format!("link: dropped connection after request error: {e}"));
        }
        reply
    }

    /// Events (`changed`, `preset`, ...) from the picked instance; a read error drops the connection.
    pub fn events(&mut self) -> Vec<Value> {
        let Some(client) = self.client.as_mut() else {
            return Vec::new();
        };
        client.events().unwrap_or_else(|e| {
            self.client = None;
            self.status.push(format!("link: dropped connection after read error: {e}"));
            Vec::new()
        })
    }

    /// Picks an instance by key and connects to it; `false` if no such instance is known.
    pub fn pick(&mut self, key: &str) -> bool {
        let Some(found) = self.instances.iter().find(|i| i.key == key) else {
            return false;
        };
        self.status.push(format!("link: picked {}", found.label()));
        self.picked = Some(key.to_owned());
        self.client = None;
        self.connect_picked();
        true
    }

    /// At most every `LINK_SCAN`: rescans the folder, checks the picked connection and
    /// reconnects it when its instance is back.
    pub fn tick(&mut self, now: Instant) {
        if self.next_scan.is_some_and(|t| now < t) {
            return;
        }
        self.next_scan = Some(now + LINK_SCAN);
        self.scan();
        let picked_listed = self.picked_path().is_some();
        if self.client.is_some() && !picked_listed {
            self.client = None;
            self.status.push("link: picked instance went away".into());
        }
        if self.client.is_none() {
            self.connect_picked();
        }
    }

    /// Status lines since the last call.
    pub fn take_status(&mut self) -> Vec<String> {
        std::mem::take(&mut self.status)
    }

    fn scan(&mut self) {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&self.dir)
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        paths.retain(|p| p.extension().is_some_and(|x| x == "sock"));
        paths.sort();
        let mut found = Vec::with_capacity(paths.len());
        for path in paths {
            match self.instances.iter().find(|i| i.path == path).cloned() {
                Some(known) if pid_alive(known.pid_from_key()) => found.push(known),
                Some(_) => self.remove_if_stale(&path),
                None => found.extend(self.probe(path)),
            }
        }
        for gone in self.instances.iter().filter(|i| !found.contains(i)) {
            self.status.push(format!("link: gone {}", gone.label()));
        }
        self.instances = found;
    }

    /// Reads a new socket's `hello`; removes the file when nobody listens (crashed instance).
    fn probe(&mut self, path: PathBuf) -> Option<Instance> {
        match LinkClient::connect(&path) {
            Ok(client) => {
                let instance = client.instance;
                self.status.push(format!("link: found {} [{}]", instance.label(), instance.key));
                Some(instance)
            }
            Err(_) => {
                self.remove_if_stale(&path);
                None
            }
        }
    }

    /// Deletes `path` only under the shared stale rule (refused and its pid not running).
    fn remove_if_stale(&mut self, path: &Path) {
        if is_stale(path) && std::fs::remove_file(path).is_ok() {
            self.status.push(format!("link: removed stale socket {}", path.display()));
        }
    }

    fn connect_picked(&mut self) {
        let Some(path) = self.picked_path() else {
            return;
        };
        match LinkClient::connect(&path) {
            Ok(client) => {
                self.status.push(format!("link: connected {}", client.instance.label()));
                self.client = Some(client);
                self.generation += 1;
            }
            // Nobody listens although the pid runs: the plugin crashed inside its host (#1).
            // Forget it; a rescan re-probes the file as new and lists it only if it answers.
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                if let Some(at) = self.instances.iter().position(|i| i.path == path) {
                    let gone = self.instances.remove(at);
                    self.status.push(format!("link: gone {} (refused reconnect)", gone.label()));
                }
            }
            Err(_) => {}
        }
    }

    fn picked_path(&self) -> Option<PathBuf> {
        let key = self.picked.as_deref()?;
        self.instances.iter().find(|i| i.key == key).map(|i| i.path.clone())
    }
}
