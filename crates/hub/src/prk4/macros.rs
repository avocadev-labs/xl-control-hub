//! PERFORM macros M1-M7 (H15): each macro fader adds `position × depth` to up to four (voice,
//! param) offsets. PRK-4's link takes one absolute offset per cell, so the Hub sums the manual
//! offset and every macro per cell and sends the total (DECISIONS #17). Assignments are Hub
//! settings (`prk4_macros.json`, in the settings export); fader positions and offsets never are.
//! No I/O except [`load`]/[`save`], so it is unit tested.

use std::path::Path;

use serde_json::{Value, json};

use super::mapping::{VOICES, label};
use super::perform::{self, GLOBAL, GLOBAL_PARAMS, Offsets, ROWS, Table, UNITS};
use super::routes::DESTS;
use super::screen::{Gauge, Screen, VOICE_NAMES};

/// Macro faders (faders 1-7 of PERFORM).
pub const MACROS: usize = 7;
/// Destinations per macro.
pub const MAX_DESTS: usize = 4;
/// The assignments file in the support folder.
pub const MACROS_FILE: &str = "prk4_macros.json";
/// Macro names, M1..M7 (approved mock-up).
pub const NAMES: [&str; MACROS] =
    ["GLOBAL FILTER", "DECAY", "GLOBAL PITCH", "DESTRUCTION", "DELAY THROW", "KICK MORPH", "BUILD UP"];

/// One destination: voice (0-based) or [`GLOBAL`], [`DESTS`] (or [`GLOBAL_PARAMS`]) index, depth in 1/[`UNITS`] (-UNITS..=UNITS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dest {
    pub voice: usize,
    pub param: usize,
    pub depth: i16,
}

/// Scene slots of M8 SCENE MORPH (H15b): A, B.
pub const SCENES: usize = 2;
/// Bank JSON version written since H15b (scenes); files without it are version 1 (no scenes).
pub const BANK_VERSION: u64 = 2;

/// One scene: per-voice offsets relative to the sound, in 1/[`UNITS`] (DECISIONS #18).
pub type Scene = [Offsets; VOICES];

/// Where a scene was captured between the ends of fader 8 (temporary, never saved): the morph
/// holds that scene from `pos` to its own end, so the capture does not move the sound and the
/// ends still give A and B. Dropped when fader 8 reaches either end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Knot {
    pub pos: i16,
    /// 0 = A (captured below half), 1 = B.
    pub slot: usize,
}

/// Morph fraction at `pos` as numerator/denominator (0 at the bottom, 1 at the top).
fn morph_fraction(pos: i16, knot: Option<Knot>) -> (i32, i32) {
    let (pos, units) = (i32::from(pos), i32::from(UNITS));
    match knot {
        Some(Knot { pos: k, slot: 1 }) if k > 0 => (pos.min(i32::from(k)), i32::from(k)),
        Some(Knot { pos: k, slot: 0 }) if k < UNITS => ((pos - i32::from(k)).max(0), units - i32::from(k)),
        _ => (pos, units),
    }
}

/// Every macro's destinations and the two stored scenes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bank {
    pub dests: [Vec<Dest>; MACROS],
    pub scenes: [Option<Scene>; SCENES],
}

/// One default destination: voice (0-based) or [`GLOBAL`], param name, depth -1..1.
pub type DefaultDest = (usize, &'static str, f64);

const fn all(name: &'static str, depth: f64) -> [DefaultDest; VOICES] {
    [(0, name, depth), (1, name, depth), (2, name, depth), (3, name, depth)]
}

/// The approved defaults (V1 KICK, V2 TOM, V3 SNARE, V4 HAT); a test checks every name is known.
/// M5 DELAY THROW feeds the BBD through the global offsets (H18b).
pub const DEFAULTS: [[DefaultDest; MAX_DESTS]; MACROS] = [
    all("cut", 0.5),
    all("decay", 0.5),
    all("tune", 0.3),
    [(0, "drive", 0.6), (1, "drive", 0.6), (2, "p1", 0.5), (3, "p1", 0.5)],
    [(0, "send", 0.7), (2, "send", 0.7), (GLOBAL, "bbd_feedback", 0.4), (GLOBAL, "master_send", 0.5)],
    [(0, "p1", 0.5), (0, "p2", 0.5), (0, "decay", 0.4), (0, "drive", 0.5)],
    [(2, "p1", 0.5), (2, "decay", -0.4), (3, "decay", 0.6), (3, "cut", 0.4)],
];

/// Param names of a row: [`GLOBAL_PARAMS`] for [`GLOBAL`], else [`DESTS`].
fn names(row: usize) -> &'static [&'static str; DESTS.len()] {
    if row == GLOBAL { &GLOBAL_PARAMS } else { &DESTS }
}

fn d(&(voice, name, depth): &DefaultDest) -> Dest {
    // Never falls back for the shipped DEFAULTS (tested).
    let param = names(voice).iter().position(|p| *p == name).unwrap_or(0);
    #[allow(clippy::cast_possible_truncation)]
    let depth = (depth * f64::from(UNITS)).round() as i16;
    Dest { voice, param, depth }
}

impl Default for Bank {
    fn default() -> Self {
        Self { dests: DEFAULTS.map(|list| list.iter().map(d).collect()), scenes: [None; SCENES] }
    }
}

/// Result of touching a destination during ASSIGN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    /// Now the selected destination (added with depth 0 if new).
    Selected(Dest),
    Removed,
    /// Already four destinations.
    Full,
    /// SHIFT-touch on a destination the macro does not have.
    NotOn,
}

impl Bank {
    /// Touch of (`voice`, `param`) for macro `m`; SHIFT (`remove`) deletes it.
    pub fn touch(&mut self, m: usize, voice: usize, param: usize, remove: bool) -> Touch {
        let list = &mut self.dests[m];
        let at = list.iter().position(|t| t.voice == voice && t.param == param);
        match (at, remove) {
            (Some(i), true) => {
                list.remove(i);
                Touch::Removed
            }
            (None, true) => Touch::NotOn,
            (Some(i), false) => Touch::Selected(list[i]),
            (None, false) if list.len() >= MAX_DESTS => Touch::Full,
            (None, false) => {
                let new = Dest { voice, param, depth: 0 };
                list.push(new);
                Touch::Selected(new)
            }
        }
    }

    /// Turns the depth of (`voice`, `param`) on macro `m` by `delta` detents; the new destination.
    pub fn turn(&mut self, m: usize, voice: usize, param: usize, delta: i16) -> Option<Dest> {
        let t = self.dests[m].iter_mut().find(|t| t.voice == voice && t.param == param)?;
        t.depth = perform::relative(t.depth, delta);
        Some(*t)
    }

    /// Per-cell sum of `position × depth` (positions 0..=UNITS, 0 = neutral).
    pub fn contribution(&self, positions: &[i16; MACROS]) -> [[i32; DESTS.len()]; ROWS] {
        let mut out = [[0; DESTS.len()]; ROWS];
        for (list, &pos) in self.dests.iter().zip(positions) {
            for t in list {
                out[t.voice][t.param] += i32::from(pos) * i32::from(t.depth) / i32::from(UNITS);
            }
        }
        out
    }

    /// Per-cell part of SCENE MORPH at `pos` (0..=UNITS, 0 = neutral): `f × (B − A)`, zero
    /// unless both scenes are stored; the global row stays zero (scenes hold voices only). `f` runs 0..1 along fader 8: a straight line, or bent
    /// through `knot` after a capture between the ends (DECISIONS #18).
    pub fn scene_part(&self, pos: i16, knot: Option<Knot>) -> [[i32; DESTS.len()]; ROWS] {
        let mut out = [[0; DESTS.len()]; ROWS];
        let [Some(a), Some(b)] = &self.scenes else {
            return out;
        };
        let (num, den) = morph_fraction(pos, knot);
        for v in 0..VOICES {
            out[v] = std::array::from_fn(|p| num * (i32::from(b[v][p]) - i32::from(a[v][p])) / den);
        }
        out
    }

    /// The settings JSON (params by name, a global destination has no `voice`; scenes as unit
    /// rows in [`DESTS`] order).
    pub fn to_json(&self) -> Value {
        let row = |t: &Dest| {
            let name = names(t.voice)[t.param];
            if t.voice == GLOBAL {
                json!({"param": name, "depth": t.depth})
            } else {
                json!({"voice": t.voice + 1, "param": name, "depth": t.depth})
            }
        };
        json!({
            "version": BANK_VERSION,
            "macros": self.dests.iter().map(|l| l.iter().map(row).collect::<Vec<_>>()).collect::<Vec<_>>(),
            "scenes": self.scenes.iter().map(|s| s.map(|s| json!(s))).collect::<Vec<_>>(),
        })
    }

    /// Validates [`Bank::to_json`] output.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let lists = value["macros"].as_array().filter(|l| l.len() == MACROS).ok_or("need 7 macros")?;
        let mut bank = Self { dests: Default::default(), scenes: [None; SCENES] };
        match &value["scenes"] {
            Value::Null => {}
            Value::Array(list) if list.len() == SCENES => {
                for (slot, scene) in bank.scenes.iter_mut().zip(list) {
                    *slot = if scene.is_null() { None } else { Some(scene_from_json(scene)?) };
                }
            }
            _ => return Err("need 2 scenes".into()),
        }
        for (slot, list) in bank.dests.iter_mut().zip(lists) {
            let list = list.as_array().filter(|l| l.len() <= MAX_DESTS).ok_or("at most 4 destinations")?;
            for t in list {
                let voice = match &t["voice"] {
                    Value::Null => GLOBAL,
                    v => {
                        let v = v.as_u64().filter(|v| (1..=4).contains(v)).ok_or("voice 1-4")?;
                        usize::try_from(v - 1).map_err(|e| e.to_string())?
                    }
                };
                let param = names(voice).iter().position(|p| Some(*p) == t["param"].as_str()).ok_or("unknown param")?;
                let depth = t["depth"].as_i64().filter(|d| d.abs() <= i64::from(UNITS)).ok_or("depth out of range")?;
                if slot.iter().any(|o| o.voice == voice && o.param == param) {
                    return Err("duplicate destination".into());
                }
                slot.push(Dest { voice, param, depth: i16::try_from(depth).map_err(|e| e.to_string())? });
            }
        }
        Ok(bank)
    }
}

/// One scene: 4 voices of [`DESTS`]-length unit rows within -UNITS..=UNITS.
fn scene_from_json(value: &Value) -> Result<Scene, String> {
    let rows = value.as_array().filter(|r| r.len() == VOICES).ok_or("scene needs 4 voices")?;
    let mut scene = [Offsets::default(); VOICES];
    for (slot, row) in scene.iter_mut().zip(rows) {
        let row = row.as_array().filter(|r| r.len() == DESTS.len()).ok_or("scene row needs 8 params")?;
        for (unit, u) in slot.iter_mut().zip(row) {
            let u = u.as_i64().filter(|u| u.abs() <= i64::from(UNITS)).ok_or("scene offset out of range")?;
            *unit = i16::try_from(u).map_err(|e| e.to_string())?;
        }
    }
    Ok(scene)
}

/// Fader 8 touched or moved: which scenes are stored and the morph position.
pub fn scene_screen(scenes: &[Option<Scene>; SCENES], pos: i16) -> Screen {
    let mark = |s: &Option<Scene>| if s.is_some() { "SET" } else { "--" };
    Screen::Control {
        title: "SCENE A>B".to_owned(),
        param: format!("A {}  B {}", mark(&scenes[0]), mark(&scenes[1])),
        value: format!("{}%", i32::from(pos) * 100 / i32::from(UNITS)),
        hint: None,
        gauge: Some(Gauge::Bar(unit(pos))),
    }
}

/// Outside offsets plus our per-cell sums, clamped to -UNITS..=UNITS.
pub fn totals(manual: &Table, contribution: &[[i32; DESTS.len()]; ROWS]) -> Table {
    std::array::from_fn(|v| std::array::from_fn(|p| clamp(i32::from(manual[v][p]) + contribution[v][p])))
}

/// `units` clamped to -UNITS..=UNITS.
pub fn clamp(units: i32) -> i16 {
    i16::try_from(units.clamp(-i32::from(UNITS), i32::from(UNITS))).unwrap_or(0)
}

/// Bank stored in `dir`; defaults when missing or invalid.
pub fn load(dir: &Path) -> Bank {
    std::fs::read_to_string(dir.join(MACROS_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .and_then(|v| Bank::from_json(&v).ok())
        .unwrap_or_default()
}

/// Writes `bank` to `dir` atomically (tmp file + rename).
pub fn save(dir: &Path, bank: &Bank) -> Result<(), String> {
    let path = dir.join(MACROS_FILE);
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&tmp, bank.to_json().to_string()))
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn title(m: usize) -> String {
    format!("M{} {}", m + 1, NAMES[m])
}

/// A destination as `V2 TOM > TUNE` (`GLOBAL > FEEDBACK`).
pub fn dest_text(voice: usize, param: usize) -> String {
    if voice == GLOBAL {
        return format!("GLOBAL > {}", label(GLOBAL_PARAMS[param]));
    }
    format!("V{} {} > {}", voice + 1, VOICE_NAMES[voice], label(DESTS[param]))
}

/// A depth as a signed percent (`+12`).
pub fn depth_text(depth: i16) -> String {
    format!("{:+}", i32::from(depth) * 100 / i32::from(UNITS))
}

/// A touched or moved macro fader: name, position and destination count.
pub fn fader_screen(m: usize, position: i16, count: usize) -> Screen {
    Screen::Control {
        title: title(m),
        param: format!("{count} DEST"),
        value: format!("{}%", i32::from(position) * 100 / i32::from(UNITS)),
        hint: None,
        gauge: Some(Gauge::Bar(unit(position))),
    }
}

/// ASSIGN held: what to do next (`m` = the touched macro, if any).
pub fn assign_screen(m: Option<usize>) -> Screen {
    let (title, param) = match m {
        None => ("ASSIGN".to_owned(), "TOUCH MACRO FADER".to_owned()),
        Some(m) => (title(m), "TOUCH A KNOB".to_owned()),
    };
    Screen::Control { title, param, value: "SHIFT=DEL".to_owned(), hint: None, gauge: None }
}

/// The OLED after an ASSIGN touch or turn on macro `m`.
pub fn touch_screen(m: usize, voice: usize, param: usize, touch: Touch) -> Screen {
    let gauge = match touch {
        Touch::Selected(t) => Some(Gauge::Bipolar(unit(t.depth))),
        _ => None,
    };
    let value = match touch {
        Touch::Selected(t) => depth_text(t.depth),
        Touch::Removed => "REMOVED".to_owned(),
        Touch::Full => "4 DEST MAX".to_owned(),
        Touch::NotOn => "NOT ON".to_owned(),
    };
    Screen::Control { title: title(m), param: dest_text(voice, param), value, hint: None, gauge }
}

/// `units` as a fraction of [`UNITS`] for a gauge.
pub fn unit(units: i16) -> f32 {
    f32::from(units) / f32::from(UNITS)
}
