//! Profile manager and page engine. Switching profile or page changes only what the hub shows
//! (LEDs, OLED); it never touches the MIDI ports and never sends a control value.

use avocado_hal::{Bitmap, ControlId, InputEvent, Nav, Rgb};

use crate::profile::{Action, Profile};

/// Colour of a Page ◂ ▸ button that leads somewhere.
const NAV_LIT: Rgb = Rgb::WHITE;

/// Holds the profiles, the active one, and the last page of each.
pub struct ProfileManager {
    profiles: Vec<Box<dyn Profile>>,
    active: usize,
    pages: Vec<usize>,
}

impl ProfileManager {
    /// A manager starting on the first profile; `None` if `profiles` is empty.
    pub fn new(profiles: Vec<Box<dyn Profile>>) -> Option<Self> {
        (!profiles.is_empty()).then(|| Self { pages: vec![0; profiles.len()], profiles, active: 0 })
    }

    /// Index of the active profile.
    pub fn active(&self) -> usize {
        self.active
    }

    /// Current page of the active profile.
    pub fn page(&self) -> usize {
        self.pages[self.active]
    }

    /// Name of the active profile.
    pub fn name(&self) -> &str {
        self.profiles[self.active].name()
    }

    /// Page names of the active profile.
    pub fn page_names(&self) -> &[&'static str] {
        self.profiles[self.active].pages()
    }

    /// Tells the active profile it is being left (Hub quit), so it can undo what it holds on the
    /// instrument while the link is still up.
    pub fn leave_active(&mut self) {
        self.profiles[self.active].leave();
    }

    /// Makes profile `index` active, back on the page it was last on. False if out of range.
    pub fn switch_to(&mut self, index: usize) -> bool {
        self.switch_to_with(index, |_| {})
    }

    /// Like [`Self::switch_to`], calling `between` with the old profile's index after it left and
    /// before the new one enters (the runner flushes what `leave` queued there).
    /// - `index`: the profile to make active.
    /// - `between`: runs only when the active profile actually changes.
    ///
    /// Returns false if `index` is out of range.
    pub fn switch_to_with(&mut self, index: usize, between: impl FnOnce(usize)) -> bool {
        let ok = index < self.profiles.len();
        if ok {
            if index != self.active {
                self.profiles[self.active].leave();
                between(self.active);
            }
            self.active = index;
            let page = self.page();
            self.profiles[index].enter(page);
        }
        ok
    }

    /// Routes one event: Page ◂ ▸ to the page engine (unless the profile owns them), everything else to the active profile.
    pub fn handle(&mut self, event: &InputEvent) -> Vec<Action> {
        if self.profiles[self.active].owns_page_buttons() || self.profiles[self.active].claims_page_button(event) {
            let page = self.page();
            return self.profiles[self.active].handle(page, event);
        }
        match event {
            InputEvent::Pressed(ControlId::Nav(Nav::PageUp)) => self.step_page(-1),
            InputEvent::Pressed(ControlId::Nav(Nav::PageDown)) => self.step_page(1),
            InputEvent::Released(ControlId::Nav(Nav::PageUp | Nav::PageDown)) => Vec::new(),
            _ => {
                let page = self.page();
                self.profiles[self.active].handle(page, event)
            }
        }
    }

    fn step_page(&mut self, delta: isize) -> Vec<Action> {
        let count = self.profiles[self.active].pages().len();
        let Some(next) = self.page().checked_add_signed(delta).filter(|p| *p < count) else {
            return Vec::new();
        };
        self.pages[self.active] = next;
        self.profiles[self.active].enter(next);
        vec![Action::Status(format!("{}: page {}", self.name(), self.profiles[self.active].pages()[next]))]
    }

    /// Lets the active profile take link updates and expire timed overlays.
    pub fn tick(&mut self, now: std::time::Instant) {
        self.profiles[self.active].tick(now);
    }

    /// Wanted LEDs: the profile's, plus Page ◂ ▸ lit where another page exists.
    pub fn leds(&self) -> Vec<(ControlId, Rgb)> {
        let page = self.page();
        let mut leds = self.profiles[self.active].leds(page);
        let count = self.profiles[self.active].pages().len();
        if page > 0 {
            leds.push((ControlId::Nav(Nav::PageUp), NAV_LIT));
        }
        if page + 1 < count {
            leds.push((ControlId::Nav(Nav::PageDown), NAV_LIT));
        }
        leds
    }

    /// Draws the active profile's current page.
    pub fn draw(&self, bitmap: &mut Bitmap, graphics: bool) {
        self.profiles[self.active].draw(self.page(), bitmap, graphics);
    }
}
