//! What an instrument profile provides to the hub.

use std::time::Instant;

use avocado_hal::{Bitmap, ControlId, InputEvent, Rgb};

/// Something a profile asks the hub to do after an input event.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A line for the status log.
    Status(String),
}

/// An instrument mapping: its pages, how it reacts to input, and what the surface shows.
pub trait Profile {
    /// Name shown in the status log and (later) the instrument picker.
    fn name(&self) -> &str;
    /// Page names, at least one. Page ◂ ▸ steps through them.
    fn pages(&self) -> &[&'static str];
    /// The page became visible (profile switch or Page ◂ ▸). Must not send any value.
    fn enter(&mut self, _page: usize) {}
    /// The profile stops being the active one (profile switch). Lets it finish what is in flight,
    /// e.g. release controls still held, since their release events will go elsewhere.
    fn leave(&mut self) {}
    /// True if Page ◂ ▸ go to the profile like any other button (an instrument with its own pages).
    fn owns_page_buttons(&self) -> bool {
        false
    }
    /// True if this Page ◂ ▸ `event` goes to the profile instead of changing page (a gesture).
    fn claims_page_button(&self, _event: &InputEvent) -> bool {
        false
    }
    /// Called once per control-loop step before LEDs and OLED are rendered.
    fn tick(&mut self, _now: Instant) {}
    /// Handles one control event on `page` (Page ◂ ▸ only if [`Self::owns_page_buttons`]).
    fn handle(&mut self, page: usize, event: &InputEvent) -> Vec<Action>;
    /// Wanted LED colours on `page`; controls not listed are off.
    fn leds(&self, page: usize) -> Vec<(ControlId, Rgb)>;
    /// Draws the OLED image for `page` into a cleared bitmap; `graphics` false = text only (H17).
    fn draw(&self, page: usize, bitmap: &mut Bitmap, graphics: bool);
}
