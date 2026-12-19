//! The voice row (plan L3b, mock-up v2): the 8 top buttons are LIRA-8's plates, sent as link
//! `touch` requests (LIRA-8's third sensor source, next to the mouse and MIDI), FUNC B as
//! `hold_all`. What sounds and what is latched comes back in LIRA-8's `voices` event, which sets
//! the LEDs. LIRA-8 drops the Hub's momentary touches and hold-all when the link closes but keeps
//! latches; leaving the profile does the same on purpose ([`Voices::release_momentary`]).

use avocado_hal::Rgb;
use serde_json::{Value, json};

/// Plates.
pub const VOICES: usize = 8;

/// Voice LED colours (mock-up legend).
pub const IDLE: Rgb = Rgb(0x5a, 0x4a, 0x20);
pub const SOUNDING: Rgb = Rgb(0xff, 0xd8, 0x4a);
pub const LATCHED: Rgb = Rgb(0x4c, 0xaf, 0x50);

/// The Hub's side of the voice plates.
#[derive(Debug, Default)]
pub struct Voices {
    /// From the last `voices` event (latched also set at once when we toggle).
    on: [bool; VOICES],
    latched: [bool; VOICES],
    /// Momentary touches this Hub sent and has not released.
    held: [bool; VOICES],
    hold_all: bool,
    /// LIRA-8 answered `error` to `touch` or `hold_all`: an older version without L3a.
    unsupported: bool,
}

impl Voices {
    /// A voice button pressed: a momentary touch, or with SHIFT a latch toggle.
    pub fn press(&mut self, voice: usize, shift: bool) -> Option<Value> {
        if self.unsupported || voice >= VOICES {
            return None;
        }
        if shift {
            self.latched[voice] = !self.latched[voice];
            return Some(touch(voice, self.latched[voice], true));
        }
        self.held[voice] = true;
        Some(touch(voice, true, false))
    }

    /// A voice button released: ends the momentary touch it started (a latch press sends nothing).
    pub fn release(&mut self, voice: usize) -> Option<Value> {
        let held = self.held.get_mut(voice)?;
        std::mem::take(held).then(|| touch(voice, false, false))
    }

    /// FUNC B pressed or released: every plate on while held.
    pub fn hold_all(&mut self, on: bool) -> Option<Value> {
        if self.unsupported || self.hold_all == on {
            return None;
        }
        self.hold_all = on;
        Some(json!({"type": "hold_all", "on": on}))
    }

    /// SHIFT+FUNC B: releases every latch (one latch release per plate, latched or not).
    pub fn release_latches(&mut self) -> Vec<Value> {
        if self.unsupported {
            return Vec::new();
        }
        self.latched = [false; VOICES];
        (0..VOICES).map(|v| touch(v, false, true)).collect()
    }

    /// Leaving the profile: releases the momentary touches and hold-all this Hub sent; latches stay.
    pub fn release_momentary(&mut self) -> Vec<Value> {
        let mut out: Vec<Value> = (0..VOICES).filter_map(|v| self.release(v)).collect();
        out.extend(self.hold_all(false));
        out
    }

    /// LIRA-8's `voices` event.
    pub fn apply_event(&mut self, frame: &Value) {
        read_mask(&frame["on"], &mut self.on);
        read_mask(&frame["latched"], &mut self.latched);
    }

    /// An `error` reply: true the first time it answers a voice request (the OLED says so once).
    pub fn apply_error(&mut self, frame: &Value) -> bool {
        let voice_request = matches!(frame["request"]["type"].as_str(), Some("touch" | "hold_all"));
        if !voice_request || self.unsupported {
            return false;
        }
        *self = Self { unsupported: true, ..Self::default() };
        true
    }

    /// The LED colour of plate `voice`: latched, sounding or idle.
    pub fn colour(&self, voice: usize) -> Rgb {
        if self.latched[voice] {
            LATCHED
        } else if self.on[voice] {
            SOUNDING
        } else {
            IDLE
        }
    }
}

fn touch(voice: usize, on: bool, latch: bool) -> Value {
    let mut request = json!({"type": "touch", "voice": voice + 1, "on": on});
    if latch {
        request["latch"] = json!(true);
    }
    request
}

fn read_mask(value: &Value, mask: &mut [bool; VOICES]) {
    let Some(list) = value.as_array().filter(|l| l.len() == VOICES) else { return };
    for (slot, bit) in mask.iter_mut().zip(list) {
        *slot = bit.as_bool().unwrap_or(false);
    }
}
