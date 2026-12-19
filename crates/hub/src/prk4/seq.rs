//! Pure SEQ page values: one voice's 16 steps and track settings as PRK-4 reports them (link
//! `pattern` event, PRK-4 panel form), PRK-4's step rules applied locally so our edits show at
//! once and match PRK-4's echo, and the link `step` / `track` requests. No I/O, so it is unit tested.

use serde_json::{Value, json};

use super::mapping::relative;
use super::routes::DESTS;

/// Steps per voice.
pub const STEPS: usize = 16;
/// Chance values in PRK-4's PROB cycle order.
pub const CHANCES: [f64; 5] = [1.0, 0.9, 0.5, 0.25, 0.1];
/// Highest ratchet count.
pub const MAX_RATCHET: u8 = 5;
/// ODDS choices after OFF: the panel's ODDS1 (1 of n) then ODDS2 (n-1 of n).
pub const ODDS: [(u8, u8); 8] = [(1, 2), (1, 3), (1, 4), (1, 8), (2, 3), (3, 4), (4, 5), (7, 8)];
/// PRK-4 `RATES` labels by index (panel `RATEL`): 0..3 divide, 4 = x1, 5..7 multiply.
pub const RATE_LABELS: [&str; 8] = ["/8", "/4", "/2", "/4/3", "x1", "x2", "x3/2", "x4"];
/// DIVIDE encoder ladder (rate indices, x1 first, slower to the right).
pub const DIVIDE: [usize; 5] = [4, 3, 2, 1, 0];
/// MULTIPLY encoder ladder (rate indices, x1 first, faster to the right).
pub const MULTIPLY: [usize; 4] = [4, 6, 5, 7];
/// GROOVE encoder ladder: off (PRK-4 index 4), then A, B, C, RND.
pub const GROOVES: [u8; 5] = [4, 0, 1, 2, 3];
/// GROOVE labels by PRK-4 index.
pub const GROOVE_LABELS: [&str; 5] = ["A", "B", "C", "RND", "OFF"];
/// PLAY MODE labels by PRK-4 index.
pub const DIR_LABELS: [&str; 4] = ["FWD", "BWD", "PP", "RND"];
/// Highest shuffle level.
pub const MAX_SHUFFLE: u8 = 15;

/// Lockable params in [`Step::locks`] order: the eight knobs ([`DESTS`]), PRK-4's engine locks
/// (`ENGINE_LOCKS` order), then the ALGO/MODE switch locks (positions 0..2 stored as numbers).
pub const LOCK_PARAMS: [&str; 16] =
    ["tune", "decay", "p1", "p2", "cut", "drive", "send", "level", "e", "f", "g", "h", "crush", "ring", "algo", "mode"];
/// Index of the first ALGO/MODE switch lock in [`LOCK_PARAMS`].
pub const SWITCH_LOCKS: usize = 14;

/// Index in [`LOCK_PARAMS`] of `base` (a voice param id without `_n`).
pub fn lock_index(base: &str) -> Option<usize> {
    LOCK_PARAMS.iter().position(|p| *p == base)
}

/// One step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub on: bool,
    pub accent: bool,
    pub prob: f64,
    pub ratchet: u8,
    pub cond: Option<(u8, u8)>,
    /// Locks in [`LOCK_PARAMS`] order.
    pub locks: [Option<f64>; LOCK_PARAMS.len()],
    /// PRK-4 reports a lock the link `step` request cannot write (`swl.vcf`): only `on:false`
    /// clears it, and copying this step could not be exact.
    pub fixed: bool,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            on: false,
            accent: false,
            prob: 1.0,
            ratchet: 1,
            cond: None,
            locks: [None; LOCK_PARAMS.len()],
            fixed: false,
        }
    }
}

/// One voice's row: track settings (PRK-4 panel indices) and steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub len: usize,
    pub dir: u8,
    pub rate: usize,
    pub groove: u8,
    pub shuffle: u8,
    pub steps: [Step; STEPS],
}

impl Default for Row {
    fn default() -> Self {
        Self { len: STEPS, dir: 0, rate: 4, groove: 4, shuffle: 0, steps: [Step::default(); STEPS] }
    }
}

/// A row-2 track setting on the SEQ page (encoder columns 1-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Len,
    Shuffle,
    Groove,
    Divide,
    Multiply,
    PlayMode,
}

impl Setting {
    /// Upper-case name, as the window labels the encoder.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Len => "LEN",
            Self::Shuffle => "SHUFFLE",
            Self::Groove => "GROOVE",
            Self::Divide => "DIVIDE",
            Self::Multiply => "MULTIPLY",
            Self::PlayMode => "PLAY MODE",
        }
    }
}

/// Row-2 settings by encoder column.
pub const SETTINGS: [Setting; 6] =
    [Setting::Len, Setting::Shuffle, Setting::Groove, Setting::Divide, Setting::Multiply, Setting::PlayMode];

/// A row-2 step option while steps are held (encoder columns 1-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepOption {
    Chance,
    Ratchet,
    Odds,
}

/// Held-step row-2 options by encoder column.
pub const STEP_OPTIONS: [StepOption; 3] = [StepOption::Chance, StepOption::Ratchet, StepOption::Odds];

/// `index` moved by `dir` within `0..len`, clamped.
fn nudge(index: usize, dir: i32, len: usize) -> usize {
    let max = i64::try_from(len.saturating_sub(1)).unwrap_or(0);
    let next = (i64::try_from(index).unwrap_or(0) + i64::from(dir)).clamp(0, max);
    usize::try_from(next).unwrap_or(0)
}

/// A value rounded to f32, as PRK-4 stores and echoes it.
#[allow(clippy::cast_possible_truncation)]
fn as_stored(v: f64) -> f64 {
    f64::from(v as f32)
}

impl Step {
    /// Trig toggled: off resets the whole step (PRK-4 and panel rule).
    #[must_use]
    pub fn toggled(self) -> Self {
        if self.on { Self::default() } else { Self { on: true, ..self } }
    }

    /// Accent toggled; accent on also turns the trig on.
    #[must_use]
    pub fn accent_toggled(self) -> Self {
        let accent = !self.accent;
        Self { accent, on: self.on || accent, ..self }
    }

    /// Option `option` moved one notch by `dir`.
    #[must_use]
    pub fn with_option(self, option: StepOption, dir: i32) -> Self {
        match option {
            StepOption::Chance => {
                let i = CHANCES.iter().position(|c| (c - self.prob).abs() < 1e-6).unwrap_or(0);
                let prob = CHANCES[nudge(i, dir, CHANCES.len())];
                // Setting a chance turns the trig on (panel cycleProb rule).
                Self { prob, on: true, cond: if prob < 1.0 { None } else { self.cond }, ..self }
            }
            StepOption::Ratchet => {
                let ratchet = nudge(usize::from(self.ratchet.max(1) - 1), dir, usize::from(MAX_RATCHET)) + 1;
                Self { ratchet: u8::try_from(ratchet).unwrap_or(1), ..self }
            }
            StepOption::Odds => {
                let i = self.cond.and_then(|c| ODDS.iter().position(|o| *o == c)).map_or(0, |i| i + 1);
                let cond = nudge(i, dir, ODDS.len() + 1).checked_sub(1).map(|i| ODDS[i]);
                Self { cond, prob: if cond.is_some() { 1.0 } else { self.prob }, ..self }
            }
        }
    }

    /// Lock `param` (index into [`DESTS`]) moved by `delta` detents from the lock or `base`.
    #[must_use]
    pub fn with_lock_turned(self, param: usize, delta: i16, base: f64) -> Self {
        let mut locks = self.locks;
        if let Some(slot) = locks.get_mut(param) {
            *slot = Some(as_stored(relative(slot.unwrap_or(base), delta)));
        }
        Self { locks, ..self }
    }

    /// Lock `param` set to `value` (stored as PRK-4 echoes it).
    #[must_use]
    pub fn with_lock(self, param: usize, value: f64) -> Self {
        let mut locks = self.locks;
        if let Some(slot) = locks.get_mut(param) {
            *slot = Some(as_stored(value));
        }
        Self { locks, ..self }
    }

    /// Lock `param` removed.
    #[must_use]
    pub fn without_lock(self, param: usize) -> Self {
        let mut locks = self.locks;
        if let Some(slot) = locks.get_mut(param) {
            *slot = None;
        }
        Self { locks, ..self }
    }

    /// OLED text of an option (`CHANCE 50%`, `RATCHET 3`, `ODDS 1:4`).
    pub fn option_label(self, option: StepOption) -> String {
        match option {
            #[allow(clippy::cast_possible_truncation)]
            StepOption::Chance => format!("CHANCE {}%", (self.prob * 100.0).round() as i32),
            StepOption::Ratchet => format!("RATCHET {}", self.ratchet),
            StepOption::Odds => self.cond.map_or_else(|| "ODDS OFF".to_owned(), |(a, b)| format!("ODDS {a}:{b}")),
        }
    }

    /// All locks removed, the trig and its options kept.
    #[must_use]
    pub fn without_locks(self) -> Self {
        Self { locks: [None; LOCK_PARAMS.len()], fixed: false, ..self }
    }

    /// Whether the step has any lock.
    pub fn has_locks(self) -> bool {
        self.fixed || self.locks.iter().any(Option::is_some)
    }

    /// The link `step` requests turning `old` into `self`: one per lock (a request carries one),
    /// after the trig fields. A step with an unwritable lock ([`Self::fixed`]) is reset with
    /// `on:false` first, so the result is exact.
    pub fn requests(self, old: Self, voice: usize, step: usize) -> Vec<Value> {
        let mut out = Vec::new();
        let mut cur = old;
        // The PRK-4 panel can lock VCF on a held step whose trig is off (panel.html `swLock`), so a
        // fixed step is reset whether or not its trig is on.
        if (old.on && !self.on) || (old.fixed && !self.fixed) {
            out.push(json!({"type": "step", "voice": voice + 1, "step": step + 1, "on": false}));
            cur = Self::default();
        }
        let fields = Self { locks: cur.locks, ..self };
        if fields != cur {
            out.push(fields.request(cur, voice, step));
            cur = fields;
        }
        for i in 0..LOCK_PARAMS.len() {
            if self.locks[i] != cur.locks[i] {
                let mut next = cur;
                next.locks[i] = self.locks[i];
                out.push(next.request(cur, voice, step));
                cur = next;
            }
        }
        out
    }

    /// The link `step` request turning `old` into `self` (only the fields that differ).
    pub fn request(self, old: Self, voice: usize, step: usize) -> Value {
        // Turning a trig off resets the step on PRK-4, so the other fields are sent unless it is off now.
        let keep = self.on || !old.on;
        let mut req = json!({"type": "step", "voice": voice + 1, "step": step + 1});
        if self.on != old.on {
            req["on"] = json!(self.on);
        }
        if self.accent != old.accent {
            req["accent"] = json!(self.accent);
        }
        if self.prob != old.prob && keep {
            req["prob"] = json!(self.prob);
        }
        if self.ratchet != old.ratchet && keep {
            req["ratchet"] = json!(self.ratchet);
        }
        if self.cond != old.cond && keep {
            req["cond"] = self.cond.map_or(Value::Null, |(a, b)| json!([a, b]));
        }
        if let Some(i) = (0..LOCK_PARAMS.len()).find(|&i| self.locks[i] != old.locks[i] && keep) {
            // ALGO/MODE locks are positions: PRK-4 wants a whole number.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let value = match self.locks[i] {
                Some(v) if i >= SWITCH_LOCKS => json!(v.round() as u8),
                v => json!(v),
            };
            req["lock"] = json!({"param": LOCK_PARAMS[i], "value": value});
        }
        req
    }
}

impl Row {
    /// Setting `setting` moved one notch by `dir`.
    #[must_use]
    pub fn with_setting(self, setting: Setting, dir: i32) -> Self {
        let ladder = |ladder: &[usize], rate: usize| {
            let i = ladder.iter().position(|r| *r == rate).unwrap_or(0);
            ladder[nudge(i, dir, ladder.len())]
        };
        match setting {
            Setting::Len => Self { len: nudge(self.len.max(1) - 1, dir, STEPS) + 1, ..self },
            Setting::Shuffle => {
                let shuffle = nudge(usize::from(self.shuffle), dir, usize::from(MAX_SHUFFLE) + 1);
                Self { shuffle: u8::try_from(shuffle).unwrap_or(0), ..self }
            }
            Setting::Groove => {
                let i = GROOVES.iter().position(|g| *g == self.groove).unwrap_or(0);
                Self { groove: GROOVES[nudge(i, dir, GROOVES.len())], ..self }
            }
            Setting::Divide => Self { rate: ladder(&DIVIDE, self.rate), ..self },
            Setting::Multiply => Self { rate: ladder(&MULTIPLY, self.rate), ..self },
            Setting::PlayMode => {
                let dir = nudge(usize::from(self.dir), dir, DIR_LABELS.len());
                Self { dir: u8::try_from(dir).unwrap_or(0), ..self }
            }
        }
    }

    /// OLED text of a setting (`LEN 16`, `DIVIDE /2`).
    pub fn setting_label(&self, setting: Setting) -> String {
        let rate = RATE_LABELS.get(self.rate).copied().unwrap_or("?");
        match setting {
            Setting::Len => format!("LEN {}", self.len),
            Setting::Shuffle => format!("SHUFFLE {}", self.shuffle),
            Setting::Groove => format!("GROOVE {}", GROOVE_LABELS.get(usize::from(self.groove)).unwrap_or(&"?")),
            Setting::Divide | Setting::Multiply => format!("RATE {rate}"),
            Setting::PlayMode => format!("PLAY {}", DIR_LABELS.get(usize::from(self.dir)).unwrap_or(&"?")),
        }
    }

    /// Whether `setting`'s LED is lit (DIVIDE/MULTIPLY only when the rate is on their side of x1).
    pub fn setting_active(&self, setting: Setting) -> bool {
        match setting {
            Setting::Divide => DIVIDE[1..].contains(&self.rate),
            Setting::Multiply => MULTIPLY[1..].contains(&self.rate),
            Setting::Groove => self.groove != 4,
            Setting::Shuffle => self.shuffle > 0,
            Setting::Len => self.len < STEPS,
            Setting::PlayMode => self.dir != 0,
        }
    }

    /// The link `track` request turning `old`'s settings into this row's on `voice` (0-based): only
    /// the changed fields, so a notch here never overwrites a panel change to another setting.
    pub fn track_request(&self, old: &Self, voice: usize) -> Value {
        let mut req = json!({"type": "track", "voice": voice + 1});
        if self.len != old.len {
            req["len"] = json!(self.len);
        }
        if self.dir != old.dir {
            req["dir"] = json!(self.dir);
        }
        if self.rate != old.rate {
            req["rate"] = json!(self.rate);
        }
        if self.groove != old.groove {
            req["groove"] = json!(self.groove);
        }
        if self.shuffle != old.shuffle {
            req["shuffle"] = json!(self.shuffle);
        }
        req
    }
}

/// Voice (0-based) and row of a `pattern` event; `None` if malformed.
pub fn parse(frame: &Value) -> Option<(usize, Row)> {
    let voice = usize::try_from(frame["voice"].as_u64()?).ok()?.checked_sub(1)?;
    let t = &frame["track"];
    let small = |v: &Value| v.as_u64().and_then(|n| u8::try_from(n).ok());
    let len = usize::try_from(t["len"].as_u64()?).ok().filter(|l| (1..=STEPS).contains(l))?;
    let rate = usize::try_from(t["rate"].as_u64()?).ok().filter(|r| *r < RATE_LABELS.len())?;
    let list = t["steps"].as_array().filter(|s| s.len() == STEPS)?;
    let mut steps = [Step::default(); STEPS];
    for (slot, s) in steps.iter_mut().zip(list) {
        let cond = match &s["cond"] {
            Value::Null => None,
            c => Some((small(&c[0])?, small(&c[1])?)),
        };
        let mut locks = [None; LOCK_PARAMS.len()];
        for (i, name) in LOCK_PARAMS.iter().enumerate() {
            let value = match i {
                _ if i < DESTS.len() => s["locks"].get(*name),
                _ if i < SWITCH_LOCKS => s["eng"].get(i - DESTS.len()),
                _ => s["swl"].get(*name),
            };
            // PRK-4 echoes its f32 as the shortest decimal (0.8): round it like our targets.
            locks[i] = value.and_then(Value::as_f64).map(as_stored);
        }
        *slot = Step {
            on: s["on"].as_bool()?,
            accent: s["acc"].as_bool()?,
            prob: s["prob"].as_f64()?,
            ratchet: small(&s["rat"])?,
            cond,
            locks,
            fixed: s["swl"].get("vcf").is_some_and(|v| !v.is_null()),
        };
    }
    let row =
        Row { len, dir: small(&t["dir"])?, rate, groove: small(&t["groove"])?, shuffle: small(&t["shuffle"])?, steps };
    Some((voice, row))
}
