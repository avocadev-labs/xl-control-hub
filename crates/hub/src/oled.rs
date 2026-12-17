//! OLED renderer: the AvocadoDrums `DisplayManager` (sends a frame only when pixels changed and
//! the previous one was acknowledged) plus a minimum frame gap for the ~15 fps device limit.
//! H17: after `OLED_TEXT_FALLBACK_LOST` unacknowledged frames in a row the renderer asks for the
//! text-only pictures until the next connect.

use std::time::Instant;

use avocado_display::{DisplayCommand, DisplayManager, DisplayTiming};
use avocado_hal::{Bitmap, InputEvent};
use avocado_lcxl3::protocol::{DISPLAY_H, DISPLAY_W};

use crate::config::{OLED_FRAME_INTERVAL, OLED_GRAPHICS, OLED_TEXT_FALLBACK_LOST};

/// See the module documentation.
#[derive(Debug)]
pub struct OledRenderer {
    manager: DisplayManager,
    last_frame: Option<Instant>,
    graphics: bool,
    lost_in_row: u32,
}

impl Default for OledRenderer {
    fn default() -> Self {
        Self {
            manager: DisplayManager::new(DISPLAY_W, DISPLAY_H, DisplayTiming::default()),
            last_frame: None,
            graphics: OLED_GRAPHICS,
            lost_in_row: 0,
        }
    }
}

impl OledRenderer {
    /// The device appeared: claim the display and redraw from scratch.
    pub fn connected(&mut self) -> Vec<DisplayCommand> {
        self.last_frame = None;
        self.graphics = OLED_GRAPHICS;
        self.lost_in_row = 0;
        self.manager.connected()
    }

    /// The device went away.
    pub fn disconnected(&mut self) {
        self.manager.disconnected();
    }

    /// The device reset its own state: claim again and redraw.
    pub fn surface_reset(&mut self) -> Vec<DisplayCommand> {
        self.manager.surface_reset()
    }

    /// A control was used (the firmware may draw over our image).
    pub fn on_input(&mut self, event: &InputEvent, now: Instant) {
        self.manager.on_input(event, now);
    }

    /// The device acknowledged the last frame.
    pub fn on_frame_ack(&mut self) {
        self.lost_in_row = 0;
        self.manager.on_frame_ack();
    }

    /// Whether frames carry graphics (`false`: text-only fallback or `OLED_GRAPHICS` off).
    pub fn graphics(&self) -> bool {
        self.graphics
    }

    /// What to send for the image `draw` produces: nothing if unchanged, unacknowledged, or too
    /// soon after the previous frame. `draw` gets [`Self::graphics`].
    pub fn render(&mut self, now: Instant, draw: impl FnOnce(&mut Bitmap, bool)) -> Vec<DisplayCommand> {
        if self.last_frame.is_some_and(|t| now.duration_since(t) < OLED_FRAME_INTERVAL) {
            return Vec::new();
        }
        let lost = self.manager.stats().lost;
        let graphics = self.graphics;
        let commands = self.manager.render_with(now, |bitmap| draw(bitmap, graphics));
        if self.manager.stats().lost > lost {
            self.lost_in_row += 1;
            if self.lost_in_row >= OLED_TEXT_FALLBACK_LOST {
                self.graphics = false;
            }
        }
        if commands.iter().any(|c| matches!(c, DisplayCommand::Frame(_))) {
            self.last_frame = Some(now);
        }
        commands
    }
}
