//! AVOCADO DRUMS profile against a fake link server on localhost: snapshot to device output, input
//! to `Input` frames, Page buttons passed through, reconnect after a restart, and the hub lock.

use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::rc::Rc;
use std::time::{Duration, Instant};

use avocado_hal::{Bitmap, ControlId, InputEvent, MidiProfile, Nav, Rgb};
use avocado_lcxl3::{LaunchControlXl3, led_controls};
use avocado_link::{Decoder, LED_COUNT, PROTOCOL_VERSION, ToEditor, ToInstrument, encode_editor, pack_frame};
use xl_control_hub::drums::{DrumsLink, DrumsProfile, SharedDrums};
use xl_control_hub::lock::HubLock;
use xl_control_hub::{Hub, MidiPort, PortProvider, Profile, ProfileManager};

fn server() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    (listener, address)
}

/// A frame with a diagonal, so any bit reordering shows.
fn test_frame() -> Bitmap {
    let mut b = Bitmap::new(128, 64);
    for i in 0..64 {
        b.set(i * 2, i, true);
    }
    b
}

fn test_leds() -> Vec<Rgb> {
    (0..LED_COUNT).map(|i| if i % 3 == 0 { Rgb::RED } else { Rgb::OFF }).collect()
}

/// Accepts one client and sends the snapshot AVOCADO DRUMS sends on connect.
fn accept_with_snapshot(listener: &TcpListener) -> TcpStream {
    let (mut stream, _) = listener.accept().expect("accept");
    for message in [
        ToEditor::Hello { version: PROTOCOL_VERSION },
        ToEditor::Frame(pack_frame(&test_frame())),
        ToEditor::Leds(test_leds()),
        ToEditor::Surface(Box::default()),
    ] {
        stream.write_all(&encode_editor(&message)).expect("write");
    }
    stream
}

/// Polls until `done` or a second passes.
fn poll_until(link: &SharedDrums, done: impl Fn(&DrumsLink) -> bool) {
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until && !done(&link.borrow()) {
        link.borrow_mut().poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(done(&link.borrow()), "condition not reached");
}

fn linked(address: SocketAddr) -> SharedDrums {
    Rc::new(RefCell::new(DrumsLink::new(address)))
}

fn read_inputs(stream: &mut TcpStream, count: usize) -> Vec<ToInstrument> {
    stream.set_read_timeout(Some(Duration::from_secs(1))).expect("timeout");
    let mut decoder = Decoder::default();
    let mut out = Vec::new();
    let mut buffer = [0u8; 256];
    while out.len() < count {
        let n = stream.read(&mut buffer).expect("read");
        assert!(n > 0, "link closed");
        decoder.push(&buffer[..n]);
        while let Some(m) = decoder.next_for_instrument() {
            out.push(m.expect("valid message"));
        }
    }
    out
}

#[test]
fn snapshot_reaches_the_profile_unchanged() {
    let (listener, address) = server();
    let link = linked(address);
    link.borrow_mut().poll(Instant::now());
    let _stream = accept_with_snapshot(&listener);
    poll_until(&link, |l| l.connected() && l.leds().len() == LED_COUNT);
    let profile = DrumsProfile::new(Rc::clone(&link));
    let mut bitmap = Bitmap::new(128, 64);
    profile.draw(0, &mut bitmap);
    assert!(bitmap == test_frame(), "frame must arrive bit for bit");
    let expected: Vec<(ControlId, Rgb)> = led_controls().into_iter().zip(test_leds()).collect();
    assert_eq!(profile.leds(0), expected);
}

#[test]
fn every_control_goes_out_as_input_including_page_buttons() {
    let (listener, address) = server();
    let link = linked(address);
    link.borrow_mut().poll(Instant::now());
    let mut stream = accept_with_snapshot(&listener);
    poll_until(&link, DrumsLink::connected);
    let Some(mut manager) = ProfileManager::new(vec![Box::new(DrumsProfile::new(Rc::clone(&link)))]) else {
        unreachable!("one profile");
    };
    let events = [
        InputEvent::Pressed(ControlId::Nav(Nav::PageDown)),
        InputEvent::Released(ControlId::Nav(Nav::PageDown)),
        InputEvent::Pressed(ControlId::Nav(Nav::Shift)),
        InputEvent::Absolute { id: ControlId::Fader(3), value: 0.5, raw: 64 },
        InputEvent::Relative { id: ControlId::Encoder { row: 1, col: 2 }, delta: -3 },
    ];
    for event in &events {
        assert!(manager.handle(event).is_empty());
    }
    assert_eq!(manager.page(), 0, "Page buttons belong to AVOCADO DRUMS, not the page engine");
    let sent = read_inputs(&mut stream, events.len());
    assert_eq!(sent[..3], events[..3].iter().copied().map(ToInstrument::Input).collect::<Vec<_>>());
    // The wire carries a fader's value as 16 bits (raw is not sent; AVOCADO DRUMS reads only value).
    assert!(matches!(sent[3], ToInstrument::Input(InputEvent::Absolute { id: ControlId::Fader(3), value, .. })
        if (value - 0.5).abs() < 1e-3));
    assert_eq!(sent[4], ToInstrument::Input(events[4]));
}

#[test]
fn reconnects_after_avocado_drums_restarts() {
    let (listener, address) = server();
    let link = linked(address);
    link.borrow_mut().poll(Instant::now());
    let stream = accept_with_snapshot(&listener);
    poll_until(&link, DrumsLink::connected);
    drop(stream);
    poll_until(&link, |l| !l.connected());
    assert!(link.borrow().frame().is_none() && link.borrow().leds().is_empty(), "stale picture dropped");
    // The retry is time-paced: pretend the retry interval has passed.
    link.borrow_mut().poll(Instant::now() + Duration::from_secs(5));
    let _again = accept_with_snapshot(&listener);
    poll_until(&link, |l| l.connected() && l.frame().is_some());
}

#[derive(Default)]
struct Sent(Vec<Vec<u8>>);
struct Provider(Rc<RefCell<Sent>>);
struct Port(Rc<RefCell<Sent>>);

impl PortProvider for Provider {
    fn present(&mut self) -> bool {
        true
    }
    fn open(&mut self) -> Result<Box<dyn MidiPort>, String> {
        Ok(Box::new(Port(Rc::clone(&self.0))))
    }
}

impl MidiPort for Port {
    fn send(&mut self, message: &[u8]) -> Result<(), String> {
        self.0.borrow_mut().0.push(message.to_vec());
        Ok(())
    }
    fn receive(&mut self) -> Vec<Vec<u8>> {
        Vec::new()
    }
}

#[test]
fn hub_sends_the_drums_frame_and_leds_to_the_device() {
    let (listener, address) = server();
    let link = linked(address);
    link.borrow_mut().poll(Instant::now());
    let _stream = accept_with_snapshot(&listener);
    poll_until(&link, |l| l.frame().is_some() && !l.leds().is_empty());
    let Some(manager) = ProfileManager::new(vec![Box::new(DrumsProfile::new(Rc::clone(&link)))]) else {
        unreachable!("one profile");
    };
    let wire = Rc::new(RefCell::new(Sent::default()));
    let mut hub = Hub::new(Provider(Rc::clone(&wire)), manager);
    hub.tick(Instant::now());
    let device = LaunchControlXl3::default();
    let sent = &wire.borrow().0;
    let frame = device.encode_bitmap(&test_frame()).expect("frame message");
    assert!(sent.contains(&frame), "the device gets AVOCADO DRUMS' frame unchanged");
    let red = device.encode_led(led_controls()[0], Rgb::RED);
    assert!(sent.contains(&red), "the device gets AVOCADO DRUMS' LEDs");
}

#[test]
fn hub_lock_is_exclusive_and_released_on_drop() {
    let dir = std::env::temp_dir().join(format!("xlhub-lock-{}", std::process::id()));
    let held = HubLock::acquire(&dir).expect("first hub");
    assert!(HubLock::acquire(&dir).is_err(), "a second hub must not start");
    drop(held);
    assert!(HubLock::acquire(&dir).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}
