//! What an instrument profile provides to the hub.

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
    /// Handles one control event on `page` (never Page ◂ ▸, which the page engine owns).
    fn handle(&mut self, page: usize, event: &InputEvent) -> Vec<Action>;
    /// Wanted LED colours on `page`; controls not listed are off.
    fn leds(&self, page: usize) -> Vec<(ControlId, Rgb)>;
    /// Draws the OLED image for `page` into a cleared bitmap.
    fn draw(&self, page: usize, bitmap: &mut Bitmap);
}
