//! `QuasarProfile`: QUASAR-23's MIX, BD, BASS, SD, HHT and MOD pages (approved mock-up
//! `docs/mockups/quasar-profile.html`, DECISIONS #30). Same v1 link and [`crate::prk4::LinkBridge`] as
//! DFAM; values live in QUASAR and come back as `changed`. Layout in [`mapping`]. QUASAR serves no
//! status, playhead or preset, so the home line only says the page.

pub mod mapping;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use avocado_display::canvas::Canvas;
use avocado_hal::{Bitmap, ControlId, InputEvent, Rgb};
use serde_json::{Value, json};

use crate::config::{KNOB_LED_FLOOR, OLED_OVERLAY_HOLD};
use crate::dfam::Param;
use crate::prk4::SharedBridge;
use crate::prk4::mapping::{ENCODER_STEP, Takeover, step};
use crate::prk4::screen::{Gauge, Screen};
use crate::profile::{Action, Profile};
use mapping::{Button, MUTE, PAGES, PLAY, VOICES};

/// SHIFT turns an encoder this many times finer.
const FINE: f64 = 8.0;
/// Faders.
const FADERS: usize = 8;

/// See the module documentation.
pub struct QuasarProfile {
    bridge: SharedBridge,
    params: HashMap<String, Param>,
    page: usize,
    shift: bool,
    faders: [Takeover; FADERS],
    overlay: Option<(Screen, Instant)>,
    now: Option<Instant>,
}

impl QuasarProfile {
    /// A profile that talks to QUASAR-23 through `bridge`.
    pub fn new(bridge: SharedBridge) -> Self {
        Self {
            bridge,
            params: HashMap::new(),
            page: 0,
            shift: false,
            faders: [Takeover::default(); FADERS],
            overlay: None,
            now: None,
        }
    }

    fn apply_frame(&mut self, frame: &Value) {
        match frame["type"].as_str() {
            Some("params") => {
                let list = frame["params"].as_array().map(Vec::as_slice).unwrap_or_default();
                self.params = list.iter().filter_map(Param::from_list).collect();
            }
            Some("value") => self.report(frame, frame["text"].as_str()),
            Some("changed") => {
                self.report(frame, None);
                frame["id"].as_str().into_iter().for_each(|id| self.bridge.borrow_mut().queue_get(id));
            }
            _ => {}
        }
    }

    fn report(&mut self, frame: &Value, text: Option<&str>) {
        let (Some(id), Some(value)) = (frame["id"].as_str(), frame["value"].as_f64()) else { return };
        let Some(param) = self.params.get_mut(id) else { return };
        param.value = value;
        param.text = text.map(str::to_owned);
        if let Some(col) = (0..8u8).find(|c| mapping::param(self.page, ControlId::Fader(*c)).as_deref() == Some(id)) {
            self.faders[usize::from(col)].param_moved(value);
        }
    }

    /// Sets `id` here and in QUASAR (its `changed` + `value` bring the display text back).
    fn set(&mut self, id: &str, value: f64) {
        let Some(param) = self.params.get_mut(id) else { return };
        param.value = value.clamp(0.0, 1.0);
        param.text = None;
        self.bridge.borrow_mut().queue_set(id, param.value);
    }

    fn turn(&mut self, id: &str, delta: i16) {
        let Some(value) = self.params.get(id).map(|p| p.value) else { return };
        self.set(id, value + f64::from(delta) * ENCODER_STEP / if self.shift { FINE } else { 1.0 });
        self.show(id);
    }

    /// The touched or moved control on the OLED: name, value, bar.
    fn show(&mut self, id: &str) {
        let Some(param) = self.params.get(id) else { return };
        #[allow(clippy::cast_possible_truncation)]
        let gauge = param.positions.is_none().then_some(Gauge::Bar(param.value as f32));
        let title = "QUASAR-23".into();
        self.say(Screen::Control { title, param: param.name.clone(), value: param.shown(), hint: None, gauge });
    }

    fn say(&mut self, screen: Screen) {
        self.overlay = self.now.map(|now| (screen, now + OLED_OVERLAY_HOLD));
    }

    fn on_press(&mut self, control: ControlId) {
        match mapping::button(self.page, control) {
            Some(Button::Shift) => self.shift = true,
            Some(Button::Trig(voice)) => {
                self.bridge.borrow_mut().queue_request(json!({"type": "trig", "voice": voice + 1, "velocity": 1.0}));
            }
            Some(Button::Cycle(id)) => self.cycle(id),
            Some(Button::Mute(id)) => {
                let muted = self.position(id) == Some(MUTE);
                self.select(id, if muted { PLAY } else { MUTE });
            }
            Some(Button::Select(id, position)) => self.select(id, position),
            None => {}
        }
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.params.get(id).and_then(Param::position)
    }

    /// Next switch position (SHIFT: previous), wrapping.
    fn cycle(&mut self, id: &str) {
        let Some(positions) = self.params.get(id).and_then(|p| p.positions) else { return };
        let Some(value) = self.params.get(id).map(|p| p.value) else { return };
        self.set(id, step(value, positions - 1, if self.shift { -1 } else { 1 }));
        self.show(id);
    }

    fn select(&mut self, id: &str, position: usize) {
        let Some(positions) = self.params.get(id).and_then(|p| p.positions) else { return };
        #[allow(clippy::cast_precision_loss)]
        self.set(id, position.min(positions - 1) as f64 / (positions - 1) as f64);
        self.show(id);
    }

    fn on_fader(&mut self, col: u8, pos: f64) {
        let Some(id) = mapping::param(self.page, ControlId::Fader(col)) else { return };
        let Some(target) = self.params.get(&id).map(|p| p.value) else { return };
        if self.faders[usize::from(col)].feed(pos, target) {
            self.set(&id, pos);
        }
        self.show(&id);
    }

    /// What the OLED shows now (text lines for tests, and the picture).
    pub fn screen(&self, page: usize) -> Screen {
        if let Some((screen, _)) = &self.overlay {
            return screen.clone();
        }
        if self.params.is_empty() {
            return Screen::Message("QUASAR-23 NOT CONNECTED".into());
        }
        Screen::Message(format!("QUASAR-23 > {} ({}/{})", PAGES[page], page + 1, PAGES.len()))
    }

    fn led(&self, control: ControlId) -> Option<Rgb> {
        if let Some(id) = mapping::param(self.page, control) {
            #[allow(clippy::cast_possible_truncation)]
            let level = (KNOB_LED_FLOOR + (1.0 - KNOB_LED_FLOOR) * self.params.get(&id)?.value) as f32;
            return Some(mapping::colour(&id).scaled(level));
        }
        match mapping::button(self.page, control)? {
            Button::Trig(voice) => Some(mapping::colour(VOICES[voice])),
            Button::Shift if self.shift => Some(Rgb::WHITE),
            Button::Shift => Some(mapping::colour("").scaled(0.3)),
            Button::Mute(id) => Some(mapping::colour(id).scaled(if self.position(id)? == MUTE { 0.15 } else { 1.0 })),
            Button::Select(id, position) => {
                Some(mapping::colour(id).scaled(if self.position(id)? == position { 1.0 } else { 0.15 }))
            }
            Button::Cycle(id) => Some(mapping::colour(id).scaled([0.6, 0.2, 1.0][self.position(id)?.min(2)])),
        }
    }
}

impl Profile for QuasarProfile {
    fn name(&self) -> &str {
        "QUASAR-23"
    }

    fn pages(&self) -> &[&'static str] {
        &PAGES
    }

    fn enter(&mut self, page: usize) {
        self.page = page;
        self.faders.iter_mut().for_each(Takeover::reset);
        self.overlay = None;
    }

    fn leave(&mut self) {
        self.shift = false;
    }

    fn tick(&mut self, now: Instant) {
        self.now = Some(now);
        if self.bridge.borrow_mut().take_reconnected() {
            // A new connection: forget what the old one reported.
            *self = Self::new(Rc::clone(&self.bridge));
            self.now = Some(now);
        }
        let frames = self.bridge.borrow_mut().take_incoming();
        frames.iter().for_each(|f| self.apply_frame(f));
        if self.overlay.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.overlay = None;
        }
    }

    fn handle(&mut self, page: usize, event: &InputEvent) -> Vec<Action> {
        self.page = page;
        if self.params.is_empty() {
            return Vec::new();
        }
        match *event {
            InputEvent::Pressed(control) => self.on_press(control),
            InputEvent::Released(control) if mapping::button(page, control) == Some(Button::Shift) => {
                self.shift = false;
            }
            InputEvent::Relative { id, delta } => {
                if let Some(param) = mapping::param(page, id) {
                    self.turn(&param, delta);
                }
            }
            InputEvent::Absolute { id: ControlId::Fader(col), value, .. } => self.on_fader(col, f64::from(value)),
            InputEvent::Touched { id, on: true } => {
                if let Some(param) = mapping::param(page, id) {
                    self.show(&param);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn leds(&self, _page: usize) -> Vec<(ControlId, Rgb)> {
        let encoders = (0..3).flat_map(|row| (0..8).map(move |col| ControlId::Encoder { row, col }));
        let buttons = (0..2).flat_map(|row| (0..8).map(move |col| ControlId::Button { row, col }));
        encoders.chain(buttons).filter_map(|c| self.led(c).map(|rgb| (c, rgb))).collect()
    }

    fn draw(&self, page: usize, bitmap: &mut Bitmap, graphics: bool) {
        self.screen(page).draw(&mut Canvas::new(bitmap), graphics);
    }
}
