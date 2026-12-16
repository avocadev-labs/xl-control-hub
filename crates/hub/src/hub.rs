//! The hub: owns the controller connection, feeds input to the profile manager, and keeps the
//! LEDs and OLED in step with the active profile, sending only what changed.

use std::time::Instant;

use avocado_display::DisplayCommand;
use avocado_hal::{ControlId, Decoded, MidiProfile};
use avocado_lcxl3::{LaunchControlXl3, led_controls};

use crate::config::PRESENCE_POLL;
use crate::leds::LedRenderer;
use crate::manager::ProfileManager;
use crate::oled::OledRenderer;
use crate::profile::Action;
use crate::transport::{MidiPort, PortProvider};

/// See the module documentation.
pub struct Hub<P: PortProvider> {
    provider: P,
    port: Option<Box<dyn MidiPort>>,
    device: LaunchControlXl3,
    led_controls: Vec<ControlId>,
    leds: LedRenderer,
    oled: OledRenderer,
    profiles: ProfileManager,
    next_presence_check: Option<Instant>,
    status: Vec<String>,
}

impl<P: PortProvider> Hub<P> {
    /// A hub that will look for the controller through `provider`.
    pub fn new(provider: P, profiles: ProfileManager) -> Self {
        Self {
            provider,
            port: None,
            device: LaunchControlXl3::default(),
            led_controls: led_controls(),
            leds: LedRenderer::default(),
            oled: OledRenderer::default(),
            profiles,
            next_presence_check: None,
            status: Vec::new(),
        }
    }

    /// True while the controller is open.
    pub fn connected(&self) -> bool {
        self.port.is_some()
    }

    /// The profile manager (active profile, page).
    pub fn profiles(&self) -> &ProfileManager {
        &self.profiles
    }

    /// Status lines since the last call.
    pub fn take_status(&mut self) -> Vec<String> {
        std::mem::take(&mut self.status)
    }

    /// Switches to profile `index` on the open connection (ports stay open).
    pub fn switch_profile(&mut self, index: usize) -> bool {
        let ok = self.profiles.switch_to(index);
        if ok {
            self.status.push(format!("profile {}", self.profiles.name()));
        }
        ok
    }

    /// One control-loop step: hot-plug check, input, then LED and OLED refresh.
    pub fn tick(&mut self, now: Instant) {
        self.check_presence(now);
        if self.port.is_none() {
            return;
        }
        self.profiles.tick(now);
        self.process_input(now);
        self.refresh_leds();
        self.refresh_oled(now);
    }

    /// Hands the controller back (LEDs off, display released, DAW mode off) and closes the ports.
    pub fn shutdown(&mut self) {
        if self.port.is_some() {
            self.send_all(self.device.shutdown());
            self.port = None;
            self.status.push("controller released".into());
        }
    }

    fn check_presence(&mut self, now: Instant) {
        if self.next_presence_check.is_some_and(|t| now < t) {
            return;
        }
        self.next_presence_check = Some(now + PRESENCE_POLL);
        match (self.port.is_some(), self.provider.present()) {
            (false, true) => self.connect(),
            (true, false) => self.disconnect("port vanished"),
            _ => {}
        }
    }

    fn connect(&mut self) {
        match self.provider.open() {
            Ok(port) => {
                self.port = Some(port);
                self.status.push(format!("controller connected, profile {}", self.profiles.name()));
                self.send_all(self.device.init());
                self.leds.reset();
                let commands = self.oled.connected();
                self.send_display(commands);
            }
            Err(e) => self.status.push(format!("open failed: {e}")),
        }
    }

    fn disconnect(&mut self, reason: &str) {
        if self.port.take().is_some() {
            self.oled.disconnected();
            self.status.push(format!("controller disconnected ({reason}); waiting"));
        }
    }

    fn process_input(&mut self, now: Instant) {
        let messages = self.port.as_mut().map(|p| p.receive()).unwrap_or_default();
        for message in messages {
            match self.device.decode(&message) {
                Decoded::Input(event) => {
                    self.oled.on_input(&event, now);
                    let actions = self.profiles.handle(&event);
                    self.apply(actions);
                }
                Decoded::FrameAck => self.oled.on_frame_ack(),
                Decoded::SurfaceReset(why) => self.reclaim(&why),
                Decoded::Info(info) => self.status.push(info),
                Decoded::Ignored | Decoded::Unknown => {}
            }
        }
    }

    fn reclaim(&mut self, why: &str) {
        self.status.push(format!("surface reset ({why}); reclaiming"));
        self.send_all(self.device.init());
        self.leds.reset();
        let commands = self.oled.surface_reset();
        self.send_display(commands);
    }

    fn apply(&mut self, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Status(line) => self.status.push(line),
            }
        }
    }

    fn refresh_leds(&mut self) {
        let changes = self.leds.diff(&self.led_controls, &self.profiles.leds());
        let messages = changes.into_iter().map(|(id, colour)| self.device.encode_led(id, colour)).collect();
        self.send_all(messages);
    }

    fn refresh_oled(&mut self, now: Instant) {
        let profiles = &self.profiles;
        let commands = self.oled.render(now, |bitmap| profiles.draw(bitmap));
        self.send_display(commands);
    }

    fn send_display(&mut self, commands: Vec<DisplayCommand>) {
        for command in commands {
            let messages = match command {
                DisplayCommand::Claim => self.device.claim_display(),
                DisplayCommand::Dismiss(control) => self.device.dismiss_native_display(control),
                DisplayCommand::Frame(bitmap) => self.device.encode_bitmap(&bitmap).into_iter().collect(),
            };
            self.send_all(messages);
        }
    }

    fn send_all(&mut self, messages: Vec<Vec<u8>>) {
        for message in messages.iter().filter(|m| !m.is_empty()) {
            let Some(port) = self.port.as_mut() else { return };
            if let Err(e) = port.send(message) {
                self.disconnect(&format!("send failed: {e}"));
                return;
            }
        }
    }
}

/// Releases the controller even when the Hub is dropped without `shutdown()` (e.g. during a panic).
impl<P: PortProvider> Drop for Hub<P> {
    fn drop(&mut self) {
        self.shutdown();
    }
}
