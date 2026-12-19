//! `DfamProfile`: DFAM Companion's PANEL and STEPS pages (docs/MIDI_CHART.md, DECISIONS #28).
//! Values live in the Companion and come back over the link (same v1 link and [`crate::prk4::LinkBridge`] as
//! PRK-4); layout in [`mapping`]. The Companion's link has no transport, trigger, step or pitch-row
//! requests yet, so those controls only say so on the OLED.

pub mod mapping;

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use avocado_display::canvas::{Canvas, Ink};
use avocado_hal::{Bitmap, ControlId, InputEvent, Nav, Rgb};
use serde_json::Value;

use crate::config::{KNOB_LED_FLOOR, OLED_OVERLAY_HOLD, PAGE_BANNER_HOLD};
use crate::prk4::SharedBridge;
use crate::prk4::gfx;
use crate::prk4::mapping::{ENCODER_STEP, Takeover, step};
use crate::prk4::screen::{Gauge, Screen};
use crate::profile::{Action, Profile};
use mapping::{Button, PAGES, STEP_COUNT, step_of, step_param};

/// SHIFT turns an encoder this many times finer.
const FINE: f64 = 8.0;

/// One DFAM Companion control as the link reports it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Param {
    pub(crate) name: String,
    pub(crate) value: f64,
    pub(crate) text: Option<String>,
    /// Switch positions (the Companion sends the choice count), `None` for knobs.
    pub(crate) positions: Option<usize>,
}

impl Param {
    pub(crate) fn from_list(entry: &Value) -> Option<(String, Self)> {
        let id = entry["id"].as_str()?.to_owned();
        let name = entry["name"].as_str().unwrap_or(&id).to_owned();
        let text = entry["text"].as_str().map(str::to_owned);
        let positions = entry["steps"].as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| *n > 1);
        Some((id, Self { name, value: entry["value"].as_f64()?, text, positions }))
    }

    pub(crate) fn shown(&self) -> String {
        #[allow(clippy::cast_possible_truncation)]
        let percent = || format!("{}%", (self.value * 100.0).round() as i32);
        self.text.clone().unwrap_or_else(percent)
    }

    /// Switch position (0-based), `None` for knobs.
    pub(crate) fn position(&self) -> Option<usize> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
        self.positions.map(|n| (self.value.clamp(0.0, 1.0) * (n - 1) as f64).round() as usize)
    }
}

/// See the module documentation.
pub struct DfamProfile {
    bridge: SharedBridge,
    params: HashMap<String, Param>,
    playing: bool,
    hand_set: bool,
    playhead: Option<usize>,
    page: usize,
    shift: bool,
    /// CONTROL ALL held, with the pitch/velocity values when it was pressed (SHIFT+Mute restores).
    all: bool,
    snapshot: Vec<(String, f64)>,
    held: Vec<usize>,
    faders: [Takeover; STEP_COUNT],
    overlay: Option<(Screen, Instant)>,
    banner_until: Option<Instant>,
    now: Option<Instant>,
}

impl DfamProfile {
    /// A profile that talks to DFAM Companion through `bridge`.
    pub fn new(bridge: SharedBridge) -> Self {
        Self {
            bridge,
            params: HashMap::new(),
            playing: false,
            hand_set: false,
            playhead: None,
            page: 0,
            shift: false,
            all: false,
            snapshot: Vec::new(),
            held: Vec::new(),
            faders: [Takeover::default(); STEP_COUNT],
            overlay: None,
            banner_until: None,
            now: None,
        }
    }

    /// The playing step (0-based), `None` while stopped.
    pub fn playhead(&self) -> Option<usize> {
        self.playhead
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
            Some("status") => {
                self.playing = frame["playing"].as_bool().unwrap_or(false);
                self.hand_set = frame["hand_set"].as_bool().unwrap_or(false);
            }
            // DFAM's form: one entry, 0..7 or -1 stopped (LINK_PROTOCOL.md).
            Some("playhead") => {
                let pos = frame["pos"].get(0).and_then(Value::as_i64);
                self.playhead = pos.and_then(|p| usize::try_from(p).ok()).filter(|p| *p < STEP_COUNT);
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

    fn value(&self, id: &str) -> Option<f64> {
        self.params.get(id).map(|p| p.value)
    }

    /// Sets `id` here and in the Companion (its `changed` + `value` bring the display text back).
    fn set(&mut self, id: &str, value: f64) {
        let Some(param) = self.params.get_mut(id) else { return };
        param.value = value.clamp(0.0, 1.0);
        param.text = None;
        self.bridge.borrow_mut().queue_set(id, param.value);
    }

    fn turn(&mut self, id: &str, delta: i16) {
        let amount = f64::from(delta) * ENCODER_STEP / if self.shift { FINE } else { 1.0 };
        let targets: Vec<String> = match step_of(id) {
            Some((row, _)) if self.all => (0..STEP_COUNT).map(|s| step_param(row, s)).collect(),
            Some((row, _)) if !self.held.is_empty() => self.held.iter().map(|s| step_param(row, *s)).collect(),
            _ => vec![id.to_owned()],
        };
        for target in &targets {
            if let Some(value) = self.value(target) {
                self.set(target, value + amount);
            }
        }
        match (step_of(id), targets.len()) {
            (Some((row, _)), n) if n > 1 => {
                let line = if self.all { format!("ALL {}S", row.to_uppercase()) } else { self.held_title(row) };
                self.say(Screen::Message(line));
            }
            _ => self.show(id),
        }
    }

    fn held_title(&self, row: &str) -> String {
        let steps: Vec<String> = self.held.iter().map(|s| (s + 1).to_string()).collect();
        format!("{} {}", row.to_uppercase(), steps.join(","))
    }

    /// The touched or moved control on the OLED: name, value, bar, and EXTERNAL's hand-set marker.
    fn show(&mut self, id: &str) {
        let Some(param) = self.params.get(id) else { return };
        let title = if self.hand_set && mapping::hand_set(id) { "EXT: SET BY HAND" } else { "DFAM" };
        #[allow(clippy::cast_possible_truncation)]
        let gauge = param.positions.is_none().then_some(Gauge::Bar(param.value as f32));
        let screen =
            Screen::Control { title: title.into(), param: param.name.clone(), value: param.shown(), hint: None, gauge };
        self.say(screen);
    }

    fn say(&mut self, screen: Screen) {
        self.overlay = self.now.map(|now| (screen, now + OLED_OVERLAY_HOLD));
    }

    fn on_press(&mut self, control: ControlId) {
        match control {
            ControlId::Nav(Nav::Shift) => self.shift = true,
            ControlId::Nav(Nav::FunctionB) if self.shift => self.restore(),
            ControlId::Nav(Nav::FunctionB) => self.hold_all(),
            ControlId::Nav(Nav::FunctionA) => self.say(Screen::Message("MOD: NOT ON DFAM".into())),
            ControlId::Nav(Nav::Play) => self.say(Screen::Message("RUN/STOP IN COMPANION".into())),
            ControlId::Nav(Nav::TrackPrev) => self.rotate(STEP_COUNT - 1),
            ControlId::Nav(Nav::TrackNext) => self.rotate(1),
            _ => match mapping::button(control) {
                Some(Button::Step(s)) => self.hold_step(s),
                Some(Button::Switch(id)) => self.flip(id),
                Some(Button::Trigger | Button::Advance) => self.say(Screen::Message("NOT ON LINK YET".into())),
                None => {}
            },
        }
    }

    fn on_release(&mut self, control: ControlId) {
        match control {
            ControlId::Nav(Nav::Shift) => self.shift = false,
            ControlId::Nav(Nav::FunctionB) => self.all = false,
            ControlId::Button { row: 0, col } => self.held.retain(|s| *s != usize::from(col)),
            _ => {}
        }
    }

    fn hold_all(&mut self) {
        self.all = true;
        let ids = ["pitch", "velocity"].into_iter().flat_map(|row| (0..STEP_COUNT).map(move |s| step_param(row, s)));
        self.snapshot = ids.filter_map(|id| self.value(&id).map(|v| (id, v))).collect();
        self.say(Screen::Message("CONTROL ALL".into()));
    }

    fn restore(&mut self) {
        for (id, value) in std::mem::take(&mut self.snapshot) {
            self.set(&id, value);
        }
        self.say(Screen::Message("ALL RESTORED".into()));
    }

    fn hold_step(&mut self, step: usize) {
        if !self.held.contains(&step) {
            self.held.push(step);
        }
        let (pitch, velocity) = (step_param("pitch", step), step_param("velocity", step));
        let shown = |id: &str| self.params.get(id).map_or_else(|| "?".into(), Param::shown);
        let line = format!("{} P {} V {}", step + 1, shown(&pitch), shown(&velocity));
        self.say(Screen::Message(line));
    }

    /// Next switch position (SHIFT: previous), wrapping.
    fn flip(&mut self, id: &str) {
        let Some(param) = self.params.get(id) else { return };
        let Some(positions) = param.positions else { return };
        let next = step(param.value, positions - 1, if self.shift { -1 } else { 1 });
        self.set(id, next);
        self.show(id);
    }

    /// Track ◂ ▸: pitch and velocity rows move `by` steps to the right (16 sets).
    fn rotate(&mut self, by: usize) {
        for row in ["pitch", "velocity"] {
            let values: Option<Vec<f64>> = (0..STEP_COUNT).map(|s| self.value(&step_param(row, s))).collect();
            let Some(values) = values else { return };
            for (s, value) in values.iter().enumerate() {
                self.set(&step_param(row, (s + by) % STEP_COUNT), *value);
            }
        }
        self.say(Screen::Message(if by == 1 { "ROTATE >" } else { "ROTATE <" }.into()));
    }

    fn on_fader(&mut self, col: u8, pos: f64) {
        let Some(id) = mapping::param(self.page, ControlId::Fader(col)) else { return };
        let Some(target) = self.value(&id) else { return };
        if self.faders[usize::from(col)].feed(pos, target) {
            self.set(&id, pos);
        }
        self.show(&id);
    }

    /// What the OLED shows now, as text lines (tests) and as the picture.
    pub fn screen(&self, page: usize) -> Screen {
        if let Some((screen, _)) = &self.overlay {
            return screen.clone();
        }
        if self.banner_until.zip(self.now).is_some_and(|(until, now)| now < until) {
            return Screen::Message(format!("PAGE {}/{}", page + 1, PAGES.len()));
        }
        let mode = if self.hand_set { "EXT" } else { "INT" };
        Screen::Message(format!("DFAM {mode} {} {}", PAGES[page], self.state()))
    }

    fn state(&self) -> &'static str {
        if self.params.is_empty() {
            "NOT CONNECTED"
        } else if self.playing {
            "RUN"
        } else {
            "STOP"
        }
    }

    fn draw_home(&self, page: usize, canvas: &mut Canvas<'_>) {
        canvas.text(0, 0, "DFAM", 1, Ink::On);
        canvas.text(104, 0, if self.hand_set { "EXT" } else { "INT" }, 1, Ink::On);
        canvas.text_centered(12, &format!("{} {}", page + 1, PAGES[page]), 2, Ink::On);
        for s in 0..STEP_COUNT {
            let x = 4 + 15 * i32::try_from(s).unwrap_or(0);
            #[allow(clippy::cast_possible_truncation)]
            let h = (self.value(&step_param("velocity", s)).unwrap_or(0.0) * 14.0).round() as i32;
            canvas.fill(x, 46 - h, 12, h.max(1), Ink::On);
            if self.playhead == Some(s) {
                canvas.fill(x, 49, 12, 2, Ink::On);
            }
        }
        canvas.text_centered(55, self.state(), 1, Ink::On);
    }

    fn led(&self, control: ControlId) -> Option<Rgb> {
        if let Some(id) = mapping::param(self.page, control) {
            let param = self.params.get(&id)?;
            let step = step_of(&id).map(|(_, s)| s);
            if step.is_some_and(|s| self.held.contains(&s)) {
                return Some(Rgb::WHITE);
            }
            let dim = if self.hand_set && step.is_none() && mapping::hand_set(&id) { 0.45 } else { 1.0 };
            #[allow(clippy::cast_possible_truncation)]
            let level = (KNOB_LED_FLOOR + (1.0 - KNOB_LED_FLOOR) * param.value) as f32;
            let level = if step.is_some() && step == self.playhead { 1.0 } else { level * dim };
            return Some(mapping::colour(&id).scaled(level));
        }
        match mapping::button(control)? {
            Button::Step(s) if self.held.contains(&s) => Some(Rgb::GREEN),
            Button::Step(s) if self.playhead == Some(s) => Some(Rgb::WHITE),
            #[allow(clippy::cast_possible_truncation)]
            Button::Step(s) => {
                self.value(&step_param("velocity", s)).map(|v| Rgb::WHITE.scaled(0.12 + 0.25 * v as f32))
            }
            Button::Switch(id) => {
                let position = self.params.get(id)?.position()?;
                Some(mapping::colour(id).scaled([1.0, 0.2, 0.6][position.min(2)]))
            }
            Button::Trigger | Button::Advance => None,
        }
    }
}

impl Profile for DfamProfile {
    fn name(&self) -> &str {
        "DFAM"
    }

    fn pages(&self) -> &[&'static str] {
        &PAGES
    }

    fn enter(&mut self, page: usize) {
        self.page = page;
        self.held.clear();
        self.faders.iter_mut().for_each(Takeover::reset);
        self.overlay = None;
        self.banner_until = self.now.map(|now| now + PAGE_BANNER_HOLD);
    }

    fn leave(&mut self) {
        self.held.clear();
        self.all = false;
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
            InputEvent::Released(control) => self.on_release(control),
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
        let mut leds: Vec<_> = encoders.chain(buttons).filter_map(|c| self.led(c).map(|rgb| (c, rgb))).collect();
        if self.all {
            leds.push((ControlId::Nav(Nav::FunctionB), Rgb::ORANGE));
        }
        if self.playing {
            leds.push((ControlId::Nav(Nav::Play), Rgb::GREEN));
        }
        leds
    }

    fn draw(&self, page: usize, bitmap: &mut Bitmap, graphics: bool) {
        let mut canvas = Canvas::new(bitmap);
        let banner = self.overlay.is_none() && self.banner_until.zip(self.now).is_some_and(|(u, n)| n < u);
        match self.screen(page) {
            _ if banner && graphics => {
                canvas.text_centered(18, &format!("PAGE {}/{}", page + 1, PAGES.len()), 2, Ink::On);
                gfx::page_indicator(&mut canvas, 42, PAGES.len(), page);
            }
            _ if self.overlay.is_none() && !banner && graphics => self.draw_home(page, &mut canvas),
            screen => screen.draw(&mut canvas, graphics),
        }
    }
}
