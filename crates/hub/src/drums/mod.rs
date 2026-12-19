//! `DrumsProfile`: passes the controller straight through to AVOCADO DRUMS over its link. Every
//! control (Nav, Shift and Page ◂ ▸ included) goes out as an `Input` event; the OLED shows the
//! frame AVOCADO DRUMS renders and the LEDs its colours, so its own pages look and behave exactly as
//! when it owns the device. One hub page; AVOCADO DRUMS' pages are its own.

mod client;

use std::cell::RefCell;
use std::rc::Rc;

use avocado_hal::{Bitmap, ControlId, InputEvent, Rgb};
use avocado_lcxl3::led_controls;

use crate::profile::{Action, Profile};

pub use client::DrumsLink;

/// The link, shared between the runner (polls it every loop, active or not) and the profile.
pub type SharedDrums = Rc<RefCell<DrumsLink>>;

const PAGES: [&str; 1] = ["DRUMS"];

/// See the module documentation.
pub struct DrumsProfile {
    link: SharedDrums,
    led_controls: Vec<ControlId>,
    /// Controls pressed and not yet released, so leaving the profile can release them.
    held: Vec<ControlId>,
}

impl DrumsProfile {
    /// A profile drawing from and sending to `link`.
    pub fn new(link: SharedDrums) -> Self {
        Self { link, led_controls: led_controls(), held: Vec::new() }
    }
}

impl Profile for DrumsProfile {
    fn name(&self) -> &str {
        "LAUNCHCONTROL DRUMS"
    }

    fn pages(&self) -> &[&'static str] {
        &PAGES
    }

    fn owns_page_buttons(&self) -> bool {
        true
    }

    fn leave(&mut self) {
        // Their releases will reach the next profile, so AVOCADO DRUMS would see them held forever.
        let mut link = self.link.borrow_mut();
        for id in self.held.drain(..) {
            link.send_input(InputEvent::Released(id));
        }
    }

    fn handle(&mut self, _page: usize, event: &InputEvent) -> Vec<Action> {
        match *event {
            InputEvent::Pressed(id) if !self.held.contains(&id) => self.held.push(id),
            InputEvent::Released(id) => self.held.retain(|h| *h != id),
            _ => {}
        }
        self.link.borrow_mut().send_input(*event);
        Vec::new()
    }

    fn leds(&self, _page: usize) -> Vec<(ControlId, Rgb)> {
        let link = self.link.borrow();
        self.led_controls.iter().copied().zip(link.leds().iter().copied()).collect()
    }

    fn draw(&self, _page: usize, bitmap: &mut Bitmap, _graphics: bool) {
        let link = self.link.borrow();
        if let Some(frame) = link.frame().filter(|f| f.pixels.len() == bitmap.pixels.len()) {
            bitmap.pixels.copy_from_slice(&frame.pixels);
        }
    }
}
