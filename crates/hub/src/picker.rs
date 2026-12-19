//! The instrument picker on the OLED, opened and cancelled with the Mode button: an encoder,
//! Page ◂ ▸ or Track ◂ ▸ move, Play or any grid button selects, and it closes by itself after
//! `config::PICKER_TIMEOUT` without input. Pure state; the hub routes input and draws it.

use std::time::Instant;

use avocado_display::canvas::{Canvas, Ink};
use avocado_hal::{Bitmap, ControlId, InputEvent, Nav, Rgb};

use crate::choice::{Handback, Target};
use crate::config::PICKER_TIMEOUT;
use crate::link::Instance;

/// Characters per OLED row (5x7 font, 6 px advance, 128 px).
const ROW_CHARS: usize = 21;
/// Rows of entries under the title.
const VISIBLE_ROWS: usize = 6;
const ROW_H: i32 = 9;
const LIST_TOP: i32 = 10;

/// One line of the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What selecting it chooses.
    pub target: Target,
    /// ASCII label, cut to one OLED row.
    pub label: String,
}

impl Entry {
    /// A PRK-4 instance, named by its host track when the link reports one, else by pid;
    /// a DFAM Companion, QUASAR-23 or LIRA-8 instance by its plugin name.
    pub fn prk4(instance: &Instance) -> Self {
        let label = match &instance.track {
            _ if instance.is_dfam() || instance.is_quasar() || instance.is_lira() => instance.plugin.clone(),
            Some(track) => format!("PRK-4 \"{track}\""),
            None => format!("PRK-4 pid {}", instance.pid),
        };
        Self::new(Target::Prk4(instance.key.clone()), &label)
    }

    /// AVOCADO DRUMS (listed only while its link is up).
    pub fn drums() -> Self {
        Self::new(Target::Drums, "LAUNCHCONTROL DRUMS")
    }

    /// Ableton Live or Generic MIDI.
    pub fn handback(kind: Handback) -> Self {
        Self::new(Target::Handback(kind), kind.name())
    }

    fn new(target: Target, label: &str) -> Self {
        let ascii: String = label.chars().map(|c| if c.is_ascii_graphic() || c == ' ' { c } else { '?' }).collect();
        Self { target, label: ascii.chars().take(ROW_CHARS).collect() }
    }
}

/// The full list: PRK-4 instances, AVOCADO DRUMS if up, then Ableton Live and Generic MIDI.
pub fn entries(instances: &[Instance], drums_up: bool) -> Vec<Entry> {
    let mut list: Vec<Entry> = instances.iter().map(Entry::prk4).collect();
    if drums_up {
        list.push(Entry::drums());
    }
    list.push(Entry::handback(Handback::Ableton));
    list.push(Entry::handback(Handback::Generic));
    list
}

/// What an input did to the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to report (moved, ignored, or closed).
    None,
    /// The user selected this instrument; the picker closed.
    Selected(Target),
}

/// See the module documentation.
#[derive(Debug, Default)]
pub struct Picker {
    entries: Vec<Entry>,
    cursor: usize,
    open_until: Option<Instant>,
}

impl Picker {
    /// True while the picker is on screen.
    pub fn is_open(&self) -> bool {
        self.open_until.is_some()
    }

    /// Entry under the cursor.
    pub fn cursor(&self) -> Option<&Entry> {
        self.entries.get(self.cursor)
    }

    /// Replaces the list (instances come and go), keeping the cursor on the same instrument.
    pub fn set_entries(&mut self, entries: Vec<Entry>) {
        let target = self.cursor().map(|e| e.target.clone());
        self.entries = entries;
        self.cursor = target.and_then(|t| self.position(&t)).unwrap_or(0);
    }

    /// Opens with the cursor on `current` (the running instrument) if listed.
    pub fn open(&mut self, current: Option<&Target>, now: Instant) {
        self.cursor = current.and_then(|t| self.position(t)).unwrap_or(0);
        self.open_until = Some(now + PICKER_TIMEOUT);
    }

    /// Closes without choosing (Mode again, or timeout).
    pub fn cancel(&mut self) {
        self.open_until = None;
    }

    /// Closes after `PICKER_TIMEOUT` without input.
    pub fn tick(&mut self, now: Instant) {
        if self.open_until.is_some_and(|t| now >= t) {
            self.cancel();
        }
    }

    /// Handles one control event while open.
    pub fn handle(&mut self, event: &InputEvent, now: Instant) -> Outcome {
        if !self.is_open() {
            return Outcome::None;
        }
        self.open_until = Some(now + PICKER_TIMEOUT);
        match *event {
            InputEvent::Relative { delta, .. } => self.step(delta.signum().into()),
            InputEvent::Pressed(ControlId::Nav(Nav::PageUp | Nav::TrackPrev)) => self.step(-1),
            InputEvent::Pressed(ControlId::Nav(Nav::PageDown | Nav::TrackNext)) => self.step(1),
            InputEvent::Pressed(ControlId::Nav(Nav::Play) | ControlId::Button { .. }) => return self.select(),
            _ => {}
        }
        Outcome::None
    }

    /// Lit while open: the move buttons white, Play green.
    pub fn leds(&self) -> Vec<(ControlId, Rgb)> {
        let white = [Nav::PageUp, Nav::PageDown, Nav::TrackPrev, Nav::TrackNext];
        let mut leds: Vec<(ControlId, Rgb)> = white.iter().map(|n| (ControlId::Nav(*n), Rgb::WHITE)).collect();
        leds.push((ControlId::Nav(Nav::Play), Rgb::GREEN));
        leds
    }

    /// Title and a scrolling list with the cursor row inverted.
    pub fn draw(&self, bitmap: &mut Bitmap) {
        let mut canvas = Canvas::new(bitmap);
        canvas.text(0, 0, "INSTRUMENT", 1, Ink::On);
        canvas.hline(0, canvas.width() - 1, 8, Ink::On);
        let first = self.cursor.saturating_sub(VISIBLE_ROWS - 1);
        for (row, entry) in self.entries.iter().enumerate().skip(first).take(VISIBLE_ROWS) {
            let y = LIST_TOP + (row - first) as i32 * ROW_H;
            if row == self.cursor {
                canvas.fill(0, y - 1, canvas.width(), ROW_H, Ink::On);
                canvas.text(1, y, &entry.label, 1, Ink::Off);
            } else {
                canvas.text(1, y, &entry.label, 1, Ink::On);
            }
        }
    }

    fn position(&self, target: &Target) -> Option<usize> {
        self.entries.iter().position(|e| &e.target == target)
    }

    fn step(&mut self, delta: isize) {
        if let Some(next) = self.cursor.checked_add_signed(delta).filter(|c| *c < self.entries.len()) {
            self.cursor = next;
        }
    }

    fn select(&mut self) -> Outcome {
        let Some(target) = self.cursor().map(|e| e.target.clone()) else { return Outcome::None };
        self.cancel();
        Outcome::Selected(target)
    }
}
