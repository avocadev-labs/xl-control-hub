//! `Prk4Profile`: the PRK-4 SOUND, ENGINE, MIXER, MOD, SEQ, PERFORM and MASTER FX pages (docs/MIDI_CHART.md). All four voices at once, two columns
//! each. Values live in PRK-4 and come back over the link, so mouse, automation and preset changes
//! update LEDs, OLED and fader takeover targets. The runner moves link traffic through a
//! [`LinkBridge`]; the mapping math is in [`mapping`].

pub mod control_all;
pub mod gfx;
pub mod labels;
pub mod macros;
pub mod mapping;
pub mod mod_hold;
pub mod mutes;
pub mod offsets;
pub mod pending;
pub mod perform;
pub mod routes;
pub mod screen;
pub mod seq;
mod seq_clip;
pub mod seq_page;
pub mod status;
pub mod view;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use avocado_display::canvas::Canvas;
use avocado_hal::{Bitmap, ControlId, InputEvent, Nav, Rgb};
use serde_json::{Value, json};

use crate::config::{KNOB_LED_FLOOR, OLED_OVERLAY_HOLD, PAGE_BANNER_HOLD, PRK4_PENDING_SET, TOUCH_STALE, TRIG_FLASH};
use crate::profile::{Action, Profile};
use control_all::{ControlAll, Press};
use gfx::FilterKind;
use labels::Labels;
use macros::{Bank, MACROS, Touch};
use mapping::{
    ENCODER_STEP, ENGINE, LFO_COLOUR, MASTER_COLOUR, MIXER, MOD, MasterButton, PAGES, PERFORM, RouteControl, SEQ,
    SOUND, Takeover, Target, VOICE_COLOURS, VOICES, VoiceButton, is_global, is_switch, label, master_button, position,
    relative, route_control, step_param, target, voice_button, voice_of, voice_of_param,
};
use mutes::{Flags, MuteState};
use offsets::OffsetState;
use pending::Reported;
use perform::{FaderControl, GLOBAL, Offsets, PerformControl, ROWS, Table, UNITS};
use routes::Route;
use screen::{Gauge, Screen, Strip};
use seq_page::SeqPage;

/// Link values this close to a pending set count as its echo (one encoder step is 1/128).
/// Exact echo matching relies on PRK-4's params having no `step_size`/skew (PRK-4 `params.rs`), so
/// PRK-4 stores our value unchanged; revisit if one is added.
const ECHO_EPSILON: f64 = 1e-4;

/// Link traffic between the runner (which owns the `LinkService`) and the profile.
#[derive(Debug, Default)]
pub struct LinkBridge {
    incoming: Vec<Value>,
    sets: Vec<(String, f64)>,
    gets: Vec<String>,
    requests: Vec<Value>,
    relist: bool,
    reconnected: bool,
    reload_macros: bool,
}

/// The bridge shared by the runner and the profile (both on the controller thread).
pub type SharedBridge = Rc<RefCell<LinkBridge>>;

impl LinkBridge {
    /// A link reply or event (`params`, `value`, `changed`, `preset`) for the profile.
    pub fn push(&mut self, frame: Value) {
        self.incoming.push(frame);
    }

    /// Sets to send, one per parameter (latest value wins).
    pub fn take_sets(&mut self) -> Vec<(String, f64)> {
        std::mem::take(&mut self.sets)
    }

    /// Params whose display text should be read again (`get`) after PRK-4 applied our set.
    pub fn take_gets(&mut self) -> Vec<String> {
        std::mem::take(&mut self.gets)
    }

    /// Other requests to send in order (`mute`, `route`, `trig`).
    pub fn take_requests(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.requests)
    }

    /// True once after a `preset` event: the runner should send `list` again.
    pub fn take_relist(&mut self) -> bool {
        std::mem::take(&mut self.relist)
    }

    /// A new connection (reconnect or another instance picked): state learned from the old one
    /// is dropped, and so are frames still queued from the old connection (updates arrive in order
    /// on one channel, so everything queued before this belongs to the old one).
    pub fn reconnected(&mut self) {
        self.reconnected = true;
        self.incoming.clear();
    }

    /// The macro file changed on disk (settings import): the profile reloads it at its next tick,
    /// so a later ASSIGN saves the imported bank, not the stale one in memory.
    pub fn reload_macros(&mut self) {
        self.reload_macros = true;
    }

    /// Frames pushed since the last call (for profiles outside this module, e.g. DFAM).
    pub fn take_incoming(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.incoming)
    }

    /// True once after [`Self::reconnected`].
    pub fn take_reconnected(&mut self) -> bool {
        std::mem::take(&mut self.reconnected)
    }

    /// Queues a `get` (the param's display text after a `changed`).
    pub fn queue_get(&mut self, id: &str) {
        self.gets.push(id.to_owned());
    }

    /// Asks the runner to send `list` again (a profile saw a `preset` event).
    pub fn queue_relist(&mut self) {
        self.relist = true;
    }

    /// Queues another request (`trig`), sent in order.
    pub fn queue_request(&mut self, request: Value) {
        self.requests.push(request);
    }

    /// Queues a `set` (latest value per id wins).
    pub fn queue_set(&mut self, id: &str, value: f64) {
        match self.sets.iter_mut().find(|(other, _)| other == id) {
            Some(entry) => entry.1 = value,
            None => self.sets.push((id.to_owned(), value)),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Param {
    value: f64,
    text: Option<String>,
    steps: Option<usize>,
}

impl Param {
    /// The graphic for this param: a filter icon for the VCF type, a bar for continuous values.
    fn gauge(&self, id: &str) -> Option<Gauge> {
        let filter = self.text.as_deref().filter(|_| id.starts_with("filter")).and_then(FilterKind::from_text);
        #[allow(clippy::cast_possible_truncation)]
        filter.map(Gauge::Filter).or_else(|| self.steps.is_none().then_some(Gauge::Bar(self.value as f32)))
    }

    /// PRK-4's display text, or a stand-in while only the value is known (after `changed`).
    fn shown(&self) -> String {
        match (&self.text, self.steps) {
            (Some(text), _) => text.clone(),
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            (None, Some(steps)) => ((self.value * steps as f64).round() as usize + 1).to_string(),
            #[allow(clippy::cast_possible_truncation)]
            (None, None) => format!("{}%", (self.value * 100.0).round() as i32),
        }
    }
}

/// See the module documentation.
pub struct Prk4Profile {
    bridge: SharedBridge,
    params: HashMap<String, Param>,
    /// Our own sets PRK-4 has not confirmed yet: value and when it was set.
    pending: HashMap<String, (f64, Instant)>,
    faders: [Takeover; VOICES * 2],
    /// The held voice and steps the faders last caught against: a change makes them catch again.
    fader_held: Option<(usize, Vec<usize>)>,
    page: usize,
    shift: bool,
    now: Option<Instant>,
    /// The control shown on the OLED, its param, and until when (`None` while it is touched).
    overlay: Option<(ControlId, String, Option<Instant>)>,
    /// The encoder or fader being touched.
    touched: Option<ControlId>,
    /// Last touch or move of `touched`; a lost touch-off must not pin the overlay forever.
    touched_at: Option<Instant>,
    /// A short overlay ("V2 MUTE ON", an offset bar) and until when it shows.
    message: Option<(Screen, Instant)>,
    mutes: MuteState,
    /// LFO route per voice (MOD page); unknown until PRK-4 sends `routes`.
    routes: Reported<Route>,
    /// PERFORM offsets per voice; unknown until PRK-4 sends `offsets`.
    offsets: OffsetState,
    trig_until: [Option<Instant>; VOICES],
    banner_until: Option<Instant>,
    /// SEQ page: steps of the selected voice.
    seq: SeqPage,
    /// Solo/Arm held (MOD gesture, H13): the voice/destination warned about, and what the OLED shows.
    mod_hold: Option<(Option<(usize, usize)>, Screen)>,
    /// Per-ALGO/MODE control names (E3); generic names until PRK-4 sends them.
    labels: Labels,
    /// CONTROL ALL on Mute/Select (H14), and its OLED picture (until when, `None` while held).
    all: ControlAll,
    all_screen: Option<(Screen, Option<Instant>)>,
    /// Macro assignments (H15) and the folder they are saved in (`None` in tests: not saved).
    bank: Bank,
    store: Option<PathBuf>,
    /// Macro fader positions, 0..=UNITS (0 = neutral); temporary, never saved.
    macro_pos: [i16; MACROS],
    /// SCENE MORPH fader position, 0..=UNITS (0 = neutral = scene A); temporary, never saved.
    scene_pos: i16,
    /// Manual PERFORM offsets (encoders, SHIFT faders); PRK-4 gets these plus the macro sums.
    /// Unclamped (i32): clamping here would lose what saturation hides, so only `want` clamps.
    manual: [[i32; routes::DESTS.len()]; ROWS],
    /// SCENE MORPH bend after a capture between the ends of fader 8.
    scene_knot: Option<macros::Knot>,
    /// Offsets set outside the Hub (PRK-4's own PERFORM panel, another source): kept under ours
    /// and restored on neutral.
    base: Table,
    /// Our part of what PRK-4 holds (last sent total minus `base`); neutral undoes only this.
    ours: Table,
    /// PRK-4's last `status` (tempo, playing); `None` from an older PRK-4 or before the first.
    status: Option<status::Status>,
    /// Play state we requested that no `status` has confirmed yet; a quick second press toggles from it.
    pending_play: Option<bool>,
    assign: Option<Assign>,
}

/// SHIFT + Solo/Arm held (ASSIGN, H15).
struct Assign {
    /// The touched macro fader.
    macro_index: Option<usize>,
    /// The touched destination (voice, `DESTS` index).
    dest: Option<(usize, usize)>,
    screen: Screen,
    /// The bank changed (saved on release).
    changed: bool,
}

impl Prk4Profile {
    /// A profile talking to PRK-4 through `bridge`.
    pub fn new(bridge: SharedBridge) -> Self {
        Self {
            bridge,
            params: HashMap::new(),
            pending: HashMap::new(),
            faders: [Takeover::default(); VOICES * 2],
            fader_held: None,
            page: 0,
            shift: false,
            now: None,
            overlay: None,
            touched: None,
            touched_at: None,
            message: None,
            mutes: MuteState::default(),
            routes: Reported::default(),
            offsets: OffsetState::default(),
            trig_until: [None; VOICES],
            banner_until: None,
            seq: SeqPage::default(),
            mod_hold: None,
            labels: Labels::default(),
            all: ControlAll::default(),
            all_screen: None,
            bank: Bank::default(),
            store: None,
            macro_pos: [0; MACROS],
            scene_pos: 0,
            manual: [[0; routes::DESTS.len()]; ROWS],
            scene_knot: None,
            base: [Offsets::default(); ROWS],
            ours: [Offsets::default(); ROWS],
            status: None,
            pending_play: None,
            assign: None,
        }
    }

    /// Loads the macro assignments from the support folder `dir` and saves changes there.
    #[must_use]
    pub fn with_store(mut self, dir: &Path) -> Self {
        self.bank = macros::load(dir);
        self.store = Some(dir.to_owned());
        self
    }

    fn value(&self, id: &str) -> Option<f64> {
        self.params.get(id).map(|p| p.value)
    }

    fn apply_frame(&mut self, frame: &Value) {
        match frame["type"].as_str() {
            Some("params") => {
                // The full list is authoritative (e.g. the relist after a preset): no echoes to wait for.
                self.pending.clear();
                for p in frame["params"].as_array().into_iter().flatten() {
                    self.update(p);
                }
            }
            Some("value" | "changed") => self.update(frame),
            Some("mutes") => {
                if let Some(on) = flags(&frame["on"]) {
                    self.mutes.report(on);
                }
            }
            Some("routes") => {
                if let Some(routes) = routes::parse(&frame["routes"]) {
                    self.routes.report(routes);
                }
            }
            Some("offsets") => {
                if let Some(values) = perform::parse_frame(frame) {
                    let reported = self.offsets.report(values);
                    // Late confirmations first: their `ours` must be restored before `base` is
                    // derived, so our send stays out of the outside base.
                    if let Some(cells) = reported.late {
                        self.offsets_confirmed_late(&cells);
                    }
                    if reported.moved {
                        self.offsets_moved();
                    }
                }
            }
            Some("status") => {
                self.status = status::parse(frame);
                self.pending_play = None;
            }
            Some("pattern") => self.seq.report_row(frame),
            Some("labels") => self.labels.report(frame),
            Some("playhead") => self.seq.report_playhead(frame),
            Some("error") => {
                let request = &frame["request"];
                if matches!(request["type"].as_str(), Some("transport" | "tap")) {
                    self.say("HOST TRANSPORT".to_owned());
                    return;
                }
                if request["type"] == "offset" && request["voice"].is_null() {
                    if self.offset_refused(GLOBAL, request) {
                        self.offsets_reverted();
                    }
                    return;
                }
                if request["type"] == "offset_reset" && request["voice"].is_null() {
                    if (0..ROWS).fold(false, |any, v| self.offsets.refused(v) | any) {
                        self.offsets_reverted();
                    }
                    return;
                }
                let voice = request["voice"].as_u64().and_then(|v| usize::try_from(v).ok());
                let Some(v) = voice.and_then(|v| v.checked_sub(1)) else {
                    return;
                };
                match request["type"].as_str() {
                    Some("mute") => self.mutes.refused(v),
                    Some("route") => {
                        self.routes.refused(v);
                    }
                    Some("step" | "track") => self.seq.refused(v),
                    Some("offset") if self.offset_refused(v, request) => self.offsets_reverted(),
                    Some("offset_reset") if self.offsets.refused(v) => self.offsets_reverted(),
                    _ => {}
                }
            }
            Some("preset") => {
                self.mutes.end_solo();
                // PRK-4 sends no `changed` for a preset load, so pending sets must not mask its values.
                self.pending.clear();
                let mut bridge = self.bridge.borrow_mut();
                // Sets queued before the load would overwrite the preset's values (#2).
                bridge.sets.clear();
                bridge.relist = true;
                drop(bridge);
                // New values: shadows from the old preset would jump them.
                self.all.reset();
                self.all_screen = None;
                self.neutral_macros();
            }
            _ => {}
        }
    }

    /// Takes one parameter's `value` (and `text`, `steps` when present) from the link. While one of
    /// our sets is pending, differing values are stale (sent before PRK-4 applied it) and ignored; the
    /// matching one confirms it. Only external values move the fader takeover.
    fn update(&mut self, frame: &Value) {
        let (Some(id), Some(value)) = (frame["id"].as_str(), frame["value"].as_f64()) else {
            return;
        };
        let text = frame["text"].as_str().map(str::to_owned);
        let echo = match self.pending_set(id) {
            Some(pending) if (pending - value).abs() > ECHO_EPSILON => return,
            Some(_) => {
                self.pending.remove(id);
                if text.is_none() {
                    self.bridge.borrow_mut().gets.push(id.to_owned());
                }
                true
            }
            None => false,
        };
        let param = self.params.entry(id.to_owned()).or_default();
        param.value = value;
        if text.is_some() || !echo {
            param.text = text;
        }
        if let Some(steps) = frame["steps"].as_u64() {
            param.steps = usize::try_from(steps).ok();
        }
        if !echo {
            self.fader_param_moved(id, value);
        }
    }

    /// The value of our unconfirmed set of `id`, dropping it once it is older than the pending window.
    fn pending_set(&mut self, id: &str) -> Option<f64> {
        let (value, at) = *self.pending.get(id)?;
        if self.now.is_some_and(|now| now.duration_since(at) >= PRK4_PENDING_SET) {
            self.pending.remove(id);
            return None;
        }
        Some(value)
    }

    fn fader_param_moved(&mut self, id: &str, value: f64) {
        for (col, takeover) in self.faders.iter_mut().enumerate() {
            let fader = u8::try_from(col).ok().map(ControlId::Fader);
            if fader.and_then(|f| target(self.page, f, false)).is_some_and(|t| t.param() == id) {
                takeover.param_moved(value);
            }
        }
    }

    /// Changes `id` locally (so LEDs and further turns follow at once), marks it pending and queues
    /// the set. The last text stays shown until PRK-4's confirmed text arrives. A set equal to the
    /// known value is dropped: PRK-4 would send no `changed`, so it would sit pending and mask
    /// external values.
    fn set(&mut self, id: &str, value: f64) {
        if let Some(param) = self.params.get_mut(id) {
            if (param.value - value).abs() <= ECHO_EPSILON {
                return;
            }
            param.value = value;
        }
        if let Some(now) = self.now {
            self.pending.insert(id.to_owned(), (value, now));
        }
        self.bridge.borrow_mut().queue_set(id, value);
    }

    /// OLED name of `id`: PRK-4's name for the voice's ALGO/MODE (a held step's locked ones),
    /// the generic name before any arrived, `None` when PRK-4 has no name (the control is dark).
    fn param_name(&self, id: &str) -> Option<String> {
        let named = voice_of_param(id)
            .zip(id.rsplit_once('_'))
            .and_then(|(voice, (base, _))| self.labels.name(voice, base, self.switch_locks(voice)));
        match named {
            Some(name) => name.map(str::to_owned),
            None => Some(label(id).to_owned()),
        }
    }

    /// ALGO and MODE locked on voice `voice`'s held step, if any.
    fn switch_locks(&self, voice: usize) -> [Option<usize>; 2] {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pos = |i: usize| self.seq.held_lock(voice, seq::SWITCH_LOCKS + i).map(|p| p.round() as usize);
        [pos(0), pos(1)]
    }

    /// Lock index of `id` when it belongs to the held steps' voice on SOUND/ENGINE (E3).
    fn lock_target(&self, id: &str) -> Option<(usize, usize)> {
        if !matches!(self.page, SOUND | ENGINE) {
            return None;
        }
        let (voice, _) = self.seq.held()?;
        let (base, _) = id.rsplit_once('_')?;
        (voice_of_param(id) == Some(voice)).then_some(())?;
        Some((voice, seq::lock_index(base)?))
    }

    /// A SOUND/ENGINE control on the held steps' voice: writes `value` (`None` = Shift clear)
    /// as their lock and shows it. `value` gets the current lock or base value.
    fn edit_lock(&mut self, control: ControlId, id: &str, value: impl Fn(f64) -> f64) -> bool {
        let Some((voice, index)) = self.lock_target(id) else {
            return false;
        };
        let held = self.seq.held().map(|(_, h)| h.to_vec()).unwrap_or_default();
        // Switch locks are positions; the base value is normalized.
        let unlocked = self.params.get(id).map(|p| match p.steps {
            #[allow(clippy::cast_precision_loss)]
            Some(steps) if index >= seq::SWITCH_LOCKS => position(p.value, steps) as f64,
            _ => p.value,
        });
        let base = self.seq.held_lock(voice, index).or(unlocked).unwrap_or(0.0);
        let shift = self.shift;
        let next = value(base);
        self.edit_voice_steps(voice, &held, |s| if shift { s.without_lock(index) } else { s.with_lock(index, next) });
        self.show(control, id);
        true
    }

    /// The value a fader on `id` must catch while a step is held: the first held step's lock,
    /// else the base value. `None` when `id` is not a lock target.
    fn lock_catch_value(&self, id: &str) -> Option<f64> {
        let (voice, index) = self.lock_target(id)?;
        self.seq.held_lock(voice, index).or_else(|| self.value(id))
    }

    /// The held set changed (or the hold ended): every fader must catch again (issue #10).
    fn sync_fader_hold(&mut self) {
        let held = self.seq.held().map(|(v, h)| (v, h.to_vec()));
        if held != self.fader_held {
            self.faders.iter_mut().for_each(Takeover::reset);
            self.fader_held = held;
        }
    }

    fn show(&mut self, control: ControlId, param: &str) {
        if let Some(now) = self.now {
            let until = (self.touched != Some(control)).then_some(now + OLED_OVERLAY_HOLD);
            self.overlay = Some((control, param.to_owned(), until));
            self.message = None;
            if self.touched == Some(control) {
                self.touched_at = Some(now);
            }
        }
    }

    /// SHIFT switches PERFORM faders between macros and TUNE/DECAY offsets: they must catch again.
    fn set_shift(&mut self, on: bool) {
        self.shift = on;
        if self.page == PERFORM {
            self.faders.iter_mut().for_each(Takeover::reset);
        }
    }

    fn say(&mut self, text: String) {
        self.show_message(Screen::Message(text));
    }

    /// Shows `screen` like a message, for `OLED_OVERLAY_HOLD`.
    fn show_message(&mut self, screen: Screen) {
        if let Some(now) = self.now {
            self.message = Some((screen, now + OLED_OVERLAY_HOLD));
            self.overlay = None;
        }
    }

    /// MUTE, TRIG, SOLO. Ignored until PRK-4 reported its mutes (an older PRK-4 never does).
    fn on_voice_button(&mut self, voice: usize, button: VoiceButton) {
        let (true, Some(now)) = (self.mutes.known(), self.now) else {
            return;
        };
        let requests = match button {
            VoiceButton::Trig => {
                self.trig_until[voice] = self.now.map(|now| now + TRIG_FLASH);
                self.bridge.borrow_mut().requests.push(json!({"type": "trig", "voice": voice + 1, "velocity": 1.0}));
                return;
            }
            VoiceButton::Mute => {
                let requests = self.mutes.toggle_mute(voice, now);
                let state = if self.mutes.muted(voice) { "ON" } else { "OFF" };
                self.say(format!("V{} MUTE {state}", voice + 1));
                requests
            }
            VoiceButton::Solo => {
                let requests = self.mutes.toggle_solo(voice, now);
                let state = if self.mutes.solo() == Some(voice) { "ON" } else { "OFF" };
                self.say(format!("V{} SOLO {state}", voice + 1));
                requests
            }
            VoiceButton::MuteAll => {
                let requests = self.mutes.toggle_all(now);
                let state = if self.mutes.all_muted() { "ON" } else { "OFF" };
                self.say(format!("ALL MUTE {state}"));
                requests
            }
            VoiceButton::SoloClear => {
                if self.mutes.solo().is_some() {
                    self.say("SOLO CLEAR".to_owned());
                }
                self.mutes.clear_solo(now)
            }
        };
        let mut bridge = self.bridge.borrow_mut();
        for (k, on) in requests {
            bridge.requests.push(json!({"type": "mute", "voice": k + 1, "on": on}));
        }
    }

    /// PRK-4 refused our `offset` `request` for row `row`: reverts the cell its `param` names, or
    /// the whole row when the echo names none we know; `true` if something was reverted.
    fn offset_refused(&mut self, row: usize, request: &Value) -> bool {
        let param = request["param"].as_str();
        match (0..routes::DESTS.len()).find(|&p| Some(perform::param_name(row, p)) == param) {
            Some(p) => self.offsets.refused_cell(row, p),
            None => self.offsets.refused(row),
        }
    }

    /// MASTER FX MUTE all / Unmute all. Ignored until PRK-4 reported its mutes.
    fn on_master_button(&mut self, button: MasterButton) {
        let (true, Some(now)) = (self.mutes.known(), self.now) else {
            return;
        };
        let on = button == MasterButton::MuteAll;
        let requests = self.mutes.set_all(on, now);
        if !requests.is_empty() {
            self.say(if on { "ALL MUTE ON" } else { "ALL MUTE OFF" }.to_owned());
        }
        let mut bridge = self.bridge.borrow_mut();
        for (k, on) in requests {
            bridge.requests.push(json!({"type": "mute", "voice": k + 1, "on": on}));
        }
    }

    /// MASTER FX mute button LEDs: dark until PRK-4 reported mutes; MUTE all lit while all are
    /// muted, Unmute lit while any is muted, dim otherwise.
    fn master_button_led(&self, control: ControlId) -> Option<Option<Rgb>> {
        let button = master_button(self.page, control)?;
        if !self.mutes.known() {
            return Some(None);
        }
        let lit = match button {
            MasterButton::MuteAll => self.mutes.all_muted(),
            MasterButton::UnmuteAll => (0..VOICES).any(|v| self.mutes.muted(v)),
        };
        Some(Some(if lit { MASTER_COLOUR } else { MASTER_COLOUR.scaled(MUTED_DIM) }))
    }

    /// DEST or DEPTH moved `dir` steps on voice `voice` (DEST wraps on buttons, clamps on the
    /// encoder). Ignored until PRK-4 reported its routes (an older PRK-4 never does).
    fn on_route(&mut self, voice: usize, control: RouteControl, dir: i32, wrap: bool) {
        let (true, Some(now)) = (self.routes.known(), self.now) else {
            return;
        };
        let mut want = self.routes.shown();
        let route = &mut want[voice];
        *route = match control {
            RouteControl::Dest => route.step_dest(dir, wrap),
            RouteControl::Depth => route.step_depth(dir),
        };
        let route = *route;
        self.say(match control {
            RouteControl::Dest => format!("V{} LFO > {}", voice + 1, route.dest_label()),
            RouteControl::Depth => format!("V{} DEPTH {}", voice + 1, route.depth_label()),
        });
        let mut bridge = self.bridge.borrow_mut();
        for k in self.routes.go(want, now) {
            bridge.requests.push(want[k].request(k));
        }
    }

    /// MOD hold: a touch (`dir` = `None`) or turn of voice encoder `control`. Returns whether the
    /// event was the gesture's (any encoder input is, so nothing is edited by accident).
    fn on_mod_input(&mut self, control: ControlId, dir: Option<i32>) -> bool {
        let Some((confirm, _)) = self.mod_hold else {
            return false;
        };
        if !matches!(control, ControlId::Encoder { .. }) {
            return false;
        }
        let dest = match target(self.page, control, false) {
            Some(Target::Knob(id)) => mod_hold::dest_of(&id),
            _ => None,
        };
        let (Some((voice, dest)), true, Some(now)) = (dest, self.routes.known(), self.now) else {
            return true;
        };
        let route = self.routes.shown()[voice];
        let step = match dir {
            None => mod_hold::touch(route, dest, self.shift),
            Some(dir) => mod_hold::turn(route, dest, dir, confirm == Some((voice, dest))),
        };
        let (confirm, screen) = match step {
            mod_hold::Step::Set(new) => {
                let mut want = self.routes.shown();
                want[voice] = new;
                let mut bridge = self.bridge.borrow_mut();
                for k in self.routes.go(want, now) {
                    bridge.requests.push(want[k].request(k));
                }
                (None, mod_hold::route_screen(voice, new))
            }
            mod_hold::Step::Show => (None, mod_hold::route_screen(voice, route)),
            mod_hold::Step::Warn => (Some((voice, dest)), mod_hold::warn_screen(voice, route, dest)),
            mod_hold::Step::NotOn => (None, mod_hold::not_on_screen(voice, route, dest)),
        };
        self.mod_hold = Some((confirm, screen));
        true
    }

    /// MOD hold LEDs: encoders on a voice's LFO destination in full colour, other destinations dim,
    /// the rest dark.
    fn mod_led(&self, control: ControlId) -> Option<Option<Rgb>> {
        self.mod_hold.as_ref()?;
        let ControlId::Encoder { .. } = control else {
            return None;
        };
        let Some(Target::Knob(id)) = target(self.page, control, false) else {
            return Some(None);
        };
        let Some((voice, dest)) = mod_hold::dest_of(&id) else {
            return Some(None);
        };
        let colour = VOICE_COLOURS[voice];
        let on = self.routes.known() && self.routes.shown()[voice].dest == Some(dest);
        Some(Some(if on { colour } else { colour.scaled(MUTED_DIM) }))
    }

    /// DEST/DEPTH LEDs: dark until PRK-4 reported routes, dim while DEST is off.
    fn route_led(&self, control: ControlId) -> Option<Option<Rgb>> {
        let (voice, _) = route_control(self.page, control)?;
        if !self.routes.known() {
            return Some(None);
        }
        let colour = VOICE_COLOURS[voice];
        Some(Some(if self.routes.shown()[voice].dest.is_some() { colour } else { colour.scaled(MUTED_DIM) }))
    }

    /// Voice button LEDs (MIXER rows 1 and 2): dark until PRK-4 reported mutes; MUTE lit when muted, SOLO lit on
    /// the soloed voice, TRIG dim with a full flash on a hit.
    fn voice_button_led(&self, control: ControlId) -> Option<Option<Rgb>> {
        let (voice, button) = voice_button(self.page, control, self.shift)?;
        if !self.mutes.known() {
            return Some(None);
        }
        let colour = VOICE_COLOURS[voice];
        Some(match button {
            VoiceButton::Mute => self.mutes.muted(voice).then_some(colour),
            VoiceButton::Solo => (self.mutes.solo() == Some(voice)).then_some(colour),
            VoiceButton::MuteAll => Some(if self.mutes.all_muted() { colour } else { colour.scaled(MUTED_DIM) }),
            VoiceButton::SoloClear => Some(if self.mutes.solo().is_some() { colour } else { colour.scaled(MUTED_DIM) }),
            VoiceButton::Trig => {
                let flashing = self.trig_until[voice].zip(self.now).is_some_and(|(until, now)| now < until);
                Some(if flashing { colour } else { colour.scaled(MUTED_DIM) })
            }
        })
    }

    /// Offsets changed other than by our faders (outside change, refusal, expiry): PERFORM faders
    /// away from the new value must catch it again.
    fn offsets_moved(&mut self) {
        let shown = self.offsets.shown();
        // Whatever differs from our part came from outside; `manual` changes only by our input.
        self.base = std::array::from_fn(|v| {
            std::array::from_fn(|p| macros::clamp(i32::from(shown[v][p]) - i32::from(self.ours[v][p])))
        });
        self.catch_offset_faders();
    }

    /// PRK-4 refused or never confirmed our values: what it holds beyond the outside base is our
    /// part again, and the manual part follows, so neutral and the next nudge start from there.
    fn offsets_reverted(&mut self) {
        self.take_shown_as_ours(&[[true; routes::DESTS.len()]; ROWS]);
    }

    /// PRK-4 confirmed an expired send after all: those cells hold our value, so `ours` and the
    /// manual part follow it and `base` stays as it was (issue #13).
    fn offsets_confirmed_late(&mut self, cells: &offsets::Cells) {
        self.take_shown_as_ours(cells);
    }

    /// For the given cells, what PRK-4 shows beyond the outside base becomes our part again.
    fn take_shown_as_ours(&mut self, cells: &offsets::Cells) {
        let shown = self.offsets.shown();
        let contribution = self.auto_part();
        for v in 0..ROWS {
            for p in (0..routes::DESTS.len()).filter(|&p| cells[v][p]) {
                let ours = shown[v][p] - self.base[v][p];
                if ours != self.ours[v][p] {
                    self.ours[v][p] = ours;
                    self.manual[v][p] = i32::from(ours) - contribution[v][p];
                }
            }
        }
        self.catch_offset_faders();
    }

    /// PERFORM offset faders away from the shown value must catch it again.
    fn catch_offset_faders(&mut self) {
        let shown = self.offsets.shown();
        for (col, takeover) in self.faders.iter_mut().enumerate() {
            let fader = u8::try_from(col).ok().map(ControlId::Fader);
            if let Some((voice, PerformControl::Offset(param))) = fader.and_then(|f| perform::control(f, self.shift)) {
                takeover.param_moved(perform::to_fader(shown[voice][param]));
            }
        }
    }

    /// PERFORM encoder or fader: moves that voice's offset (faders with soft takeover from the
    /// current offset). Ignored until PRK-4 reported offsets (an older PRK-4 never does).
    fn on_offset_input(&mut self, event: &InputEvent) {
        let (true, Some(now)) = (self.offsets.known(), self.now) else {
            return;
        };
        if let Some(fader) = perform::fader(event.id(), self.shift) {
            self.on_macro_fader(fader, event);
            return;
        }
        let Some((voice, PerformControl::Offset(param))) = perform::control(event.id(), self.shift) else {
            return;
        };
        let current = self.offsets.shown()[voice][param];
        let macro_part = self.auto_part()[voice][param];
        // `manual` changes only by our own input: re-deriving it from a clamped total would lose
        // the part hidden by saturation, so neutral would no longer restore the sound.
        self.manual[voice][param] = match *event {
            InputEvent::Relative { delta, .. } => nudge_manual(self.manual[voice][param], delta),
            InputEvent::Absolute { id: ControlId::Fader(col), value, .. } => {
                let pos = f64::from(value);
                let caught =
                    self.faders.get_mut(usize::from(col)).is_some_and(|t| t.feed(pos, perform::to_fader(current)));
                if !caught {
                    return;
                }
                let base = i32::from(self.base[voice][param]);
                i32::from(perform::from_fader(pos)) - base - macro_part
            }
            _ => return,
        };
        let total = self.want()[voice][param];
        self.say_offset(voice, param, total);
        self.send_offsets(now);
    }

    /// Totals PRK-4 should hold: outside offsets plus manual plus macro sums, clamped.
    fn want(&self) -> Table {
        let contribution = self.auto_part();
        let ours: [[i32; routes::DESTS.len()]; ROWS] =
            std::array::from_fn(|v| std::array::from_fn(|p| self.manual[v][p] + contribution[v][p]));
        macros::totals(&self.base, &ours)
    }

    /// Macro sums plus the SCENE MORPH part, per cell (unclamped).
    fn auto_part(&self) -> [[i32; routes::DESTS.len()]; ROWS] {
        let macros = self.bank.contribution(&self.macro_pos);
        let scene = self.bank.scene_part(self.scene_pos, self.scene_knot);
        std::array::from_fn(|v| std::array::from_fn(|p| macros[v][p] + scene[v][p]))
    }

    /// Play on PERFORM: stores our current part as scene A (fader 8 in the lower half) or B; SHIFT
    /// clears both. The manual part absorbs the morph change (unclamped), and a capture between the
    /// ends bends the morph through it, so capturing never moves the sound and the ends of fader 8
    /// give A and B as captured (DECISIONS #18).
    fn on_scene_button(&mut self) {
        let Some(now) = self.now else {
            return;
        };
        if self.shift {
            self.bank.scenes = [None; macros::SCENES];
            self.scene_knot = None;
            self.say("SCENES CLEARED".to_owned());
        } else {
            if !self.offsets.known() {
                return;
            }
            // Our part of what PRK-4 gets: the part saturation hides is dropped, so the ends of
            // fader 8 give the scenes exactly while the sent value stays put.
            let heard: [[i32; routes::DESTS.len()]; ROWS] = std::array::from_fn(|v| {
                std::array::from_fn(|p| i32::from(self.want()[v][p]) - i32::from(self.base[v][p]))
            });
            let slot = usize::from(self.scene_pos >= UNITS / 2);
            // Scenes hold the voices only; the global row has no scene part, so `manual` keeps it.
            self.bank.scenes[slot] = Some(std::array::from_fn(|v| heard[v].map(macros::clamp)));
            let inside = self.scene_pos > 0 && self.scene_pos < UNITS;
            self.scene_knot = inside.then_some(macros::Knot { pos: self.scene_pos, slot });
            let after = self.auto_part();
            for v in 0..ROWS {
                for p in 0..routes::DESTS.len() {
                    self.manual[v][p] = heard[v][p] - after[v][p];
                }
            }
            self.say(format!("SCENE {} STORED", if slot == 0 { 'A' } else { 'B' }));
        }
        if let Some(dir) = &self.store
            && let Err(e) = macros::save(dir, &self.bank)
        {
            eprintln!("scenes not saved: {e}");
        }
        if self.offsets.known() {
            self.send_offsets(now);
        }
    }

    /// Play outside PERFORM starts or stops PRK-4; SHIFT + Play taps its tempo (standalone only:
    /// in a host PRK-4 answers "host transport", shown on the OLED).
    fn on_transport(&mut self) {
        if self.params.is_empty() {
            return;
        }
        let request = if self.shift {
            status::tap_request()
        } else {
            let play = !self.pending_play.unwrap_or_else(|| self.status.as_ref().is_some_and(|s| s.playing));
            self.pending_play = Some(play);
            status::transport_request(play)
        };
        self.bridge.borrow_mut().requests.push(request);
    }

    /// Records our part of `want` (what neutral must undo).
    fn note_ours(&mut self, want: &Table) {
        self.ours = std::array::from_fn(|v| std::array::from_fn(|p| want[v][p] - self.base[v][p]));
    }

    /// Sends every cell whose total (outside + manual + macros) differs from what PRK-4 shows.
    fn send_offsets(&mut self, now: Instant) {
        let want = self.want();
        self.note_ours(&want);
        let shown = self.offsets.shown();
        let mut bridge = self.bridge.borrow_mut();
        for v in 0..ROWS {
            for p in 0..routes::DESTS.len() {
                if want[v][p] != shown[v][p] {
                    bridge.requests.push(perform::request(v, p, want[v][p]));
                }
            }
        }
        self.offsets.go(want, now);
    }

    /// Unshifted PERFORM fader: a macro position (soft takeover from its last position).
    fn on_macro_fader(&mut self, fader: FaderControl, event: &InputEvent) {
        let (InputEvent::Absolute { id: ControlId::Fader(col), value, .. }, Some(now)) = (*event, self.now) else {
            return;
        };
        let slot = match fader {
            FaderControl::Macro(m) => &mut self.macro_pos[m],
            FaderControl::Scene => &mut self.scene_pos,
        };
        let pos = f64::from(value);
        let current = f64::from(*slot) / f64::from(UNITS);
        if !self.faders.get_mut(usize::from(col)).is_some_and(|t| t.feed(pos, current)) {
            return;
        }
        #[allow(clippy::cast_possible_truncation)]
        let units = (pos.clamp(0.0, 1.0) * f64::from(UNITS)).round() as i16;
        *slot = units;
        if fader == FaderControl::Scene && (units == 0 || units == UNITS) {
            // At either end the bent and the straight morph agree, so the bend can go silently.
            self.scene_knot = None;
        }
        self.show_fader(fader);
        self.send_offsets(now);
    }

    /// Macros and manual offsets back to neutral (preset change, profile leave, quit):
    /// each cell we moved goes back to its outside value with a per-cell `offset` (never a global
    /// reset, which would also drop offsets set on PRK-4's panel); the PERFORM faders catch again.
    fn neutral_macros(&mut self) {
        self.macro_pos = [0; MACROS];
        self.scene_pos = 0;
        self.scene_knot = None;
        self.manual = [[0; routes::DESTS.len()]; ROWS];
        self.faders.iter_mut().for_each(Takeover::reset);
        let mut target = self.offsets.shown();
        {
            let mut bridge = self.bridge.borrow_mut();
            for v in 0..ROWS {
                for p in 0..routes::DESTS.len() {
                    if self.ours[v][p] != 0 {
                        target[v][p] = self.base[v][p];
                        bridge.requests.push(perform::request(v, p, self.base[v][p]));
                    }
                }
            }
        }
        self.ours = [Offsets::default(); ROWS];
        self.offsets.forget_late();
        if let (true, Some(now)) = (self.offsets.known(), self.now) {
            self.offsets.go(target, now);
        }
    }

    /// Reconnect: the old instance's `base` means nothing to whichever PRK-4 connects next, so
    /// drop all macro state and send nothing (a restore would write stale offsets into it).
    fn forget_macros(&mut self) {
        self.macro_pos = [0; MACROS];
        self.scene_pos = 0;
        self.scene_knot = None;
        self.manual = [[0; routes::DESTS.len()]; ROWS];
        self.ours = [Offsets::default(); ROWS];
        self.base = [Offsets::default(); ROWS];
        self.offsets.forget_late();
        self.status = None;
        self.pending_play = None;
        self.faders.iter_mut().for_each(Takeover::reset);
    }

    fn show_fader(&mut self, fader: FaderControl) {
        if let Some(now) = self.now {
            let screen = match fader {
                FaderControl::Macro(m) => macros::fader_screen(m, self.macro_pos[m], self.bank.dests[m].len()),
                FaderControl::Scene => macros::scene_screen(&self.bank.scenes, self.scene_pos),
            };
            self.all_screen = Some((screen, Some(now + OLED_OVERLAY_HOLD)));
        }
    }

    fn say_offset(&mut self, voice: usize, param: usize, units: i16) {
        let name = label(routes::DESTS[param]);
        self.show_message(Screen::Control {
            title: screen::voice_title(voice),
            param: format!("{name} OFS"),
            value: perform::text(units),
            hint: None,
            gauge: Some(Gauge::Bipolar(macros::unit(units))),
        });
    }

    /// PERFORM RESET (one voice) or SHIFT RESET (all voices); HOLD fx does nothing (no PRK-4 control).
    fn on_offset_reset(&mut self, voice: usize, control: PerformControl) {
        let (true, Some(now)) = (self.offsets.known(), self.now) else {
            return;
        };
        let (target, text) = match control {
            PerformControl::Reset => (Some(voice), format!("V{} RESET", voice + 1)),
            PerformControl::ResetAll => (None, "RESET ALL".to_owned()),
            PerformControl::Offset(_) | PerformControl::HoldFx => return,
        };
        // RESET drops every offset of the voice in PRK-4, outside ones included (SHIFT: the
        // global row too, as PRK-4's voice-less reset clears it).
        for k in (0..ROWS).filter(|&k| target.is_none_or(|v| v == k)) {
            self.manual[k] = [0; routes::DESTS.len()];
            self.base[k] = Offsets::default();
        }
        if target.is_none() {
            // SHIFT RESET also returns the macros to neutral; their faders must catch again.
            self.macro_pos = [0; MACROS];
            self.scene_pos = 0;
            self.scene_knot = None;
            self.faders.iter_mut().for_each(Takeover::reset);
        }
        self.say(text);
        let want = self.want();
        if target.is_some_and(|v| want[v].iter().any(|&u| u != 0)) {
            self.send_offsets(now);
        } else {
            self.note_ours(&want);
            if self.offsets.go(want, now) {
                self.bridge.borrow_mut().requests.push(perform::reset_request(target));
            }
        }
    }

    /// Imported bank: an ASSIGN in progress is dropped (it would save over the import), and the
    /// totals at the current macro positions are sent again.
    fn reload_bank(&mut self, dir: PathBuf, now: Instant) {
        self.assign = None;
        self.bank = macros::load(&dir);
        self.scene_knot = None;
        if self.offsets.known() {
            self.send_offsets(now);
        }
    }

    /// PERFORM LEDs: dark until PRK-4 reported offsets; encoders brighter the larger the offset,
    /// RESET lit while that voice (SHIFT: any row, global included) has an offset, HOLD fx dark.
    fn perform_led(&self, control: ControlId) -> Option<Option<Rgb>> {
        let (voice, control) = perform::control(control, self.shift)?;
        if !self.offsets.known() || control == PerformControl::HoldFx {
            return Some(None);
        }
        let shown = self.offsets.shown();
        let colour = VOICE_COLOURS[voice];
        let active = |k: usize| shown[k].iter().any(|&u| u != 0);
        Some(Some(match control {
            PerformControl::Offset(param) => {
                #[allow(clippy::cast_possible_truncation)]
                let level = (0.2 + 0.8 * perform::value(shown[voice][param]).abs()) as f32;
                colour.scaled(level)
            }
            PerformControl::Reset if active(voice) => colour,
            PerformControl::ResetAll if (0..ROWS).any(active) => colour,
            _ => colour.scaled(MUTED_DIM),
        }))
    }

    fn on_value_input(&mut self, event: &InputEvent) {
        if self.page == PERFORM {
            self.on_offset_input(event);
            return;
        }
        if let (Some((voice, control)), InputEvent::Relative { delta, .. }) =
            (route_control(self.page, event.id()), event)
        {
            self.on_route(voice, control, i32::from(*delta), false);
            return;
        }
        let id = match (target(self.page, event.id(), false), event) {
            (Some(Target::Knob(id)), _) => id,
            // Switch on an encoder (MASTER FX BBD dark/long): right = on, left = off.
            (Some(Target::Step(id, _)), InputEvent::Relative { delta, .. }) if is_switch(&id) => {
                if self.value(&id).is_some() && *delta != 0 {
                    self.set(&id, if *delta > 0 { 1.0 } else { 0.0 });
                    self.show(event.id(), &id);
                }
                return;
            }
            _ => return,
        };
        if self.param_name(&id).is_none() || self.on_all_input(event, &id) {
            return;
        }
        self.sync_fader_hold();
        let locked = match *event {
            InputEvent::Relative { delta, .. } => self.edit_lock(event.id(), &id, |v| relative(v, delta)),
            InputEvent::Absolute { id: ControlId::Fader(col), value, .. }
                if let Some(at) = self.lock_catch_value(&id) =>
            {
                // A held-step fader writes no lock until it picked up the step's value.
                let caught = self.faders.get_mut(usize::from(col)).is_some_and(|t| t.feed(f64::from(value), at));
                if !caught {
                    self.show(event.id(), &id);
                    return;
                }
                self.edit_lock(event.id(), &id, |_| f64::from(value))
            }
            InputEvent::Absolute { value, .. } => self.edit_lock(event.id(), &id, |_| f64::from(value)),
            _ => false,
        };
        let Some(current) = self.value(&id).filter(|_| !locked) else {
            return;
        };
        match *event {
            InputEvent::Relative { delta, .. } => {
                let value = relative(current, delta);
                self.set(&id, value);
                // A fader on the same param (MIXER FX send) must catch the new value again.
                self.fader_param_moved(&id, value);
            }
            InputEvent::Absolute { id: ControlId::Fader(col), value, .. } => {
                let caught = self.faders.get_mut(usize::from(col)).is_some_and(|t| t.feed(f64::from(value), current));
                if caught {
                    self.set(&id, f64::from(value));
                }
            }
            _ => {}
        }
        self.show(event.id(), &id);
    }

    /// Mute/Select down/up (H14): hold, double-tap latch, tap unlatch, SHIFT restores. Always consumed.
    fn on_all_event(&mut self, event: &InputEvent) -> bool {
        match *event {
            InputEvent::Pressed(ControlId::Nav(Nav::FunctionB)) => {
                let Some(now) = self.now else {
                    return true;
                };
                if self.shift {
                    self.restore_all();
                } else if !matches!(self.page, SOUND | ENGINE | MIXER | MOD) {
                    if self.all.unlatch() {
                        self.all_screen = None;
                        self.say("CONTROL ALL OFF".to_owned());
                    } else {
                        self.say("VOICE PAGES ONLY".to_owned());
                    }
                } else {
                    let (text, until) = match self.all.press(now) {
                        Press::Hold => ("CONTROL ALL", None),
                        Press::Latched => ("ALL LATCHED", Some(now + OLED_OVERLAY_HOLD)),
                        Press::Unlatched => ("ALL UNLATCHED", Some(now + OLED_OVERLAY_HOLD)),
                    };
                    self.all_screen = Some((Screen::Message(text.to_owned()), until));
                }
                true
            }
            InputEvent::Released(ControlId::Nav(Nav::FunctionB)) => {
                self.all.release();
                if !self.all.active() && self.all_screen.as_ref().is_some_and(|(_, until)| until.is_none()) {
                    self.all_screen = None;
                }
                true
            }
            _ => false,
        }
    }

    /// CONTROL ALL turn or fader move on voice param `id`: the same change on all four voices.
    /// `false` (normal editing) when off, off this page, a step is held, or the param is discrete.
    fn on_all_input(&mut self, event: &InputEvent, id: &str) -> bool {
        let applies =
            self.all.active() && matches!(self.page, SOUND | ENGINE | MIXER | MOD) && self.seq.held().is_none();
        let (Some((base, _)), Some(current), Some(now)) = (id.rsplit_once('_'), self.value(id), self.now) else {
            return false;
        };
        if !applies || voice_of_param(id).is_none() || self.params.get(id).is_some_and(|p| p.steps.is_some()) {
            return false;
        }
        let ids: [String; VOICES] = std::array::from_fn(|v| format!("{base}_{}", v + 1));
        let voices = std::array::from_fn(|v| self.param_name(&ids[v]).and(self.value(&ids[v])));
        let delta = match *event {
            InputEvent::Relative { delta, .. } => f64::from(delta) * ENCODER_STEP,
            InputEvent::Absolute { id: ControlId::Fader(col), value, .. } => {
                let Some(tracker) = self.faders.get_mut(usize::from(col)) else {
                    return true;
                };
                let catching = !tracker.caught();
                if !tracker.feed(f64::from(value), current) {
                    return true;
                }
                // On the catch the touched voice's shadow is rebased onto its clamped value, so a
                // pinned voice's clamp gap neither jumps the others now nor doubles the next move.
                self.all.sync(base, voices);
                let voice = voice_of_param(id);
                if catching && let Some(v) = voice {
                    self.all.rebase(base, v, current);
                }
                let touched = voice.and_then(|v| self.all.shadow(base, v)).unwrap_or(current);
                f64::from(value) - touched
            }
            _ => return false,
        };
        let (values, moved) = self.all.apply(base, voices, delta);
        for (k, value) in values.iter().enumerate() {
            if let Some(value) = *value {
                self.set(&ids[k], value);
                self.fader_param_moved(&ids[k], value);
            }
        }
        let name = self.param_name(id).unwrap_or_else(|| label(id).to_owned());
        let screen = Screen::Control {
            title: "ALL VOICES".to_owned(),
            param: name,
            value: control_all::percent(moved),
            hint: None,
            #[allow(clippy::cast_possible_truncation)]
            gauge: Some(Gauge::Bipolar(moved as f32)),
        };
        self.all_screen = Some((screen, Some(now + OLED_OVERLAY_HOLD)));
        true
    }

    /// SHIFT + Mute/Select: every param moved in the last CONTROL ALL gesture back to its start.
    fn restore_all(&mut self) {
        let snapshot = self.all.snapshot();
        if snapshot.is_empty() {
            self.say("NOTHING TO RESTORE".to_owned());
            return;
        }
        for (base, values) in snapshot {
            for (k, value) in values.iter().enumerate() {
                if let Some(value) = *value {
                    let id = format!("{base}_{}", k + 1);
                    self.set(&id, value);
                    self.fader_param_moved(&id, value);
                }
            }
        }
        self.all.restored();
        self.all_screen = None;
        self.say("ALL RESTORED".to_owned());
    }

    /// Solo/Arm down/up and encoder input while it is held; `true` if the event was consumed.
    /// SHIFT + Solo/Arm is ASSIGN (H15), so it does not start MOD.
    fn on_mod_event(&mut self, event: &InputEvent) -> bool {
        match *event {
            InputEvent::Pressed(ControlId::Nav(Nav::FunctionA)) => {
                if self.shift {
                    let screen = macros::assign_screen(None);
                    self.assign = Some(Assign { macro_index: None, dest: None, screen, changed: false });
                } else {
                    self.mod_hold = Some((None, mod_hold::hold_screen()));
                }
                true
            }
            InputEvent::Released(ControlId::Nav(Nav::FunctionA)) => {
                self.mod_hold = None;
                if let (Some(assign), Some(dir)) = (self.assign.take(), &self.store)
                    && assign.changed
                    && let Err(e) = macros::save(dir, &self.bank)
                {
                    eprintln!("macros not saved: {e}");
                }
                true
            }
            _ if self.assign.is_some() => self.on_assign_input(event),
            InputEvent::Touched { id, on: true } => self.on_mod_input(id, None),
            InputEvent::Touched { id, on: false } => self.mod_hold.is_some() && matches!(id, ControlId::Encoder { .. }),
            InputEvent::Relative { id, delta } => self.on_mod_input(id, Some(i32::from(delta.signum()))),
            _ => false,
        }
    }

    /// ASSIGN held: a macro fader touch picks the macro, a destination touch adds (SHIFT: removes)
    /// it, a turn sets its depth. Every fader and encoder input is the gesture's.
    fn on_assign_input(&mut self, event: &InputEvent) -> bool {
        let id = match *event {
            InputEvent::Touched { id, on: true }
            | InputEvent::Relative { id, .. }
            | InputEvent::Absolute { id, .. } => id,
            InputEvent::Touched { id, on: false } => id,
            _ => return false,
        };
        let Some(assign) = self.assign.as_mut() else {
            return false;
        };
        match (*event, id) {
            (InputEvent::Touched { on: true, .. }, ControlId::Fader(col)) if col < 7 => {
                assign.macro_index = Some(usize::from(col));
                assign.dest = None;
                assign.screen = macros::assign_screen(assign.macro_index);
            }
            (InputEvent::Touched { on: true, .. }, ControlId::Encoder { .. }) => {
                let (Some(m), Some((voice, param))) = (assign.macro_index, assign_dest(self.page, id)) else {
                    return true;
                };
                let before = self.bank.dests[m].clone();
                let touch = self.bank.touch(m, voice, param, self.shift);
                assign.changed |= self.bank.dests[m] != before;
                assign.dest = matches!(touch, Touch::Selected(_)).then_some((voice, param));
                assign.screen = macros::touch_screen(m, voice, param, touch);
                if let (Touch::Removed, Some(now)) = (touch, self.now) {
                    self.send_offsets(now);
                }
            }
            (InputEvent::Relative { delta, .. }, ControlId::Encoder { .. }) => {
                let (Some(m), Some((voice, param))) = (assign.macro_index, assign.dest) else {
                    return true;
                };
                if let Some(t) = self.bank.turn(m, voice, param, delta) {
                    assign.changed = true;
                    assign.screen = macros::touch_screen(m, voice, param, Touch::Selected(t));
                    if let Some(now) = self.now {
                        self.send_offsets(now);
                    }
                }
            }
            _ => {}
        }
        matches!(id, ControlId::Encoder { .. } | ControlId::Fader(_))
    }

    fn on_press(&mut self, control: ControlId) {
        if let Some((voice, button)) = voice_button(self.page, control, self.shift) {
            self.on_voice_button(voice, button);
            return;
        }
        if let Some(button) = master_button(self.page, control) {
            self.on_master_button(button);
            return;
        }
        if let Some((voice, control)) = route_control(self.page, control) {
            self.on_route(voice, control, if self.shift { -1 } else { 1 }, true);
            return;
        }
        if self.page == PERFORM
            && let Some((voice, control)) = perform::control(control, self.shift)
        {
            self.on_offset_reset(voice, control);
            return;
        }
        let Some(Target::Step(id, dir)) = target(self.page, control, self.shift) else {
            return;
        };
        let Some(Param { value, steps: Some(steps), .. }) = self.params.get(&id).cloned() else {
            return;
        };
        // ALGO/MODE on the held steps' voice lock the position (Shift clears).
        #[allow(clippy::cast_precision_loss)]
        let lock = |p: f64| position(step_param(&id, p / steps as f64, steps, 1), steps) as f64;
        if self.edit_lock(control, &id, lock) {
            return;
        }
        self.set(&id, step_param(&id, value, steps, dir));
        self.show(control, &id);
    }

    fn led(&self, control: ControlId) -> Option<Rgb> {
        if let Some(led) = self.mod_led(control) {
            return led;
        }
        if self.page == SEQ {
            return self.seq_led(control)?;
        }
        if self.page == PERFORM
            && let Some(led) = self.perform_led(control)
        {
            return led;
        }
        if let Some(led) = self
            .voice_button_led(control)
            .or_else(|| self.route_led(control))
            .or_else(|| self.master_button_led(control))
        {
            return led;
        }
        let target = target(self.page, control, self.shift)?;
        if is_global(target.param()) {
            let param = target.param();
            let colour = if param.starts_with("lfo_") { LFO_COLOUR } else { MASTER_COLOUR };
            // Switches lit when on; LFO WAVE always lit; MASTER FX encoders brighter with the value.
            #[allow(clippy::cast_possible_truncation)]
            return Some(match control {
                _ if is_switch(param) && self.value(param)? < 0.5 => colour.scaled(MUTED_DIM),
                ControlId::Encoder { .. } if colour == MASTER_COLOUR && !is_switch(param) => {
                    colour.scaled((KNOB_LED_FLOOR + (1.0 - KNOB_LED_FLOOR) * self.value(param)?) as f32)
                }
                _ => colour,
            });
        }
        self.param_name(target.param())?;
        // The column's voice, except MASTER FX's voice sends (row 3, columns 1-4).
        let voice = voice_of_param(target.param()).or_else(|| voice_of(control))?;
        // A held step's locked param is white on SOUND/ENGINE (issue #9); MOD hold is checked first
        // and CONTROL ALL is off while a step is held.
        let locked = self.lock_target(target.param()).is_some_and(|(v, i)| self.seq.held_has_lock(v, i));
        let colour = if locked { Rgb::WHITE } else { VOICE_COLOURS[voice] };
        // A muted voice's column is dimmed, locked white included.
        let colour = if self.mutes.muted(voice) { colour.scaled(MUTED_DIM) } else { colour };
        if locked {
            return Some(colour);
        }
        match control {
            #[allow(clippy::cast_possible_truncation)]
            ControlId::Encoder { .. } => {
                let value = self.value(target.param())?;
                Some(colour.scaled((KNOB_LED_FLOOR + (1.0 - KNOB_LED_FLOOR) * value) as f32))
            }
            _ => Some(colour),
        }
    }

    /// Touch released: the control stays on screen for `OLED_OVERLAY_HOLD`, then home returns.
    fn on_release(&mut self, control: ControlId) {
        if self.touched == Some(control) {
            self.touched = None;
        }
        if let (Some((shown, _, until)), Some(now)) = (self.overlay.as_mut(), self.now)
            && *shown == control
        {
            *until = Some(now + OLED_OVERLAY_HOLD);
        }
    }

    fn control_screen(&self, control: ControlId, id: &str) -> Screen {
        let voice = match control {
            ControlId::Fader(col) if self.page == SEQ => Some(usize::from(col)),
            _ => voice_of_param(id).or_else(|| voice_of(control)),
        };
        let title = match voice {
            Some(v) if !is_global(id) && v < VOICES => screen::voice_title(v),
            _ => "GLOBAL".to_owned(),
        };
        let param = self.params.get(id).cloned().unwrap_or_default();
        let hint = match control {
            ControlId::Fader(col) => {
                let at = self.lock_catch_value(id).unwrap_or(param.value);
                self.faders.get(usize::from(col)).and_then(|t| t.hint(at))
            }
            _ => None,
        };
        let name = self.param_name(id).unwrap_or_else(|| "-".to_owned());
        let lock = self.lock_target(id).and_then(|(v, i)| Some((i, self.seq.held_lock(v, i)?)));
        if let Some((index, lock)) = lock {
            let value = if index >= seq::SWITCH_LOCKS { format!("{}", lock + 1.0) } else { format!("{lock:.2}") };
            #[allow(clippy::cast_possible_truncation)]
            let gauge = (index < seq::SWITCH_LOCKS).then_some(Gauge::Bar(lock as f32));
            return Screen::Control { title, param: format!("{name} [LOCK]"), value, hint, gauge };
        }
        let gauge = param.gauge(id);
        Screen::Control { title, param: name, value: param.shown(), hint, gauge }
    }

    /// What the OLED shows on `page` now (H12): message, control, page pop-up, or home.
    pub fn screen(&self, page: usize) -> Screen {
        if let Some(assign) = &self.assign {
            assign.screen.clone()
        } else if let Some((_, screen)) = &self.mod_hold {
            screen.clone()
        } else if let Some((screen, _)) = &self.all_screen {
            screen.clone()
        } else if let Some((screen, _)) = &self.message {
            screen.clone()
        } else if let Some((control, id, _)) = &self.overlay {
            self.control_screen(*control, id)
        } else if self.banner_until.zip(self.now).is_some_and(|(until, now)| now < until) {
            Screen::Banner { text: screen::page_banner(page), page }
        } else {
            let linked = !self.params.is_empty();
            let muted = self.mutes.known().then(|| std::array::from_fn(|v| self.mutes.muted(v)));
            let (info, grid) = if page == SEQ {
                (self.seq_title(), self.seq_grid())
            } else {
                (screen::home_info(linked, muted), None)
            };
            let strip = muted.filter(|_| page != SEQ).map(|muted| Strip { muted, solo: self.mutes.solo() });
            let tempo = self.status.as_ref().filter(|_| linked && page != SEQ).map(status::info);
            Screen::Home { title: screen::page_title(page), info, tempo, strip, grid, linked }
        }
    }
}

/// ASSIGN destination of encoder `id` on `page`: a voice knob, or a PERFORM offset encoder.
fn assign_dest(page: usize, id: ControlId) -> Option<(usize, usize)> {
    if page == PERFORM {
        return match perform::control(id, false)? {
            (voice, PerformControl::Offset(param)) => Some((voice, param)),
            _ => None,
        };
    }
    match target(page, id, false)? {
        Target::Knob(param) => mod_hold::dest_of(&param),
        Target::Step(..) => None,
    }
}

/// LED brightness of a muted voice's controls and of an idle TRIG button.
const MUTED_DIM: f32 = 0.2;

/// Four booleans from a `mutes` event.
fn flags(value: &Value) -> Option<Flags> {
    let list = value.as_array()?;
    let mut out = Flags::default();
    if list.len() != out.len() {
        return None;
    }
    for (slot, v) in out.iter_mut().zip(list) {
        *slot = v.as_bool()?;
    }
    Some(out)
}

impl Profile for Prk4Profile {
    fn name(&self) -> &str {
        "PRK-4"
    }

    fn pages(&self) -> &[&'static str] {
        &PAGES
    }

    fn claims_page_button(&self, event: &InputEvent) -> bool {
        // Page ▲ while SEQ steps are held clears their locks (H16).
        matches!(event, InputEvent::Pressed(ControlId::Nav(Nav::PageUp)))
            && self.page == SEQ
            && self.seq.held().is_some()
    }

    fn enter(&mut self, page: usize) {
        self.page = page;
        self.faders.iter_mut().for_each(Takeover::reset);
        self.overlay = None;
        self.touched = None;
        self.touched_at = None;
        // RECORD is a SEQ page mode: any page change (or profile switch) turns it off.
        self.seq.disarm();
        self.seq.page_changed(page);
        self.mod_hold = None;
        self.banner_until = self.now.map(|now| now + PAGE_BANNER_HOLD);
    }

    fn leave(&mut self) {
        self.neutral_macros();
    }

    fn tick(&mut self, now: Instant) {
        let first = self.now.is_none();
        self.now = Some(now);
        if first {
            self.banner_until = Some(now + PAGE_BANNER_HOLD);
        }
        if std::mem::take(&mut self.bridge.borrow_mut().reload_macros)
            && let Some(dir) = &self.store
        {
            self.reload_bank(dir.clone(), now);
        }
        if std::mem::take(&mut self.bridge.borrow_mut().reconnected) {
            self.mutes = MuteState::default();
            self.routes = Reported::default();
            self.forget_macros();
            self.offsets = OffsetState::default();
            self.seq = SeqPage::default();
            self.labels = Labels::default();
            self.all.reset();
            self.all_screen = None;
            self.trig_until = [None; VOICES];
        }
        let frames = std::mem::take(&mut self.bridge.borrow_mut().incoming);
        frames.iter().for_each(|f| self.apply_frame(f));
        self.mutes.expire(now);
        self.routes.expire(now);
        if self.offsets.expire(now) {
            self.offsets_reverted();
        }
        self.seq.expire(now);
        if self.touched_at.is_some_and(|at| now.duration_since(at) >= TOUCH_STALE) {
            self.touched = None;
            self.touched_at = None;
            self.overlay = None;
        }
        if self.overlay.as_ref().is_some_and(|(_, _, until)| until.is_some_and(|u| now >= u)) {
            self.overlay = None;
        }
        if self.all_screen.as_ref().is_some_and(|(_, until)| until.is_some_and(|u| now >= u)) {
            self.all_screen = None;
        }
        if self.message.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.message = None;
        }
    }

    fn handle(&mut self, page: usize, event: &InputEvent) -> Vec<Action> {
        self.page = page;
        if self.on_mod_event(event) {
            return Vec::new();
        }
        if self.on_all_event(event) {
            return Vec::new();
        }
        if page == SEQ && self.seq_handle(event) {
            return Vec::new();
        }
        match *event {
            InputEvent::Pressed(ControlId::Nav(Nav::Shift)) => self.set_shift(true),
            InputEvent::Pressed(ControlId::Nav(Nav::Play)) if page == PERFORM => self.on_scene_button(),
            InputEvent::Pressed(ControlId::Nav(Nav::Play)) => self.on_transport(),
            InputEvent::Released(ControlId::Nav(Nav::Shift)) => self.set_shift(false),
            InputEvent::Pressed(control) => self.on_press(control),
            InputEvent::Released(control) => self.seq.release_elsewhere(control),
            InputEvent::Touched { id, on: true } if page == PERFORM => {
                if let Some(fader) = perform::fader(id, self.shift) {
                    self.show_fader(fader);
                } else if let (true, Some((voice, PerformControl::Offset(param)))) =
                    (self.offsets.known(), perform::control(id, self.shift))
                {
                    self.say_offset(voice, param, self.offsets.shown()[voice][param]);
                }
            }
            InputEvent::Touched { id, on: true } => {
                self.touched = Some(id);
                self.touched_at = self.now;
                if let Some(t) = target(page, id, false) {
                    self.show(id, t.param());
                }
            }
            InputEvent::Touched { id, on: false } => self.on_release(id),
            InputEvent::Relative { .. } | InputEvent::Absolute { .. } => self.on_value_input(event),
        }
        Vec::new()
    }

    fn leds(&self, _page: usize) -> Vec<(ControlId, Rgb)> {
        let encoders = (0..3).flat_map(|row| (0..8).map(move |col| ControlId::Encoder { row, col }));
        let buttons = (0..2).flat_map(|row| (0..8).map(move |col| ControlId::Button { row, col }));
        let mut leds: Vec<_> = encoders.chain(buttons).filter_map(|c| self.led(c).map(|rgb| (c, rgb))).collect();
        if self.page == SEQ {
            leds.extend(self.seq_nav_leds());
        }
        leds
    }

    fn draw(&self, page: usize, bitmap: &mut Bitmap, graphics: bool) {
        self.screen(page).draw(&mut Canvas::new(bitmap), graphics);
    }
}

/// Encoder nudge of an unclamped manual part: steps like [`perform::relative`] inside
/// -UNITS..=UNITS, and never pulls a value already beyond that range back towards it in a jump.
fn nudge_manual(manual: i32, delta: i16) -> i32 {
    let limit = i32::from(UNITS);
    let moved = manual + i32::from(delta) * i32::from(perform::ENCODER_UNITS);
    moved.clamp(manual.min(-limit), manual.max(limit))
}
