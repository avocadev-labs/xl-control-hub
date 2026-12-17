//! MOD hold gesture (H13): while Solo/Arm is held on any voice page, a voice encoder whose param is
//! one of PRK-4's route destinations picks that voice's one LFO destination; turning sets the
//! depth. Uses only the link `route` request ([`Route`]); pure, so it is unit tested.

use super::mapping::voice_of_param;
use super::routes::{DESTS, Route};
use super::screen::{Gauge, Screen, voice_title};

/// What a touch or turn does to the voice's route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Send this route.
    Set(Route),
    /// Nothing changes; show the route.
    Show,
    /// The voice has another destination: warn, the next turn replaces it.
    Warn,
    /// SHIFT + touch on a param that is not the destination: nothing to remove.
    NotOn,
}

/// Voice (0-based) and [`DESTS`] index of a voice param id (`decay_2` → (1, 1)).
pub fn dest_of(param: &str) -> Option<(usize, usize)> {
    let voice = voice_of_param(param)?;
    let base = param.rsplit_once('_')?.0;
    Some((voice, DESTS.iter().position(|d| *d == base)?))
}

/// Touch on destination `dest`: SHIFT removes it if it is the current one; otherwise it becomes the
/// destination unless another one is set (then [`Step::Warn`]).
pub fn touch(route: Route, dest: usize, shift: bool) -> Step {
    match (shift, route.dest) {
        (true, Some(d)) if d == dest => Step::Set(Route { dest: None, ..route }),
        (true, _) => Step::NotOn,
        (false, Some(d)) if d == dest => Step::Show,
        (false, Some(_)) => Step::Warn,
        (false, None) => Step::Set(Route { dest: Some(dest), ..route }),
    }
}

/// Turn by `dir` on destination `dest`: depth on the current destination, otherwise assign it
/// (keeping the depth) when free or when the warning for it was shown (`confirmed`).
pub fn turn(route: Route, dest: usize, dir: i32, confirmed: bool) -> Step {
    match route.dest {
        Some(d) if d == dest => Step::Set(route.step_depth(dir)),
        Some(_) if !confirmed => Step::Warn,
        _ => Step::Set(Route { dest: Some(dest), ..route }),
    }
}

/// `V2 TOM` / `LFO > DECAY` / `DEPTH 60%` (or `NO LFO` when the voice has none).
pub fn route_screen(voice: usize, route: Route) -> Screen {
    let (value, gauge) = if route.dest.is_some() {
        let tenths = u32::from(route.depth) + 1;
        #[allow(clippy::cast_precision_loss)]
        (format!("DEPTH {}%", tenths * 10), Some(Gauge::Bar(tenths as f32 / 10.0)))
    } else {
        ("NO LFO".to_owned(), None)
    };
    Screen::Control {
        title: voice_title(voice),
        param: format!("LFO > {}", route.dest_label()),
        value,
        hint: None,
        gauge,
    }
}

/// The warning before replacing the voice's destination with `dest`.
pub fn warn_screen(voice: usize, route: Route, dest: usize) -> Screen {
    let name = Route { dest: Some(dest), ..route }.dest_label();
    Screen::Control {
        title: format!("{} LFO > {}", voice_title(voice), route.dest_label()),
        param: format!("REPLACE {name}?"),
        value: "TURN=YES".to_owned(),
        hint: None,
        gauge: None,
    }
}

/// SHIFT + touch on a param that is not the destination.
pub fn not_on_screen(voice: usize, route: Route, dest: usize) -> Screen {
    let name = Route { dest: Some(dest), ..route }.dest_label();
    Screen::Control {
        title: voice_title(voice),
        param: format!("LFO NOT ON {name}"),
        value: route.dest_label(),
        hint: None,
        gauge: None,
    }
}

/// Shown when Solo/Arm goes down.
pub fn hold_screen() -> Screen {
    Screen::Control {
        title: "MOD".to_owned(),
        param: "TOUCH A KNOB".to_owned(),
        value: "LIT=LFO".to_owned(),
        hint: None,
        gauge: None,
    }
}
