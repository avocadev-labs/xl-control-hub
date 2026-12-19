//! One Hub session, shared by the headless binary and the menu bar app: waits for AVOCADO DRUMS to
//! let go of the controller, builds the profiles, runs the control loop until `running` clears, and
//! hands the device back. The caller holds `hub.lock` (DECISIONS #7) and supplies a [`SessionIo`]
//! for status lines, commands (picks from the app) and snapshots (what the app window shows).

use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::choice::{self, ChoiceWatcher, Target};
use crate::config::{
    CHOICE_POLL, DRUMS_ADDRESS, DRUMS_RELEASE_POLL, DRUMS_RELEASE_WARN, HUB_TAKEOVER_DELAY, LOOP_PERIOD,
    SNAPSHOT_PERIOD,
};
use crate::dfam::DfamProfile;
use crate::drums::{DrumsLink, DrumsProfile, SharedDrums};
use crate::echo::EchoProfile;
use crate::link::{Instance, LinkService, LinkUpdate, socket_dir};
use crate::lira::LiraProfile;
use crate::lock::{drums_holds_device, wait_for_release};
use crate::midi::MidirProvider;
use crate::picker;
use crate::prk4::{LinkBridge, Prk4Profile, SharedBridge};
use crate::quasar::QuasarProfile;
use crate::runner;
use crate::snapshot::Snapshot;
use crate::{Hub, ProfileManager};

/// Something the app asks the running session to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Use this instrument (`None` = automatic), saved to `choice.json` like an OLED pick.
    Pick(Option<Target>),
    /// Forget the remembered choice (delete `choice.json`) and go back to automatic.
    RestoreDefaults,
    /// The macro file was replaced (settings import): PRK-4 reloads it.
    ReloadMacros,
}

/// How a session talks to its host (stdout for the CLI, the window for the app).
pub trait SessionIo {
    /// A status line.
    fn status(&mut self, line: &str);
    /// An error line (something failed but the session goes on).
    fn error(&mut self, line: &str);
    /// Commands received since the last call.
    fn take_commands(&mut self) -> Vec<Command> {
        Vec::new()
    }
    /// True if the host wants snapshots (building one draws the OLED, so the CLI opts out).
    fn wants_snapshots(&self) -> bool {
        false
    }
    /// The latest state, at most every `config::SNAPSHOT_PERIOD`.
    fn publish(&mut self, _snapshot: Snapshot) {}
    /// A line about the session itself (waiting for AVOCADO DRUMS to let go); the CLI prefixes it.
    fn notice(&mut self, line: &str) {
        self.status(line);
    }
    /// The session is up and waits for the controller.
    fn ready(&mut self) {
        self.status("waiting for the Launch Control XL 3");
    }
    /// A failed reply from the PRK-4 link (`link: <reason>`); the CLI keeps it on stdout.
    fn link_error(&mut self, line: &str) {
        self.error(line);
    }
}

/// What the PRK-4 link last reported: the instances and the picked one.
#[derive(Default)]
pub struct Links {
    /// Linked PRK-4 instances.
    pub instances: Vec<Instance>,
    /// The instance the link is talking to.
    pub picked: Option<String>,
}

/// Runs a session in `dir` (the support folder) until `running` clears, then releases the device.
pub fn run(dir: &Path, running: &AtomicBool, io: &mut dyn SessionIo) {
    // AVOCADO DRUMS sees the lock and hands the controller back; the hub opens it only once AVOCADO
    // DRUMS' release lock is free (DECISIONS #8). The delay covers builds without that lock.
    std::thread::sleep(HUB_TAKEOVER_DELAY);
    let released = wait_for_release(
        || drums_holds_device(dir),
        running,
        DRUMS_RELEASE_WARN,
        DRUMS_RELEASE_POLL,
        |line| io.notice(line),
    );
    if released {
        Session::new(dir, io).run(running, io);
    }
}

struct Session {
    dir: std::path::PathBuf,
    hub: Hub<MidirProvider>,
    drums: SharedDrums,
    bridge: SharedBridge,
    dfam: SharedBridge,
    quasar: SharedBridge,
    lira: SharedBridge,
    link: Option<LinkService>,
    choice: Option<Target>,
    watcher: ChoiceWatcher,
    links: Links,
}

impl Session {
    fn new(dir: &Path, io: &mut dyn SessionIo) -> Self {
        let Ok(drums_address) = DRUMS_ADDRESS.parse() else { unreachable!("constant address") };
        let drums: SharedDrums = Rc::new(RefCell::new(DrumsLink::new(drums_address)));
        let bridge: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let dfam: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let quasar: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let lira: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let Some(profiles) = ProfileManager::new(vec![
            Box::new(EchoProfile::default()),
            Box::new(Prk4Profile::new(Rc::clone(&bridge)).with_store(dir)),
            Box::new(DrumsProfile::new(Rc::clone(&drums))),
            Box::new(DfamProfile::new(Rc::clone(&dfam))),
            Box::new(QuasarProfile::new(Rc::clone(&quasar))),
            Box::new(LiraProfile::new(Rc::clone(&lira))),
        ]) else {
            unreachable!("profiles are always given");
        };
        let mut hub = Hub::new(MidirProvider::default(), profiles);
        let link = socket_dir().and_then(|dir| match LinkService::start(dir) {
            Ok(link) => Some(link),
            Err(e) => {
                io.error(&format!("no PRK-4 link thread: {e}"));
                None
            }
        });
        let choice = choice::load(dir);
        let mut watcher = ChoiceWatcher::default();
        watcher.note(choice.as_ref());
        if let Some(Target::Handback(kind)) = choice {
            hub.hand_back(kind);
        }
        Self {
            dir: dir.to_owned(),
            hub,
            drums,
            bridge,
            dfam,
            quasar,
            lira,
            link,
            choice,
            watcher,
            links: Links::default(),
        }
    }

    /// Runs the loop, then hands the device back, also when the loop panicked (the panic is resumed
    /// afterwards so the host still sees it).
    fn run(mut self, running: &AtomicBool, io: &mut dyn SessionIo) {
        let result = panic::catch_unwind(AssertUnwindSafe(|| self.control_loop(running, io)));
        // Leave first and flush its link requests: the link thread drains them before it stops.
        self.hub.leave_profile();
        if let Some(link) = self.link.as_ref() {
            poll_link(link, [&self.bridge, &self.dfam, &self.quasar, &self.lira], &mut self.links, io);
        }
        self.hub.shutdown();
        self.hub.take_status().iter().for_each(|line| io.status(line));
        if let Err(payload) = result {
            panic::resume_unwind(payload);
        }
    }

    fn control_loop(&mut self, running: &AtomicBool, io: &mut dyn SessionIo) {
        let mut next_choice_poll = Instant::now() + CHOICE_POLL;
        let mut next_snapshot = Instant::now();
        io.ready();
        while running.load(Ordering::SeqCst) {
            self.hub.tick(Instant::now());
            self.hub.take_status().iter().for_each(|line| io.status(line));
            if let Some(pick) = self.hub.take_pick() {
                self.set_choice(Some(pick), io);
            }
            for command in io.take_commands() {
                self.command(command, io);
            }
            if Instant::now() >= next_choice_poll {
                next_choice_poll = Instant::now() + CHOICE_POLL;
                if let Some(changed) = runner::poll_choice_file(&mut self.watcher, &self.dir, &mut self.choice) {
                    io.status(&format!("instrument choice changed: {changed:?}"));
                }
            }
            if let Some(link) = self.link.as_ref() {
                poll_link(link, [&self.bridge, &self.dfam, &self.quasar, &self.lira], &mut self.links, io);
            }
            self.drums.borrow_mut().poll(Instant::now());
            self.drums.borrow_mut().take_status().iter().for_each(|line| io.status(line));
            let route = self.route();
            if io.wants_snapshots() && Instant::now() >= next_snapshot {
                next_snapshot = Instant::now() + SNAPSHOT_PERIOD;
                let drums_up = self.drums.borrow().connected();
                io.publish(Snapshot::capture(&self.hub, self.choice.as_ref(), &self.links, drums_up));
            }
            self.apply(&route);
            std::thread::sleep(LOOP_PERIOD);
        }
    }

    fn route(&mut self) -> choice::Route {
        let drums_up = self.drums.borrow().connected();
        let keys: Vec<String> = self.links.instances.iter().map(|i| i.key.clone()).collect();
        self.hub.set_instruments(picker::entries(&self.links.instances, drums_up));
        let route = choice::resolve(self.choice.as_ref(), &keys, self.links.picked.as_deref(), drums_up);
        choice::for_instances(route, &self.links.instances)
    }

    fn apply(&mut self, route: &choice::Route) {
        let mut router = LinkRouter {
            link: self.link.as_ref(),
            links: &mut self.links,
            bridges: [&self.bridge, &self.dfam, &self.quasar, &self.lira],
        };
        runner::apply_route(&mut self.hub, route, &mut router);
    }

    fn command(&mut self, command: Command, io: &mut dyn SessionIo) {
        match command {
            Command::Pick(target) => self.set_choice(target, io),
            Command::RestoreDefaults => match choice::clear(&self.dir) {
                Ok(()) => {
                    self.choice = None;
                    self.watcher.note(None);
                    io.status("defaults restored: instrument choice is automatic");
                }
                Err(e) => io.error(&format!("cannot restore defaults: {e}")),
            },
            Command::ReloadMacros => self.bridge.borrow_mut().reload_macros(),
        }
    }

    /// Uses and saves the choice, reporting (not failing) when the settings file cannot be written.
    fn set_choice(&mut self, target: Option<Target>, io: &mut dyn SessionIo) {
        self.choice = target;
        match choice::save(&self.dir, self.choice.as_ref()) {
            Ok(()) => {
                self.watcher.note(self.choice.as_ref());
                io.status(&format!("instrument choice: {:?}", self.choice));
            }
            Err(e) => io.error(&format!("cannot save the instrument choice: {e}")),
        }
    }
}

/// The session's link side of a route change: flushes the profile that left, then picks.
pub struct LinkRouter<'a> {
    /// The link thread, if it started.
    pub link: Option<&'a LinkService>,
    /// What the link last reported; `picked` is updated on a pick.
    pub links: &'a mut Links,
    /// The PRK-4, DFAM, QUASAR-23 and LIRA-8 profiles' bridges, in that order.
    pub bridges: [&'a SharedBridge; 4],
}

impl runner::LinkRouting for LinkRouter<'_> {
    fn flush_left(&mut self, left: usize) {
        let bridge = match left {
            runner::PRK4 => self.bridges[0],
            runner::DFAM => self.bridges[1],
            runner::QUASAR => self.bridges[2],
            runner::LIRA => self.bridges[3],
            _ => return,
        };
        let alive = self.links.picked.as_ref().is_some_and(|key| self.links.instances.iter().any(|i| &i.key == key));
        match self.link {
            // Commands reach the link thread in order, so these go out before the next pick.
            Some(link) if alive => drain(link, bridge),
            // The old instance is gone: its requests must not reach whichever one is picked next.
            _ => discard(bridge),
        }
    }

    fn pick(&mut self, key: &str) {
        if self.links.picked.as_deref() != Some(key) {
            self.link.iter().for_each(|l| l.pick(key));
            self.links.picked = Some(key.to_owned());
        }
    }
}

/// Logs the link thread's lines, records the instance list, and moves values between the link and
/// the PRK-4, DFAM, QUASAR-23 or LIRA-8 profile (`bridges`, by the picked instance's plugin). Never blocks: the link
/// runs on its own thread.
///
/// Limitation: `LinkUpdate::Reply`/`Event` carry no source instance key, so a frame is routed by
/// `links.picked` as known when it is read. A frame from a new instance that arrives in the same
/// batch before the `Instances` update naming it can reach the old profile's bridge. The session
/// sets `links.picked` itself when it picks, and the link thread announces `Connected` (which
/// clears both bridges' incoming frames) before the new instance's first reply, which keeps this
/// window small; closing it fully needs the link layer to tag frames with their instance key.
fn poll_link(link: &LinkService, bridges: [&SharedBridge; 4], links: &mut Links, io: &mut dyn SessionIo) {
    for update in link.poll() {
        let picked = links.picked.as_ref().and_then(|key| links.instances.iter().find(|i| &i.key == key));
        let bridge = match picked {
            Some(i) if i.is_dfam() => bridges[1],
            Some(i) if i.is_quasar() => bridges[2],
            Some(i) if i.is_lira() => bridges[3],
            _ => bridges[0],
        };
        match update {
            LinkUpdate::Status(line) => io.status(&line),
            LinkUpdate::Instances { list, picked } => {
                links.instances = list;
                links.picked = picked;
            }
            // Both: the picked instance (and so its profile) may have changed with this connection.
            LinkUpdate::Connected => bridges.iter().for_each(|b| b.borrow_mut().reconnected()),
            LinkUpdate::Reply(Ok(frame)) | LinkUpdate::Event(frame) => bridge.borrow_mut().push(frame),
            LinkUpdate::Reply(Err(e)) => io.link_error(&format!("link: {e}")),
        }
    }
    bridges.iter().for_each(|bridge| drain(link, bridge));
}

/// Sends what one profile queued on its bridge.
fn drain(link: &LinkService, bridge: &SharedBridge) {
    let mut bridge = bridge.borrow_mut();
    for (id, value) in bridge.take_sets() {
        link.set(&id, value);
    }
    for id in bridge.take_gets() {
        link.request(serde_json::json!({"type": "get", "id": id}));
    }
    for request in bridge.take_requests() {
        link.request(request);
    }
    if bridge.take_relist() {
        link.request(serde_json::json!({"type": "list"}));
    }
}

/// Drops what one profile queued on its bridge (its instance is gone).
fn discard(bridge: &SharedBridge) {
    let mut bridge = bridge.borrow_mut();
    bridge.take_sets();
    bridge.take_gets();
    bridge.take_requests();
    bridge.take_relist();
}
