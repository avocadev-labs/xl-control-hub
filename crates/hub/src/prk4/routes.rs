//! Pure LFO route values for the MOD page. A route lives in PRK-4's saved pattern (link `route`
//! request, `routes` event); DEST steps off → tune → … → level, DEPTH 0..=7 (0.1..0.8). No I/O,
//! so it is unit tested.

use serde_json::{Value, json};

use super::mapping::VOICES;

/// PRK-4 destinations in order (PRK-4 `VOICE_PARAMS`).
pub const DESTS: [&str; 8] = ["tune", "decay", "p1", "p2", "cut", "drive", "send", "level"];

/// Highest depth index (PRK-4 `ROUTE_DEPTHS` has 8 entries).
pub const MAX_DEPTH: u8 = 7;

/// One voice's route: `dest` an index into [`DESTS`] (`None` = off), `depth` 0..=7.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Route {
    pub dest: Option<usize>,
    pub depth: u8,
}

impl Route {
    /// DEST position 0 (off) ..= 8.
    fn position(self) -> i32 {
        self.dest.map_or(0, |d| i32::try_from(d).unwrap_or(0) + 1)
    }

    /// DEST moved by `dir` positions, clamped at off and `level` (encoder) or wrapping (button).
    #[must_use]
    pub fn step_dest(self, dir: i32, wrap: bool) -> Self {
        let positions = i32::try_from(DESTS.len()).unwrap_or(0) + 1;
        let next = if wrap {
            (self.position() + dir).rem_euclid(positions)
        } else {
            (self.position() + dir).clamp(0, positions - 1)
        };
        let dest = usize::try_from(next - 1).ok();
        Self { dest, ..self }
    }

    /// DEPTH moved by `dir` steps, clamped to 0..=7.
    #[must_use]
    pub fn step_depth(self, dir: i32) -> Self {
        let depth = (i32::from(self.depth) + dir).clamp(0, i32::from(MAX_DEPTH));
        Self { depth: u8::try_from(depth).unwrap_or(0), ..self }
    }

    /// OLED name of the destination (`CUT`, `OFF`).
    pub fn dest_label(self) -> String {
        self.dest.and_then(|d| DESTS.get(d)).map_or_else(|| "OFF".to_owned(), |d| d.to_uppercase())
    }

    /// OLED depth as PRK-4 applies it (`0.4`).
    pub fn depth_label(self) -> String {
        format!("0.{}", self.depth + 1)
    }

    /// The link `route` request for voice `voice` (0-based).
    pub fn request(self, voice: usize) -> Value {
        let dest = self.dest.and_then(|d| DESTS.get(d));
        json!({"type": "route", "voice": voice + 1, "dest": dest, "depth": self.depth})
    }
}

/// The four routes of a `routes` event; `None` if malformed.
pub fn parse(value: &Value) -> Option<[Route; VOICES]> {
    let list = value.as_array()?;
    if list.len() != VOICES {
        return None;
    }
    let mut out = [Route::default(); VOICES];
    for (slot, r) in out.iter_mut().zip(list) {
        let dest = match &r["dest"] {
            Value::Null => None,
            Value::String(name) => Some(DESTS.iter().position(|d| d == name)?),
            _ => return None,
        };
        let depth = u8::try_from(r["depth"].as_u64()?).ok().filter(|&d| d <= MAX_DEPTH)?;
        *slot = Route { dest, depth };
    }
    Some(out)
}
