//! Hub behaviour against a fake MIDI port: connect, diffing, pages, profiles, reconnect.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use avocado_lcxl3::protocol::{PAGE_DOWN, SYSEX_HEADER, daw_mode};
use xl_control_hub::echo::EchoProfile;
use xl_control_hub::{Hub, MidiPort, PortProvider, Profile, ProfileManager};

#[derive(Default)]
struct Wire {
    present: bool,
    fail_sends: bool,
    opens: u32,
    sent: Vec<Vec<u8>>,
    inbox: VecDeque<Vec<u8>>,
}

type Shared = Rc<RefCell<Wire>>;

struct FakeProvider(Shared);
struct FakePort(Shared);

impl PortProvider for FakeProvider {
    fn present(&mut self) -> bool {
        self.0.borrow().present
    }

    fn open(&mut self) -> Result<Box<dyn MidiPort>, String> {
        self.0.borrow_mut().opens += 1;
        Ok(Box::new(FakePort(Rc::clone(&self.0))))
    }
}

impl MidiPort for FakePort {
    fn send(&mut self, message: &[u8]) -> Result<(), String> {
        let mut wire = self.0.borrow_mut();
        if wire.fail_sends {
            return Err("device gone".into());
        }
        wire.sent.push(message.to_vec());
        Ok(())
    }

    fn receive(&mut self) -> Vec<Vec<u8>> {
        self.0.borrow_mut().inbox.drain(..).collect()
    }
}

struct Rig {
    hub: Hub<FakeProvider>,
    wire: Shared,
    now: Instant,
}

fn frame_ack() -> Vec<u8> {
    let mut m = SYSEX_HEADER.to_vec();
    m.extend([0x09, 0x7F, 0xF7]);
    m
}

fn is_frame(m: &[u8]) -> bool {
    m.starts_with(&SYSEX_HEADER) && m.get(6) == Some(&0x09)
}

fn is_cc(m: &[u8]) -> bool {
    m.first().is_some_and(|s| s & 0xF0 == 0xB0)
}

impl Rig {
    fn with_profiles(count: usize) -> Self {
        let profiles: Vec<Box<dyn Profile>> = (0..count).map(|_| Box::new(EchoProfile::default()) as _).collect();
        let wire = Rc::new(RefCell::new(Wire { present: true, ..Wire::default() }));
        let manager = ProfileManager::new(profiles).expect("profiles");
        let hub = Hub::new(FakeProvider(Rc::clone(&wire)), manager);
        Self { hub, wire, now: Instant::now() }
    }

    /// Connected, with the first frame acknowledged and the wire log cleared.
    fn connected(count: usize) -> Self {
        let mut rig = Self::with_profiles(count);
        rig.tick(0);
        rig.settle();
        rig
    }

    fn tick(&mut self, after_ms: u64) {
        self.now += Duration::from_millis(after_ms);
        self.hub.tick(self.now);
    }

    fn input(&mut self, message: &[u8]) {
        self.wire.borrow_mut().inbox.push_back(message.to_vec());
    }

    /// Acknowledges frames until the hub has nothing more to send, then clears the log.
    fn settle(&mut self) {
        for _ in 0..10 {
            self.input(&frame_ack());
            self.tick(200);
        }
        self.wire.borrow_mut().sent.clear();
    }

    fn sent(&self) -> Vec<Vec<u8>> {
        self.wire.borrow().sent.clone()
    }
}

#[test]
fn connect_turns_daw_mode_on_and_shutdown_turns_it_off() {
    let mut rig = Rig::with_profiles(1);
    rig.tick(0);
    assert!(rig.hub.connected());
    assert!(rig.sent().contains(&daw_mode(true)));
    rig.hub.shutdown();
    assert_eq!(rig.sent().last(), Some(&daw_mode(false)));
    assert!(!rig.hub.connected());
}

#[test]
fn unchanged_state_sends_nothing() {
    let mut rig = Rig::connected(1);
    for _ in 0..5 {
        rig.tick(100);
    }
    assert!(rig.sent().is_empty(), "sent {:?}", rig.sent());
}

#[test]
fn page_switch_sends_no_control_values() {
    let mut rig = Rig::connected(1);
    rig.input(&[0xB0, PAGE_DOWN, 0x7F]);
    rig.input(&[0xB0, PAGE_DOWN, 0x00]);
    rig.tick(100);
    assert_eq!(rig.hub.profiles().page(), 1);
    assert!(!rig.sent().iter().any(|m| is_cc(m)), "sent {:?}", rig.sent());
    assert!(rig.sent().iter().any(|m| is_frame(m)), "the page name should be redrawn");
}

#[test]
fn profile_switch_keeps_connection_and_last_page() {
    let mut rig = Rig::connected(2);
    rig.input(&[0xB0, PAGE_DOWN, 0x7F]);
    rig.tick(100);
    assert!(rig.hub.switch_profile(1));
    rig.tick(100);
    assert_eq!(rig.hub.profiles().page(), 0);
    assert!(rig.hub.switch_profile(0));
    rig.tick(100);
    assert_eq!(rig.hub.profiles().page(), 1);
    assert!(rig.hub.connected());
    assert_eq!(rig.wire.borrow().opens, 1);
    assert!(!rig.sent().contains(&daw_mode(true)), "ports must not be re-initialised");
}

#[test]
fn unplug_then_replug_reconnects_and_reinitialises() {
    let mut rig = Rig::connected(1);
    rig.wire.borrow_mut().present = false;
    rig.tick(1000);
    assert!(!rig.hub.connected());
    rig.wire.borrow_mut().present = true;
    rig.tick(1000);
    assert!(rig.hub.connected());
    assert_eq!(rig.wire.borrow().opens, 2);
    assert!(rig.sent().contains(&daw_mode(true)));
}

#[test]
fn send_failure_disconnects() {
    let mut rig = Rig::connected(1);
    rig.wire.borrow_mut().fail_sends = true;
    rig.input(&[0xBF, 5, 64]);
    rig.tick(100);
    assert!(!rig.hub.connected());
}

#[test]
fn oled_frames_keep_the_minimum_gap() {
    let mut rig = Rig::connected(1);
    rig.input(&[0xBF, 5, 10]);
    rig.tick(100);
    assert_eq!(rig.sent().iter().filter(|m| is_frame(m)).count(), 1);
    rig.input(&frame_ack());
    rig.input(&[0xBF, 5, 20]);
    rig.tick(10);
    assert_eq!(rig.sent().iter().filter(|m| is_frame(m)).count(), 1, "second frame too soon");
    rig.tick(70);
    assert_eq!(rig.sent().iter().filter(|m| is_frame(m)).count(), 2);
}

#[test]
fn dropping_the_hub_turns_daw_mode_off() {
    let rig = Rig::connected(1);
    let wire = Rc::clone(&rig.wire);
    drop(rig);
    assert_eq!(wire.borrow().sent.last(), Some(&daw_mode(false)));
}

/// Mode button in DAW mode: the device reports another surface mode (`B6 1E 02`).
const MODE_PRESS: [u8; 3] = [0xB6, 0x1E, 0x02];

#[test]
fn mode_button_opens_picker_and_again_cancels() {
    let mut rig = Rig::connected(1);
    rig.hub.set_instruments(xl_control_hub::picker::entries(&[], false));
    rig.input(&MODE_PRESS);
    rig.tick(100);
    assert!(rig.hub.picker_open());
    assert!(rig.sent().contains(&daw_mode(true)), "the hub reclaims DAW Mixer after Mode");
    rig.input(&[0xB6, 0x1E, 0x01]);
    rig.tick(100);
    assert!(rig.hub.picker_open(), "the DAW Mixer echo is not a Mode press");
    rig.input(&MODE_PRESS);
    rig.tick(100);
    assert!(!rig.hub.picker_open());
    assert_eq!(rig.hub.take_pick(), None);
}

#[test]
fn picker_selection_is_reported_and_not_sent_to_profile() {
    let mut rig = Rig::connected(1);
    rig.hub.set_instruments(xl_control_hub::picker::entries(&[], false));
    rig.input(&MODE_PRESS);
    rig.input(&[0xB0, PAGE_DOWN, 0x7F]);
    rig.input(&[0xB0, avocado_lcxl3::protocol::PLAY, 0x7F]);
    rig.tick(100);
    assert_eq!(rig.hub.profiles().page(), 0, "Page ▸ moved the picker, not the profile page");
    let generic = xl_control_hub::choice::Target::Handback(xl_control_hub::choice::Handback::Generic);
    assert_eq!(rig.hub.take_pick(), Some(generic));
    assert!(!rig.hub.picker_open());
}

#[test]
fn hand_back_releases_and_stays_off_until_resume() {
    use xl_control_hub::choice::Handback;
    let mut rig = Rig::connected(1);
    rig.hub.hand_back(Handback::Ableton);
    assert!(!rig.hub.connected());
    assert_eq!(rig.sent().last(), Some(&daw_mode(false)));
    let opens = rig.wire.borrow().opens;
    rig.tick(5000);
    rig.tick(5000);
    assert_eq!(rig.wire.borrow().opens, opens, "never reopens the port while handed back");
    rig.hub.hand_back(Handback::Ableton);
    rig.hub.resume();
    rig.tick(10);
    assert!(rig.hub.connected());
    assert_eq!(rig.hub.handed_back(), None);
}

#[test]
fn release_of_the_selecting_press_does_not_reach_the_profile() {
    use avocado_lcxl3::protocol::PLAY;
    let mut rig = Rig::connected(1);
    rig.hub.set_instruments(xl_control_hub::picker::entries(&[], false));
    rig.input(&MODE_PRESS);
    rig.input(&[0xB0, PLAY, 0x7F]);
    rig.tick(100);
    assert!(rig.hub.take_pick().is_some());
    rig.hub.take_status();
    rig.input(&[0xB0, PLAY, 0x00]);
    rig.tick(100);
    assert!(!rig.hub.take_status().iter().any(|l| l.contains("= OFF")), "the release was swallowed");
    rig.input(&[0xB0, PLAY, 0x7F]);
    rig.input(&[0xB0, PLAY, 0x00]);
    rig.tick(100);
    let status = rig.hub.take_status();
    assert!(status.iter().any(|l| l.contains("= ON")) && status.iter().any(|l| l.contains("= OFF")), "{status:?}");
}

#[test]
fn remembered_hand_back_never_opens_the_ports() {
    use xl_control_hub::choice::Handback;
    let mut rig = Rig::with_profiles(1);
    rig.hub.hand_back(Handback::Ableton);
    rig.tick(0);
    rig.tick(5000);
    assert_eq!(rig.wire.borrow().opens, 0);
    assert!(rig.sent().is_empty());
}

/// No linked instances: route changes have nothing to flush or pick.
struct NoLink;

impl xl_control_hub::runner::LinkRouting for NoLink {
    fn flush_left(&mut self, _left: usize) {}
    fn pick(&mut self, _key: &str) {}
}

/// A `--pick` written by another process while the hub runs: hand-back closes the device, `auto`
/// afterwards reopens it exactly once (the route step of the runner, with a fake transport).
#[test]
fn choice_file_change_applies_while_running() {
    use xl_control_hub::choice::{self, ChoiceWatcher, Handback, Target};
    use xl_control_hub::runner;
    let dir = std::env::temp_dir().join(format!("xlhub-choice-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut watcher = ChoiceWatcher::default();
    watcher.note(None);
    choice::save(&dir, None).expect("save");
    let mut rig = Rig::connected(1);
    let apply = |rig: &mut Rig, watcher: &mut ChoiceWatcher| {
        let mut choice = None;
        if runner::poll_choice_file(watcher, &dir, &mut choice).is_some() {
            let route = choice::resolve(choice.as_ref(), &[], None, false);
            runner::apply_route(&mut rig.hub, &route, &mut NoLink);
        }
        rig.tick(1000);
    };
    apply(&mut rig, &mut watcher);
    assert!(rig.hub.connected(), "unchanged file: nothing happens");
    choice::save(&dir, Some(&Target::Handback(Handback::Ableton))).expect("save");
    apply(&mut rig, &mut watcher);
    assert!(!rig.hub.connected());
    let opens = rig.wire.borrow().opens;
    std::fs::write(dir.join("choice.json"), "{not json").expect("write");
    apply(&mut rig, &mut watcher);
    assert!(!rig.hub.connected(), "an invalid file is ignored");
    choice::save(&dir, None).expect("save");
    apply(&mut rig, &mut watcher);
    apply(&mut rig, &mut watcher);
    assert!(rig.hub.connected());
    assert_eq!(rig.wire.borrow().opens, opens + 1);
    let _ = std::fs::remove_dir_all(&dir);
}
