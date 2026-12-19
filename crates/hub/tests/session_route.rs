//! Route changes between two linked instances (a PRK-4 and a DFAM Companion): what the old
//! profile's `leave()` queues goes to the old instance only, never to the newly picked one.

use serde_json::{Value, json};
use std::cell::RefCell;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avocado_hal::{Bitmap, ControlId, InputEvent, Rgb};
use xl_control_hub::choice::Route;
use xl_control_hub::echo::EchoProfile;
use xl_control_hub::link::{DFAM_PLUGIN, LinkService, LinkUpdate, PRK4_PLUGIN, read_frame, write_frame};
use xl_control_hub::prk4::{LinkBridge, SharedBridge};
use xl_control_hub::runner;
use xl_control_hub::session::{LinkRouter, Links};
use xl_control_hub::{Action, Hub, MidiPort, PortProvider, Profile, ProfileManager};

const MARKER: &str = "leave-marker";

/// No controller attached: profile switches still run, nothing is sent over MIDI.
struct Absent;

impl PortProvider for Absent {
    fn present(&mut self) -> bool {
        false
    }

    fn open(&mut self) -> Result<Box<dyn MidiPort>, String> {
        Err("absent".into())
    }
}

/// A linked profile whose `leave()` queues one `get` of [`MARKER`] on its bridge.
struct Leaver(SharedBridge);

impl Profile for Leaver {
    fn name(&self) -> &str {
        "leaver"
    }

    fn pages(&self) -> &[&'static str] {
        &["one"]
    }

    fn leave(&mut self) {
        self.0.borrow_mut().queue_get(MARKER);
    }

    fn handle(&mut self, _page: usize, _event: &InputEvent) -> Vec<Action> {
        Vec::new()
    }

    fn leds(&self, _page: usize) -> Vec<(ControlId, Rgb)> {
        Vec::new()
    }

    fn draw(&self, _page: usize, _bitmap: &mut Bitmap, _graphics: bool) {}
}

type RequestLog = Arc<Mutex<Vec<Value>>>;

/// A fake instance of `plugin` that logs every request and answers with a `value`.
fn fake_instance(dir: &Path, key: &str, plugin: &str) -> RequestLog {
    let log = RequestLog::default();
    let writer = log.clone();
    let listener = UnixListener::bind(dir.join(format!("{key}.sock"))).expect("bind");
    let hello = json!({"type": "hello", "v": 1, "plugin": plugin, "version": "0.9.0", "pid": 42,
        "instance": key.rsplit('-').next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(1)});
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            if write_frame(&mut stream, hello.to_string().as_bytes()).is_err() {
                continue;
            }
            let writer = writer.clone();
            std::thread::spawn(move || {
                while let Ok(frame) = read_frame(&mut stream) {
                    let req: Value = serde_json::from_slice(&frame).unwrap_or_default();
                    writer.lock().expect("log").push(req.clone());
                    let reply = json!({"type": "value", "id": req["id"], "value": 0.5});
                    let _ = write_frame(&mut stream, reply.to_string().as_bytes());
                }
            });
        }
    });
    log
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xlch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

fn marked(log: &RequestLog) -> bool {
    log.lock().expect("log").iter().any(|r| r["id"] == MARKER)
}

/// Polls the link until `done` holds (keeping `links` up to date), or panics after 5 s.
fn wait(service: &LinkService, links: &mut Links, mut done: impl FnMut(&Links) -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !done(links) {
        assert!(Instant::now() < until, "timed out");
        for update in service.poll() {
            if let LinkUpdate::Instances { list, picked } = update {
                links.instances = list;
                links.picked = picked;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Rig {
    hub: Hub<Absent>,
    prk4: SharedBridge,
    dfam: SharedBridge,
    quasar: SharedBridge,
    lira: SharedBridge,
    service: LinkService,
    links: Links,
    logs: [RequestLog; 2],
    keys: [String; 2],
}

impl Rig {
    fn new(name: &str) -> Self {
        let dir = temp_dir(name);
        let keys = [format!("{}-1", std::process::id()), format!("{}-2", std::process::id())];
        let logs = [fake_instance(&dir, &keys[0], PRK4_PLUGIN), fake_instance(&dir, &keys[1], DFAM_PLUGIN)];
        let prk4: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let dfam: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let quasar: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let lira: SharedBridge = Rc::new(RefCell::new(LinkBridge::default()));
        let profiles = ProfileManager::new(vec![
            Box::new(EchoProfile::default()),
            Box::new(Leaver(Rc::clone(&prk4))),
            Box::new(EchoProfile::default()),
            Box::new(Leaver(Rc::clone(&dfam))),
            Box::new(Leaver(Rc::clone(&quasar))),
            Box::new(Leaver(Rc::clone(&lira))),
        ])
        .expect("profiles");
        let service = LinkService::start(dir).expect("start");
        let mut links = Links::default();
        wait(&service, &mut links, |l| l.instances.len() == 2);
        Self { hub: Hub::new(Absent, profiles), prk4, dfam, quasar, lira, service, links, logs, keys }
    }

    fn apply(&mut self, route: &Route) {
        let mut router = LinkRouter {
            link: Some(&self.service),
            links: &mut self.links,
            bridges: [&self.prk4, &self.dfam, &self.quasar, &self.lira],
        };
        runner::apply_route(&mut self.hub, route, &mut router);
    }

    /// Picks the PRK-4 instance and waits until its connection has seen traffic.
    fn on_prk4(&mut self) {
        self.apply(&Route::Prk4(self.keys[0].clone()));
        self.service.request(json!({"type": "get", "id": "probe"}));
        let log = self.logs[0].clone();
        wait(&self.service, &mut self.links, |_| log.lock().expect("log").iter().any(|r| r["id"] == "probe"));
    }
}

#[test]
fn leave_requests_go_only_to_the_old_instance() {
    let mut rig = Rig::new("route-leave");
    rig.on_prk4();
    rig.apply(&Route::Dfam(rig.keys[1].clone()));
    assert_eq!(rig.hub.profiles().active(), runner::DFAM);
    let prk4_log = rig.logs[0].clone();
    wait(&rig.service, &mut rig.links, |_| marked(&prk4_log));
    // The DFAM got picked after the flush; give its connection time to receive anything stray.
    rig.service.request(json!({"type": "get", "id": "probe"}));
    let dfam_log = rig.logs[1].clone();
    wait(&rig.service, &mut rig.links, |_| dfam_log.lock().expect("log").iter().any(|r| r["id"] == "probe"));
    assert!(!marked(&rig.logs[1]), "leave() of PRK-4 reached the DFAM: {:?}", rig.logs[1].lock());
}

#[test]
fn leave_requests_are_dropped_when_the_old_instance_is_gone() {
    let mut rig = Rig::new("route-gone");
    rig.on_prk4();
    // The PRK-4 is no longer listed (it quit): its leave() requests have nowhere to go.
    rig.links.instances.retain(|i| i.is_dfam());
    rig.apply(&Route::Dfam(rig.keys[1].clone()));
    rig.service.request(json!({"type": "get", "id": "probe"}));
    let dfam_log = rig.logs[1].clone();
    wait(&rig.service, &mut rig.links, |_| dfam_log.lock().expect("log").iter().any(|r| r["id"] == "probe"));
    assert!(!marked(&rig.logs[0]) && !marked(&rig.logs[1]));
    assert!(rig.prk4.borrow_mut().take_gets().is_empty(), "dropped, not left queued");
}
