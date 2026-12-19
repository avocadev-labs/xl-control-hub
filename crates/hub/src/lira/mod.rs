//! `LiraProfile`: LIRA-8's VOICES and MOD pages (approved mock-up v2, DECISIONS #32). Same v1 link
//! and [`crate::prk4::LinkBridge`] as DFAM and QUASAR-23; values live in LIRA-8 and come back as
//! `changed`, a preset load as `preset` (the Hub lists again). Layout in [`mapping`]. LIRA-8's link has
//! no preset prev/next request yet, so Track ◂ ▸ only say so; voice triggers, FUNC A/B, RECORD and
//! PLAY are later plan steps (L3-L6) and stay dark with an OLED note.

pub mod mapping;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use avocado_display::canvas::{Canvas, Ink};
use avocado_hal::{Bitmap, ControlId, InputEvent, Nav, Rgb};
use serde_json::Value;

use crate::config::{KNOB_LED_FLOOR, OLED_OVERLAY_HOLD, PAGE_BANNER_HOLD};
use crate::dfam::Param;
use crate::prk4::SharedBridge;
use crate::prk4::gfx;
use crate::prk4::mapping::{ENCODER_STEP, Takeover, step};
use crate::prk4::screen::{Gauge, Screen};
use crate::profile::{Action, Profile};
use mapping::{Control, PAGES};

/// Faders.
const FADERS: usize = 8;
/// OLED note for Track ◂ ▸ until LIRA-8's link can step presets.
pub const PRESET_NOTE: &str = "PRESETS: NEEDS LIRA-8 UPDATE";
/// OLED note for controls of later plan steps.
pub const LATER_NOTE: &str = "COMING IN A LATER UPDATE";
/// Off-position brightness of a switch LED (mock-up: dim pink).
const SWITCH_DIM: f32 = 0.25;

/// See the module documentation.
pub struct LiraProfile {
    bridge: SharedBridge,
    params: HashMap<String, Param>,
    preset: String,
    page: usize,
    faders: [Takeover; FADERS],
    overlay: Option<(Screen, Instant)>,
    banner_until: Option<Instant>,
    now: Option<Instant>,
}

impl LiraProfile {
    /// A profile that talks to LIRA-8 through `bridge`.
    pub fn new(bridge: SharedBridge) -> Self {
        Self {
            bridge,
            params: HashMap::new(),
            preset: String::new(),
            page: 0,
            faders: [Takeover::default(); FADERS],
            overlay: None,
            banner_until: None,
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
            Some("preset") => {
                frame["name"].as_str().unwrap_or_default().clone_into(&mut self.preset);
                // Every value may have moved: read them all again, faders wait to be caught.
                self.bridge.borrow_mut().queue_relist();
                self.faders.iter_mut().for_each(Takeover::reset);
            }
            _ => {}
        }
    }

    fn report(&mut self, frame: &Value, text: Option<&str>) {
        let (Some(id), Some(value)) = (frame["id"].as_str(), frame["value"].as_f64()) else { return };
        let Some(param) = self.params.get_mut(id) else { return };
        param.value = value;
        param.text = text.map(str::to_owned);
        let fader =
            (0..8u8).find(|c| mapping::control(self.page, ControlId::Fader(*c)).is_some_and(|k| k.ids[0] == id));
        if let Some(col) = fader {
            self.faders[usize::from(col)].param_moved(value);
        }
    }

    fn value(&self, control: &Control) -> Option<f64> {
        self.params.get(control.ids[0]).map(|p| p.value)
    }

    /// Sets every param of `control` here and in LIRA-8 (its echo `changed` brings the text back).
    fn set(&mut self, control: &Control, value: f64) {
        for id in control.ids {
            let Some(param) = self.params.get_mut(*id) else { continue };
            param.value = value.clamp(0.0, 1.0);
            param.text = None;
            self.bridge.borrow_mut().queue_set(id, param.value);
        }
    }

    /// The touched or moved control on the OLED: label, value, bar.
    fn show(&mut self, control: &Control) {
        let Some(param) = self.params.get(control.ids[0]) else { return };
        #[allow(clippy::cast_possible_truncation)]
        let gauge = param.positions.is_none().then_some(Gauge::Bar(param.value as f32));
        let screen = Screen::Control {
            title: "LIRA-8".into(),
            param: control.label.into(),
            value: param.shown(),
            hint: None,
            gauge,
        };
        self.say(screen);
    }

    fn say(&mut self, screen: Screen) {
        self.overlay = self.now.map(|now| (screen, now + OLED_OVERLAY_HOLD));
    }

    fn on_press(&mut self, control: ControlId) {
        match control {
            ControlId::Nav(Nav::TrackPrev | Nav::TrackNext) => self.say(Screen::Message(PRESET_NOTE.into())),
            ControlId::Nav(Nav::FunctionA | Nav::FunctionB | Nav::Record | Nav::Play) => {
                self.say(Screen::Message(LATER_NOTE.into()));
            }
            id if mapping::is_voice_button(id) => self.say(Screen::Message(LATER_NOTE.into())),
            id => {
                let Some(switch) = mapping::control(self.page, id) else { return };
                let Some(positions) = self.params.get(switch.ids[0]).and_then(|p| p.positions) else { return };
                let Some(value) = self.value(&switch) else { return };
                // Next position, wrapping (a toggle flips).
                self.set(&switch, step(value, positions - 1, 1));
                self.show(&switch);
            }
        }
    }

    fn on_fader(&mut self, col: u8, pos: f64) {
        let Some(control) = mapping::control(self.page, ControlId::Fader(col)) else { return };
        let Some(target) = self.value(&control) else { return };
        if self.faders[usize::from(col)].feed(pos, target) {
            self.set(&control, pos);
        }
        self.show(&control);
    }

    /// What the OLED shows now, as text lines (tests); [`Profile::draw`] draws the same picture.
    pub fn screen(&self, page: usize) -> Screen {
        if let Some((screen, _)) = &self.overlay {
            return screen.clone();
        }
        if self.banner() {
            return Screen::Message(format!("PAGE {}/{}", page + 1, PAGES.len()));
        }
        Screen::Message(format!("LIRA-8 ORIG {} {}", PAGES[page], self.info()))
    }

    fn banner(&self) -> bool {
        self.overlay.is_none() && self.banner_until.zip(self.now).is_some_and(|(until, now)| now < until)
    }

    fn info(&self) -> &str {
        if self.params.is_empty() { "NOT CONNECTED" } else { &self.preset }
    }

    fn led(&self, page: usize, id: ControlId) -> Option<Rgb> {
        let control = mapping::control(page, id)?;
        let param = self.params.get(control.ids[0])?;
        let colour = mapping::colour(control.group);
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let level = match (id, param.positions, param.position()) {
            (ControlId::Button { .. }, Some(n), Some(at)) => {
                SWITCH_DIM + (1.0 - SWITCH_DIM) * at as f32 / (n - 1) as f32
            }
            (ControlId::Button { .. }, ..) => return None,
            _ => (KNOB_LED_FLOOR + (1.0 - KNOB_LED_FLOOR) * param.value) as f32,
        };
        Some(colour.scaled(level))
    }
}

impl Profile for LiraProfile {
    fn name(&self) -> &str {
        "LIRA-8"
    }

    fn pages(&self) -> &[&'static str] {
        &PAGES
    }

    fn enter(&mut self, page: usize) {
        self.page = page;
        self.faders.iter_mut().for_each(Takeover::reset);
        self.overlay = None;
        self.banner_until = self.now.map(|now| now + PAGE_BANNER_HOLD);
    }

    fn leave(&mut self) {}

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
            InputEvent::Relative { id, delta } => {
                if let Some(control) = mapping::control(page, id).filter(|_| matches!(id, ControlId::Encoder { .. })) {
                    let value = self.value(&control).unwrap_or_default();
                    self.set(&control, value + f64::from(delta) * ENCODER_STEP);
                    self.show(&control);
                }
            }
            InputEvent::Absolute { id: ControlId::Fader(col), value, .. } => self.on_fader(col, f64::from(value)),
            InputEvent::Touched { id, on: true } => {
                if let Some(control) = mapping::control(page, id) {
                    self.show(&control);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn leds(&self, page: usize) -> Vec<(ControlId, Rgb)> {
        let encoders = (0..3).flat_map(|row| (0..8).map(move |col| ControlId::Encoder { row, col }));
        let buttons = (0..8).map(|col| ControlId::Button { row: 1, col });
        encoders.chain(buttons).filter_map(|c| self.led(page, c).map(|rgb| (c, rgb))).collect()
    }

    fn draw(&self, page: usize, bitmap: &mut Bitmap, graphics: bool) {
        let mut canvas = Canvas::new(bitmap);
        match self.screen(page) {
            _ if self.banner() && graphics => {
                canvas.text_centered(18, &format!("PAGE {}/{}", page + 1, PAGES.len()), 2, Ink::On);
                gfx::page_indicator(&mut canvas, 42, PAGES.len(), page);
            }
            _ if self.overlay.is_none() && graphics => {
                canvas.text(0, 0, "LIRA-8", 1, Ink::On);
                canvas.text(104, 0, "ORIG", 1, Ink::On);
                canvas.text_centered(18, PAGES[page], 2, Ink::On);
                canvas.text_centered(48, self.info(), 1, Ink::On);
            }
            screen => screen.draw(&mut canvas, graphics),
        }
    }
}
