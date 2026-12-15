//! PRK-4 link discovery and picker against fake PRK-4 sockets in a temporary folder.

use serde_json::{Value, json};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use xl_control_hub::link::{LinkManager, read_frame, write_frame};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xlch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

/// A fake PRK-4 instance: sends `hello` to every connection and answers `get` with 0.5.
fn fake_prk4(dir: &Path, key: &str, track: Option<&str>) -> (PathBuf, JoinHandle<()>) {
    let path = dir.join(format!("{key}.sock"));
    let listener = UnixListener::bind(&path).expect("bind");
    let instance: u64 = key.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(1);
    let hello = json!({"type": "hello", "v": 1, "plugin": "PRK-4", "version": "0.9.0",
        "pid": 42, "instance": instance, "track": track});
    let thread = std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            if write_frame(&mut stream, hello.to_string().as_bytes()).is_err() {
                continue;
            }
            std::thread::spawn(move || {
                while let Ok(frame) = read_frame(&mut stream) {
                    let req: Value = serde_json::from_slice(&frame).unwrap_or_default();
                    let reply = json!({"type": "value", "id": req["id"], "value": 0.5});
                    let _ = write_frame(&mut stream, reply.to_string().as_bytes());
                }
            });
        }
    });
    (path, thread)
}

fn scan(link: &mut LinkManager, at: &mut Instant) {
    *at += Duration::from_secs(2);
    link.tick(*at);
}

#[test]
fn lists_instances_and_removes_stale_sockets() {
    let dir = temp_dir("list");
    let (_a, _ta) = fake_prk4(&dir, "42-1", Some("Drums"));
    let (_b, _tb) = fake_prk4(&dir, "42-2", None);
    let stale = dir.join("7-1.sock");
    drop(UnixListener::bind(&stale).expect("stale"));
    std::fs::write(dir.join("notes.txt"), "not a socket").expect("write");

    let mut link = LinkManager::new(dir.clone());
    link.tick(Instant::now());
    let keys: Vec<&str> = link.instances().iter().map(|i| i.key.as_str()).collect();
    assert_eq!(keys, ["42-1", "42-2"]);
    assert_eq!(link.instances()[0].track.as_deref(), Some("Drums"));
    assert!(!stale.exists(), "stale socket removed");
    let log = link.take_status();
    assert!(log.iter().any(|l| l.contains("Drums")), "{log:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pick_connects_and_reconnects_when_the_instance_returns() {
    let dir = temp_dir("pick");
    let (path, _thread) = fake_prk4(&dir, "42-1", None);
    let mut link = LinkManager::new(dir.clone());
    let mut at = Instant::now();
    link.tick(at);
    assert!(!link.pick("nope"));
    assert!(link.pick("42-1"));
    let client = link.client().expect("connected");
    let reply = client.request(&json!({"type": "get", "id": "tune_1"})).expect("reply");
    assert_eq!(reply["value"], 0.5);

    // The instance goes away (socket file removed on stop).
    std::fs::remove_file(&path).expect("remove");
    scan(&mut link, &mut at);
    assert!(link.client().is_none());
    assert!(link.instances().is_empty());
    assert!(link.take_status().iter().any(|l| l.contains("went away")));

    // It comes back under the same key: the pick is kept and the link reconnects.
    let (_path, _thread) = fake_prk4(&dir, "42-1", None);
    scan(&mut link, &mut at);
    assert_eq!(link.picked(), Some("42-1"));
    assert!(link.client().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
