//! Instance discovery and the picker: rescans the socket folder, removes stale sockets, keeps the
//! picked instance connected and reconnects when it reappears under the same key.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::client::{Instance, LinkClient};
use crate::config::LINK_SCAN;

/// Known PRK-4 instances and the picked one.
pub struct LinkManager {
    dir: PathBuf,
    instances: Vec<Instance>,
    picked: Option<String>,
    client: Option<LinkClient>,
    next_scan: Option<Instant>,
    status: Vec<String>,
}

impl LinkManager {
    /// Watches `dir` (see `link::socket_dir`).
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, instances: Vec::new(), picked: None, client: None, next_scan: None, status: Vec::new() }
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
                Some(known) if Self::listens(&known) => found.push(known),
                Some(_) => self.remove_stale(&path),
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
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                self.remove_stale(&path);
                None
            }
            Err(_) => None,
        }
    }

    /// A known instance still listens (a crashed one leaves its file but refuses connections).
    fn listens(known: &Instance) -> bool {
        std::os::unix::net::UnixStream::connect(&known.path).is_ok()
    }

    fn remove_stale(&mut self, path: &Path) {
        let _ = std::fs::remove_file(path);
        self.status.push(format!("link: removed stale socket {}", path.display()));
    }

    fn connect_picked(&mut self) {
        let Some(path) = self.picked_path() else {
            return;
        };
        if let Ok(client) = LinkClient::connect(&path) {
            self.status.push(format!("link: connected {}", client.instance.label()));
            self.client = Some(client);
        }
    }

    fn picked_path(&self) -> Option<PathBuf> {
        let key = self.picked.as_deref()?;
        self.instances.iter().find(|i| i.key == key).map(|i| i.path.clone())
    }
}
