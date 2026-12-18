//! The hub: owns the controller connection, feeds input to the profile manager, and keeps the
//! LEDs and OLED in step with the active profile, sending only what changed. The Mode button opens
//! the instrument picker over the profile; a hand-back (Ableton Live, Generic MIDI) releases the
//! controller and keeps the hub off its ports until [`Hub::resume`].

use std::time::Instant;

use avocado_display::DisplayCommand;
use avocado_hal::{ControlId, Decoded, InputEvent, MidiProfile};
use avocado_lcxl3::protocol::{SURFACE_DAW_MIXER, feature};
use avocado_lcxl3::{LaunchControlXl3, led_controls};

use crate::choice::{Handback, Target};
use crate::config::PRESENCE_POLL;
use crate::leds::LedRenderer;
use crate::manager::ProfileManager;
use crate::oled::OledRenderer;
use crate::picker::{Entry, Outcome, Picker};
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
    picker: Picker,
    current: Option<Target>,
    picked: Option<Target>,
    handed_back: Option<Handback>,
    /// The control whose press selected in the picker: its release is swallowed too, so the
    /// profile never sees an unmatched `Released`.
    swallow_release: Option<ControlId>,
}

/// True for the device's surface-mode report that the Mode button causes: channel 7 CC 30 with any
/// mode other than DAW Mixer (`B6 1E vv`, PRG p9-10/p17; AvocadoDrums LCXL3_PROTOCOL.md §2). In DAW
/// mode the Mode button sends no control CC of its own, only this report.
fn is_mode_press(message: &[u8]) -> bool {
    matches!(message, [0xB6, cc, value] if *cc == feature::MODE && *value != SURFACE_DAW_MIXER)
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
            picker: Picker::default(),
            current: None,
            picked: None,
            handed_back: None,
            swallow_release: None,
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
        self.switch_profile_with(index, |_| {})
    }

    /// Like [`Self::switch_profile`], calling `between` with the old profile's index after it left
    /// and before the new one enters.
    pub fn switch_profile_with(&mut self, index: usize, between: impl FnOnce(usize)) -> bool {
        let ok = self.profiles.switch_to_with(index, between);
        if ok {
            self.status.push(format!("profile {}", self.profiles.name()));
        }
        ok
    }

    /// The instruments the picker lists, refreshed as they come and go.
    pub fn set_instruments(&mut self, entries: Vec<Entry>) {
        self.picker.set_entries(entries);
    }

    /// The running instrument, where the picker opens its cursor.
    pub fn set_current(&mut self, current: Option<Target>) {
        self.current = current;
    }

    /// True while the picker is on the OLED.
    pub fn picker_open(&self) -> bool {
        self.picker.is_open()
    }

    /// The instrument the user selected in the picker since the last call.
    pub fn take_pick(&mut self) -> Option<Target> {
        self.picked.take()
    }

    /// Whether the OLED draws graphics (false after the text-only fallback, H17).
    pub fn oled_graphics(&self) -> bool {
        self.oled.graphics()
    }

    /// Who the controller is handed back to, if it is.
    pub fn handed_back(&self) -> Option<Handback> {
        self.handed_back
    }

    /// Releases the controller (as on exit) and stays off its ports, so Ableton Live or another app
    /// can own them (docs/DECISIONS.md #9). The hub keeps `hub.lock`, so AVOCADO DRUMS stays off too.
    pub fn hand_back(&mut self, kind: Handback) {
        if self.handed_back == Some(kind) {
            return;
        }
        self.picker.cancel();
        self.shutdown();
        self.oled.disconnected();
        self.handed_back = Some(kind);
        self.status.push(format!("controller handed back: {}", kind.name()));
    }

    /// Ends a hand-back: the next presence check opens the controller again.
    pub fn resume(&mut self) {
        if self.handed_back.take().is_some() {
            self.next_presence_check = None;
            self.status.push("taking the controller back".into());
        }
    }

    /// One control-loop step: hot-plug check, input, then LED and OLED refresh.
    pub fn tick(&mut self, now: Instant) {
        self.check_presence(now);
        if self.port.is_none() {
            return;
        }
        self.profiles.tick(now);
        self.picker.tick(now);
        self.process_input(now);
        self.refresh_leds();
        self.refresh_oled(now);
    }

    /// Leaves the active profile before quitting (PRK-4: macros and our offsets back to neutral).
    pub fn leave_profile(&mut self) {
        self.profiles.leave_active();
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
        if self.handed_back.is_some() {
            return;
        }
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
                    if self.picker.is_open() {
                        if let Outcome::Selected(target) = self.picker.handle(&event, now) {
                            self.status.push(format!("picked {target:?}"));
                            self.picked = Some(target);
                            if let InputEvent::Pressed(id) = event {
                                self.swallow_release = Some(id);
                            }
                        }
                    } else if matches!(event, InputEvent::Released(id) if self.swallow_release == Some(id)) {
                        self.swallow_release = None;
                    } else {
                        let actions = self.profiles.handle(&event);
                        self.apply(actions);
                    }
                }
                Decoded::FrameAck => self.oled.on_frame_ack(),
                Decoded::SurfaceReset(why) => self.reclaim(&why),
                Decoded::Info(info) => self.status.push(info),
                Decoded::Ignored | Decoded::Unknown => {}
            }
            if is_mode_press(&message) {
                self.toggle_picker(now);
            }
        }
    }

    fn toggle_picker(&mut self, now: Instant) {
        if self.picker.is_open() {
            self.picker.cancel();
        } else {
            self.picker.open(self.current.as_ref(), now);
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
        let wanted = if self.picker.is_open() { self.picker.leds() } else { self.profiles.leds() };
        let changes = self.leds.diff(&self.led_controls, &wanted);
        let messages = changes.into_iter().map(|(id, colour)| self.device.encode_led(id, colour)).collect();
        self.send_all(messages);
    }

    fn refresh_oled(&mut self, now: Instant) {
        let (profiles, picker) = (&self.profiles, &self.picker);
        let commands = self.oled.render(now, |bitmap, graphics| {
            if picker.is_open() {
                picker.draw(bitmap);
            } else {
                profiles.draw(bitmap, graphics);
            }
        });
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
