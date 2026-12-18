//! PRK-4 link discovery and picker against fake PRK-4 sockets in a temporary folder.

use serde_json::{Value, json};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use xl_control_hub::link::{Command, LinkManager, LinkService, LinkUpdate, coalesce, read_frame, write_frame};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xlch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

/// A socket key `<pid>-<n>` with this test process's pid, so the instance counts as running.
fn key(n: u32) -> String {
    format!("{}-{n}", std::process::id())
}

/// A pid that is not running (above macOS's pid range).
const DEAD_PID: i32 = i32::MAX;

/// Counts connections to a fake instance (each one costs the plugin a `hello`).
type Connections = std::sync::Arc<std::sync::atomic::AtomicUsize>;

/// A fake PRK-4 instance: sends `hello` to every connection and answers `get` with 0.5;
/// answers `{"type": "hang"}` with half a frame and then silence.
fn fake_prk4(dir: &Path, key: &str, track: Option<&str>) -> (PathBuf, JoinHandle<()>) {
    let (path, thread, _) = fake_prk4_counted(dir, key, track);
    (path, thread)
}

fn fake_prk4_counted(dir: &Path, key: &str, track: Option<&str>) -> (PathBuf, JoinHandle<()>, Connections) {
    let (path, thread, connections, _) = fake_prk4_logged(dir, key, track);
    (path, thread, connections)
}

/// Request types a fake instance received, in order.
type RequestLog = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

fn fake_prk4_logged(dir: &Path, key: &str, track: Option<&str>) -> (PathBuf, JoinHandle<()>, Connections, RequestLog) {
    let log = RequestLog::default();
    let writer = log.clone();
    let path = dir.join(format!("{key}.sock"));
    let connections = Connections::default();
    let counter = connections.clone();
    let listener = UnixListener::bind(&path).expect("bind");
    let instance: u64 = key.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(1);
    let hello = json!({"type": "hello", "v": 1, "plugin": "PRK-4", "version": "0.9.0",
        "pid": 42, "instance": instance, "track": track});
    let thread = std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if write_frame(&mut stream, hello.to_string().as_bytes()).is_err() {
                continue;
            }
            let writer = writer.clone();
            std::thread::spawn(move || {
                while let Ok(frame) = read_frame(&mut stream) {
                    let req: Value = serde_json::from_slice(&frame).unwrap_or_default();
                    writer.lock().expect("log").push(req["type"].as_str().unwrap_or_default().to_owned());
                    if req["type"] == "hang" {
                        let _ = std::io::Write::write_all(&mut stream, &[0, 0, 0, 9, b'{']);
                        std::thread::sleep(Duration::from_secs(5));
                        return;
                    }
                    let reply = json!({"type": "value", "id": req["id"], "value": 0.5});
                    let _ = write_frame(&mut stream, reply.to_string().as_bytes());
                }
            });
        }
    });
    (path, thread, connections, log)
}

fn scan(link: &mut LinkManager, at: &mut Instant) {
    *at += Duration::from_secs(2);
    link.tick(*at);
}

#[test]
fn lists_instances_and_removes_only_dead_stale_sockets() {
    let dir = temp_dir("list");
    let (a, b) = (key(1), key(2));
    let (_a, _ta) = fake_prk4(&dir, &a, Some("Drums"));
    let (_b, _tb) = fake_prk4(&dir, &b, None);
    // Refuses connections and its pid is gone: a crashed instance.
    let stale = dir.join(format!("{DEAD_PID}-1.sock"));
    drop(UnixListener::bind(&stale).expect("stale"));
    // Refuses connections but its pid runs (launchd, pid 1): maybe still starting, kept.
    let live_pid = dir.join("1-1.sock");
    drop(UnixListener::bind(&live_pid).expect("live pid"));
    // Our own pid is never removed.
    let own = dir.join(format!("{}-99.sock", std::process::id()));
    drop(UnixListener::bind(&own).expect("own"));
    std::fs::write(dir.join("notes.txt"), "not a socket").expect("write");

    let mut link = LinkManager::new(dir.clone());
    link.tick(Instant::now());
    let keys: Vec<&str> = link.instances().iter().map(|i| i.key.as_str()).collect();
    assert_eq!(keys, [a.as_str(), b.as_str()]);
    assert_eq!(link.instances()[0].track.as_deref(), Some("Drums"));
    assert!(!stale.exists(), "dead stale socket removed");
    assert!(live_pid.exists(), "socket of a running pid kept");
    assert!(own.exists(), "own pid kept");
    let log = link.take_status();
    assert!(log.iter().any(|l| l.contains("Drums")), "{log:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn known_instances_are_not_reconnected_every_scan() {
    let dir = temp_dir("noprobe");
    let (_path, _thread, connections) = fake_prk4_counted(&dir, &key(1), None);
    let mut link = LinkManager::new(dir.clone());
    let mut at = Instant::now();
    link.tick(at);
    for _ in 0..5 {
        scan(&mut link, &mut at);
    }
    assert_eq!(link.instances().len(), 1);
    assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 1, "only the first probe connects");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pick_connects_and_reconnects_when_the_instance_returns() {
    let dir = temp_dir("pick");
    let k = key(1);
    let (path, _thread) = fake_prk4(&dir, &k, None);
    let mut link = LinkManager::new(dir.clone());
    let mut at = Instant::now();
    link.tick(at);
    assert!(!link.pick("nope"));
    assert!(link.pick(&k));
    let reply = link.request(&json!({"type": "get", "id": "tune_1"})).expect("reply");
    assert_eq!(reply["value"], 0.5);

    // The instance goes away (socket file removed on stop).
    std::fs::remove_file(&path).expect("remove");
    scan(&mut link, &mut at);
    assert!(link.client().is_none());
    assert!(link.instances().is_empty());
    assert!(link.take_status().iter().any(|l| l.contains("went away")));

    // It comes back under the same key: the pick is kept and the link reconnects.
    let (_path, _thread) = fake_prk4(&dir, &k, None);
    scan(&mut link, &mut at);
    assert_eq!(link.picked(), Some(k.as_str()));
    assert!(link.client().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn request_error_drops_the_connection() {
    let dir = temp_dir("drop");
    let k = key(1);
    let (_path, _thread) = fake_prk4(&dir, &k, None);
    let mut link = LinkManager::new(dir.clone());
    link.tick(Instant::now());
    assert!(link.pick(&k));
    assert!(link.request(&json!({"type": "hang"})).is_err(), "half a frame times out");
    assert!(link.client().is_none(), "a stream left mid-frame is not reused");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Waits up to two seconds for an update matching `want`.
fn wait_for(service: &LinkService, want: impl Fn(&LinkUpdate) -> bool) -> Option<LinkUpdate> {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Some(found) = service.poll().into_iter().find(|u| want(u)) {
            return Some(found);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn service_runs_the_link_off_the_caller_thread() {
    let dir = temp_dir("service");
    let k = key(1);
    let (_path, _thread) = fake_prk4(&dir, &k, None);
    let service = LinkService::start(dir.clone()).expect("start");
    let listed = wait_for(&service, |u| matches!(u, LinkUpdate::Instances { list, .. } if !list.is_empty()));
    assert!(listed.is_some(), "instance reported");
    service.pick(&k);
    assert!(wait_for(&service, |u| matches!(u, LinkUpdate::Status(l) if l.contains("connected"))).is_some());

    // A stuck instance: the caller's poll stays instant while the link thread waits it out.
    service.request(json!({"type": "hang"}));
    let started = Instant::now();
    for _ in 0..20 {
        let _ = service.poll();
    }
    assert!(started.elapsed() < Duration::from_millis(50), "poll never blocks");
    let reply = wait_for(&service, |u| matches!(u, LinkUpdate::Reply(Err(_))));
    assert!(matches!(reply, Some(LinkUpdate::Reply(Err(_)))), "{reply:?}");

    let stopped = Instant::now();
    drop(service);
    assert!(stopped.elapsed() < Duration::from_secs(1), "drop joins promptly");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn picking_another_instance_is_a_new_connection() {
    let dir = temp_dir("repick");
    let (a, b) = (key(1), key(2));
    let (_pa, _ta, _ca, log_a) = fake_prk4_logged(&dir, &a, None);
    let (_pb, _tb, _cb, log_b) = fake_prk4_logged(&dir, &b, None);
    let service = LinkService::start(dir.clone()).expect("start");
    assert!(wait_for(&service, |u| matches!(u, LinkUpdate::Instances { list, .. } if list.len() == 2)).is_some());
    service.pick(&a);
    assert!(wait_for(&service, |u| *u == LinkUpdate::Connected).is_some(), "A connected");
    service.pick(&b);
    assert!(wait_for(&service, |u| *u == LinkUpdate::Connected).is_some(), "B connected");
    let deadline = Instant::now() + Duration::from_secs(2);
    while log_b.lock().expect("log").len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*log_b.lock().expect("log"), ["subscribe", "list"], "B subscribed and listed");
    assert_eq!(*log_a.lock().expect("log"), ["subscribe", "list"]);
    drop(service);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rescans_keep_running_under_steady_command_traffic() {
    let dir = temp_dir("starve");
    let service = LinkService::start(dir.clone()).expect("start");
    let k = key(1);
    let started = Instant::now();
    let mut instance = None;
    let mut found = false;
    // A command every 5 ms (faster than LINK_IDLE), as while a knob turns.
    while started.elapsed() < Duration::from_secs(3) && !found {
        if instance.is_none() && started.elapsed() > Duration::from_millis(100) {
            instance = Some(fake_prk4(&dir, &k, None));
        }
        service.request(json!({"type": "get", "id": "tune_1"}));
        found = service.poll().iter().any(|u| matches!(u, LinkUpdate::Instances { list, .. } if !list.is_empty()));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(found, "the new instance was found while commands kept coming");
    drop(service);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn queued_sets_keep_the_latest_value_per_param() {
    let set = |id: &str, v: f64| Command::Set(id.into(), v);
    let pick = Command::Pick("k".into());
    let out =
        coalesce(vec![set("tune_1", 0.1), set("level_1", 0.5), set("tune_1", 0.3), pick.clone(), set("tune_1", 0.4)]);
    assert_eq!(out, vec![set("tune_1", 0.4), set("level_1", 0.5), pick]);
}

#[test]
fn events_between_replies_are_kept_and_read_without_blocking() {
    let dir = temp_dir("events");
    let path = dir.join(format!("{}.sock", key(1)));
    let listener = UnixListener::bind(&path).expect("bind");
    let hello =
        json!({"type": "hello", "v": 1, "plugin": "PRK-4", "version": "t", "pid": 1, "instance": 1, "track": null});
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        for frame in [hello, json!({"type": "changed", "id": "tune_1", "value": 0.25}), json!({"type": "ok"})] {
            write_frame(&mut stream, frame.to_string().as_bytes()).expect("write");
        }
        let _ = read_frame(&mut stream);
        write_frame(&mut stream, json!({"type": "preset", "rev": 2}).to_string().as_bytes()).expect("write");
        std::thread::sleep(Duration::from_millis(300));
    });
    let mut client = xl_control_hub::link::LinkClient::connect(&path).expect("connect");
    let reply = client.request(&json!({"type": "subscribe"})).expect("reply");
    assert_eq!(reply["type"], "ok");
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    let events = client.events().expect("events");
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0]["id"], "tune_1");
    assert_eq!(events[1]["type"], "preset");
    assert!(client.events().expect("none").is_empty());
    assert!(started.elapsed() < Duration::from_millis(100), "no blocking when idle");
    server.join().expect("server");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fake instance that can quit: its listener closes, its open streams end, its file goes.
struct QuittableFake {
    path: PathBuf,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl QuittableFake {
    fn start(dir: &Path, key: &str) -> Self {
        let path = dir.join(format!("{key}.sock"));
        let listener = UnixListener::bind(&path).expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        let hello = json!({"type": "hello", "v": 1, "plugin": "PRK-4", "version": "0.9.0", "pid": 42, "instance": 1});
        let thread = std::thread::spawn(move || {
            let mut streams = Vec::new();
            while !flag.load(std::sync::atomic::Ordering::SeqCst) {
                if let Ok((mut stream, _)) = listener.accept() {
                    let _ = stream.set_nonblocking(false);
                    let _ = write_frame(&mut stream, hello.to_string().as_bytes());
                    let _ = stream.set_nonblocking(true);
                    streams.push(stream);
                }
                for stream in &mut streams {
                    if let Ok(frame) = read_frame(stream) {
                        let req: Value = serde_json::from_slice(&frame).unwrap_or_default();
                        let reply = json!({"type": "value", "id": req["id"], "value": 0.5});
                        let _ = stream.set_nonblocking(false);
                        let _ = write_frame(stream, reply.to_string().as_bytes());
                        let _ = stream.set_nonblocking(true);
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        Self { path, stop, thread: Some(thread) }
    }

    fn quit(mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

fn instances_are(service: &LinkService, keys: &[&str]) -> bool {
    wait_for(service, |u| {
        matches!(u, LinkUpdate::Instances { list, .. }
            if list.iter().map(|i| i.key.as_str()).collect::<Vec<_>>() == keys)
    })
    .is_some()
}

#[test]
fn service_finds_an_instance_started_after_it() {
    let dir = temp_dir("late");
    let service = LinkService::start(dir.clone()).expect("start");
    assert!(instances_are(&service, &[]), "empty list first");
    let k = key(1);
    let fake = QuittableFake::start(&dir, &k);
    assert!(instances_are(&service, &[&k]), "late instance reported within the rescan period");
    service.pick(&k);
    assert!(wait_for(&service, |u| *u == LinkUpdate::Connected).is_some(), "late instance linked");
    drop(service);
    fake.quit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn service_drops_a_quit_instance_and_links_its_restart() {
    let dir = temp_dir("restart");
    let service = LinkService::start(dir.clone()).expect("start");
    let first = format!("{}-1", std::process::id());
    let fake = QuittableFake::start(&dir, &first);
    assert!(instances_are(&service, &[&first]));
    service.pick(&first);
    assert!(wait_for(&service, |u| *u == LinkUpdate::Connected).is_some(), "first linked");
    service.request(json!({"type": "get", "id": "tune_1"}));
    fake.quit();
    assert!(instances_are(&service, &[]), "quit instance dropped");
    // The restart: a new pid, so a new key (this test's pid stands in for a running one).
    let second = format!("{}-2", std::process::id());
    let fake = QuittableFake::start(&dir, &second);
    assert!(instances_are(&service, &[&second]), "restarted instance reported");
    service.pick(&second);
    assert!(wait_for(&service, |u| *u == LinkUpdate::Connected).is_some(), "restarted instance linked");
    drop(service);
    fake.quit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_protocol_event_between_request_and_reply_is_delivered_not_taken_as_the_reply() {
    let dir = temp_dir("all-events");
    let path = dir.join(format!("{}.sock", key(1)));
    let listener = UnixListener::bind(&path).expect("bind");
    let hello =
        json!({"type": "hello", "v": 1, "plugin": "PRK-4", "version": "t", "pid": 1, "instance": 1, "track": null});
    let events = [
        json!({"type": "routes", "routes": [null, null, null, null]}),
        json!({"type": "offsets", "values": [[0.0], [0.0], [0.0], [0.0]]}),
        json!({"type": "pattern", "voice": 1, "track": {"len": 16}}),
        json!({"type": "playhead", "pos": [3, -1, -1, -1]}),
    ];
    let sent = events.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        write_frame(&mut stream, hello.to_string().as_bytes()).expect("hello");
        for reply in [json!({"type": "value", "id": "tune_1", "value": 0.5}), json!({"type": "ok"})] {
            let _ = read_frame(&mut stream);
            for event in &sent {
                write_frame(&mut stream, event.to_string().as_bytes()).expect("event");
            }
            write_frame(&mut stream, reply.to_string().as_bytes()).expect("reply");
        }
        std::thread::sleep(Duration::from_millis(300));
    });
    let mut client = xl_control_hub::link::LinkClient::connect(&path).expect("connect");
    let first = client.request(&json!({"type": "get", "id": "tune_1"})).expect("get");
    assert_eq!(first["type"], "value", "{first:?}");
    let second = client.request(&json!({"type": "set", "id": "tune_1", "value": 0.5})).expect("set");
    assert_eq!(second["type"], "ok", "{second:?}");
    let got = client.events().expect("events");
    let want: Vec<Value> = events.iter().chain(events.iter()).cloned().collect();
    assert_eq!(got, want);
    server.join().expect("server");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_future_event_is_kept_as_an_event_not_taken_as_the_reply() {
    let dir = temp_dir("future-event");
    let path = dir.join(format!("{}.sock", key(1)));
    let listener = UnixListener::bind(&path).expect("bind");
    let hello =
        json!({"type": "hello", "v": 1, "plugin": "PRK-4", "version": "t", "pid": 1, "instance": 1, "track": null});
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        write_frame(&mut stream, hello.to_string().as_bytes()).expect("hello");
        let _ = read_frame(&mut stream);
        for frame in [json!({"type": "future_thing"}), json!({"type": "value", "id": "tune_1", "value": 0.5})] {
            write_frame(&mut stream, frame.to_string().as_bytes()).expect("frame");
        }
        std::thread::sleep(Duration::from_millis(300));
    });
    let mut client = xl_control_hub::link::LinkClient::connect(&path).expect("connect");
    let reply = client.request(&json!({"type": "get", "id": "tune_1"})).expect("get");
    assert_eq!(reply["type"], "value", "{reply:?}");
    assert_eq!(client.events().expect("events"), vec![json!({"type": "future_thing"})]);
    server.join().expect("server");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fake instance that crashes after `accepts` connections: its listener closes but the socket
/// file stays and its pid (this test process, the "DAW") keeps running.
fn crashing_prk4(dir: &Path, key: &str, accepts: usize) -> (PathBuf, JoinHandle<()>) {
    let path = dir.join(format!("{key}.sock"));
    let listener = UnixListener::bind(&path).expect("bind");
    let hello = json!({"type": "hello", "v": 1, "plugin": "PRK-4", "version": "0.9.0", "pid": 42, "instance": 1});
    let thread = std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten().take(accepts) {
            let _ = write_frame(&mut stream, hello.to_string().as_bytes());
        }
    });
    (path, thread)
}

#[test]
fn instance_crashed_inside_a_running_daw_is_forgotten_after_a_failed_reconnect() {
    let dir = temp_dir("crash");
    let k = key(1);
    let (path, thread) = crashing_prk4(&dir, &k, 2);
    let mut link = LinkManager::new(dir.clone());
    let mut at = Instant::now();
    link.tick(at);
    assert!(link.pick(&k));
    thread.join().expect("crashed");
    assert!(link.request(&json!({"type": "get", "id": "tune_1"})).is_err(), "crashed mid-session");
    scan(&mut link, &mut at);
    assert!(link.instances().is_empty(), "refused reconnect drops it from the list");
    assert!(path.exists(), "file kept: its pid still runs");
    scan(&mut link, &mut at);
    assert!(link.instances().is_empty(), "not listed again while it refuses");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn instance_dropped_after_a_refused_reconnect_is_listed_again_once_it_answers() {
    let dir = temp_dir("crashback");
    let k = key(1);
    let (path, thread) = crashing_prk4(&dir, &k, 2);
    let mut link = LinkManager::new(dir.clone());
    let mut at = Instant::now();
    link.tick(at);
    assert!(link.pick(&k));
    thread.join().expect("crashed");
    assert!(link.request(&json!({"type": "get", "id": "tune_1"})).is_err(), "crashed mid-session");
    scan(&mut link, &mut at);
    assert!(link.instances().is_empty(), "refused reconnect drops it from the list");
    std::fs::remove_file(&path).expect("old socket");
    let (_path, _thread) = fake_prk4(&dir, &k, None);
    scan(&mut link, &mut at);
    assert_eq!(link.instances().len(), 1, "listed again once its socket answers");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reply_in_the_same_batch_as_a_pick_follows_connected() {
    let dir = temp_dir("pickbatch");
    let k = key(1);
    let (_path, _thread) = fake_prk4(&dir, &k, None);
    let mut link = LinkManager::new(dir.clone());
    link.tick(Instant::now());
    // Both commands sit in the inbox before the thread starts, so its first loop drains them as
    // one batch: the Pick connects and the get replies in that same batch.
    let queued = vec![Command::Pick(k.clone()), Command::Request(json!({"type": "get", "id": "tune_1"}))];
    let service = LinkService::start_queued(link, queued).expect("start");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut seen = Vec::new();
    while Instant::now() < deadline
        && !seen.iter().any(|u| matches!(u, LinkUpdate::Reply(Ok(r)) if r["id"] == "tune_1"))
    {
        seen.extend(service.poll().into_iter().filter(|u| matches!(u, LinkUpdate::Connected | LinkUpdate::Reply(_))));
        std::thread::sleep(Duration::from_millis(5));
    }
    let connected = seen.iter().position(|u| *u == LinkUpdate::Connected).expect("connected");
    let reply = seen.iter().position(|u| matches!(u, LinkUpdate::Reply(Ok(r)) if r["id"] == "tune_1")).expect("reply");
    assert!(connected < reply, "the get reply must come after Connected, or reconnected() clears it: {seen:?}");
    drop(service);
    let _ = std::fs::remove_dir_all(&dir);
}
