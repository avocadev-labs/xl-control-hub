//! OLED renderer: the AvocadoDrums `DisplayManager` (sends a frame only when pixels changed and
//! the previous one was acknowledged) plus a minimum frame gap for the ~15 fps device limit.

use std::time::Instant;

use avocado_display::{DisplayCommand, DisplayManager, DisplayTiming};
use avocado_hal::{Bitmap, InputEvent};
use avocado_lcxl3::protocol::{DISPLAY_H, DISPLAY_W};

use crate::config::OLED_FRAME_INTERVAL;

/// See the module documentation.
#[derive(Debug)]
pub struct OledRenderer {
    manager: DisplayManager,
    last_frame: Option<Instant>,
}

impl Default for OledRenderer {
    fn default() -> Self {
        Self { manager: DisplayManager::new(DISPLAY_W, DISPLAY_H, DisplayTiming::default()), last_frame: None }
    }
}

impl OledRenderer {
    /// The device appeared: claim the display and redraw from scratch.
    pub fn connected(&mut self) -> Vec<DisplayCommand> {
        self.last_frame = None;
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
        self.manager.on_frame_ack();
    }

    /// What to send for the image `draw` produces: nothing if unchanged, unacknowledged, or too
    /// soon after the previous frame.
    pub fn render(&mut self, now: Instant, draw: impl FnOnce(&mut Bitmap)) -> Vec<DisplayCommand> {
        if self.last_frame.is_some_and(|t| now.duration_since(t) < OLED_FRAME_INTERVAL) {
            return Vec::new();
        }
        let commands = self.manager.render_with(now, draw);
        if commands.iter().any(|c| matches!(c, DisplayCommand::Frame(_))) {
            self.last_frame = Some(now);
        }
        commands
    }
}
