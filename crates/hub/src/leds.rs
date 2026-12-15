//! Diff-only LED renderer: remembers what the device shows and emits only changes.

use std::collections::HashMap;

use avocado_hal::{ControlId, Rgb};

/// See the module documentation.
#[derive(Debug, Default)]
pub struct LedRenderer {
    shown: HashMap<ControlId, Rgb>,
}

impl LedRenderer {
    /// Forgets the device state (after connect or a surface reset), so the next render sends all.
    pub fn reset(&mut self) {
        self.shown.clear();
    }

    /// Returns the LEDs whose colour differs from what the device shows and records them as sent.
    /// `controls` are all LEDs of the surface; those missing from `wanted` are off.
    pub fn diff(&mut self, controls: &[ControlId], wanted: &[(ControlId, Rgb)]) -> Vec<(ControlId, Rgb)> {
        let target: HashMap<ControlId, Rgb> = wanted.iter().copied().collect();
        controls
            .iter()
            .filter_map(|&id| {
                let colour = target.get(&id).copied().unwrap_or(Rgb::OFF);
                (self.shown.insert(id, colour) != Some(colour)).then_some((id, colour))
            })
            .collect()
    }
}
