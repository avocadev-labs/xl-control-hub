//! `EchoProfile`: a test profile that shows the last touched control and its value.

use avocado_display::canvas::{Canvas, Ink};
use avocado_hal::{Bitmap, ControlId, InputEvent, Rgb};

use crate::profile::{Action, Profile};

const PAGES: [&str; 2] = ["ECHO 1", "ECHO 2"];

/// See the module documentation.
#[derive(Debug, Default)]
pub struct EchoProfile {
    last: Option<(ControlId, String)>,
}

/// Plain-text value of an event.
fn value_text(event: &InputEvent) -> String {
    match *event {
        InputEvent::Absolute { raw, .. } => raw.to_string(),
        InputEvent::Relative { delta, .. } => format!("{delta:+}"),
        InputEvent::Pressed(_) => "ON".into(),
        InputEvent::Released(_) => "OFF".into(),
        InputEvent::Touched { on, .. } => if on { "TOUCH" } else { "LET GO" }.into(),
    }
}

impl Profile for EchoProfile {
    fn name(&self) -> &str {
        "ECHO"
    }

    fn pages(&self) -> &[&'static str] {
        &PAGES
    }

    fn handle(&mut self, page: usize, event: &InputEvent) -> Vec<Action> {
        let value = value_text(event);
        let line = format!("{} {} = {value}", PAGES[page], event.id());
        self.last = Some((event.id(), value));
        vec![Action::Status(line)]
    }

    fn leds(&self, _page: usize) -> Vec<(ControlId, Rgb)> {
        self.last.iter().map(|(id, _)| (*id, Rgb::GREEN)).collect()
    }

    fn draw(&self, page: usize, bitmap: &mut Bitmap, _graphics: bool) {
        let mut canvas = Canvas::new(bitmap);
        canvas.text(0, 0, PAGES[page], 1, Ink::On);
        if let Some((id, value)) = &self.last {
            canvas.text_centered(20, &id.to_string(), 2, Ink::On);
            canvas.text_centered(42, value, 2, Ink::On);
        }
    }
}
