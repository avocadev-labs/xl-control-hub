//! The user's instrument choice: what the picker can select, how it overrides the automatic
//! choice (PRK-4 > AVOCADO DRUMS > Echo), and the small settings file that remembers it
//! (`choice.json` in the support folder, validated on load; anything invalid = automatic).

use std::path::Path;

use serde_json::{Value, json};

use crate::config::CHOICE_FILE;
use crate::link::Instance;

/// Longest PRK-4 instance key accepted from the settings file (`<pid>-<instance>`).
const MAX_KEY_LEN: usize = 64;

/// An instrument the user can pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// One linked plugin instance (PRK-4, DFAM Companion, QUASAR-23 or LIRA-8), by link key (`<pid>-<instance>`).
    Prk4(String),
    /// AVOCADO DRUMS over its link.
    Drums,
    /// The device goes back to Ableton Live's own control surface script.
    Handback(Handback),
}

/// How the Hub gives the controller away. Both send the same release (LEDs off, display released,
/// DAW mode off) and close the DAW ports; they differ in who takes over (docs/DECISIONS.md #9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handback {
    /// Ableton Live's `Launch_Control_XL_3` script opens the DAW ports.
    Ableton,
    /// The device's own Custom mode on its MIDI port, for any app.
    Generic,
}

impl Handback {
    /// Status/picker name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ableton => "ABLETON LIVE",
            Self::Generic => "GENERIC MIDI",
        }
    }
}

/// What the Hub should run right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// No instrument: the Echo test profile.
    Echo,
    /// The PRK-4 profile on this instance.
    Prk4(String),
    /// The DFAM profile on this DFAM Companion instance ([`for_instances`]).
    Dfam(String),
    /// The QUASAR-23 profile on this QUASAR-23 instance ([`for_instances`]).
    Quasar(String),
    /// The LIRA-8 profile on this LIRA-8 instance ([`for_instances`]).
    Lira(String),
    /// The AVOCADO DRUMS pass-through profile.
    Drums,
    /// Release the controller and keep off its ports.
    Handback(Handback),
}

/// The route for `choice` given what is available. A chosen instrument wins while it is there;
/// while it is gone the automatic order applies (PRK-4, keeping `current` if still listed, then
/// AVOCADO DRUMS, then Echo) and the choice takes over again when it comes back.
pub fn resolve(choice: Option<&Target>, prk4: &[String], current: Option<&str>, drums_up: bool) -> Route {
    match choice {
        Some(Target::Prk4(key)) if prk4.contains(key) => return Route::Prk4(key.clone()),
        Some(Target::Drums) if drums_up => return Route::Drums,
        Some(Target::Handback(kind)) => return Route::Handback(*kind),
        _ => {}
    }
    let kept = current.and_then(|c| prk4.iter().find(|k| *k == c));
    match kept.or(prk4.first()) {
        Some(key) => Route::Prk4(key.clone()),
        None if drums_up => Route::Drums,
        None => Route::Echo,
    }
}

/// `route` with a linked instance's profile chosen by its `hello`: a `Route::Prk4` whose key is a
/// DFAM Companion instance becomes `Route::Dfam`, a QUASAR-23 one `Route::Quasar`, a LIRA-8 one `Route::Lira` (link keys are
/// shared by all linked plugins).
pub fn for_instances(route: Route, instances: &[Instance]) -> Route {
    match route {
        Route::Prk4(key) => match instances.iter().find(|i| i.key == key) {
            Some(i) if i.is_dfam() => Route::Dfam(key),
            Some(i) if i.is_quasar() => Route::Quasar(key),
            Some(i) if i.is_lira() => Route::Lira(key),
            _ => Route::Prk4(key),
        },
        other => other,
    }
}

/// Parses the settings file contents. `None` (automatic) for anything that is not a valid choice.
pub fn parse(text: &str) -> Option<Target> {
    let value: Value = serde_json::from_str(text).ok()?;
    match value.get("choice")?.as_str()? {
        "prk4" => value.get("instance")?.as_str().filter(|k| valid_key(k)).map(|k| Target::Prk4(k.into())),
        "drums" => Some(Target::Drums),
        "ableton" => Some(Target::Handback(Handback::Ableton)),
        "generic" => Some(Target::Handback(Handback::Generic)),
        _ => None,
    }
}

/// The settings file contents for `choice` (`None` = automatic).
pub fn serialize(choice: Option<&Target>) -> String {
    let value = match choice {
        None => json!({"choice": "auto"}),
        Some(Target::Prk4(key)) => json!({"choice": "prk4", "instance": key}),
        Some(Target::Drums) => json!({"choice": "drums"}),
        Some(Target::Handback(Handback::Ableton)) => json!({"choice": "ableton"}),
        Some(Target::Handback(Handback::Generic)) => json!({"choice": "generic"}),
    };
    value.to_string()
}

/// The `--pick` argument (and app menu id) for `choice`, the inverse of [`parse_pick`].
pub fn pick_arg(choice: Option<&Target>) -> String {
    match choice {
        None => "auto".into(),
        Some(Target::Prk4(key)) => format!("prk4:{key}"),
        Some(Target::Drums) => "drums".into(),
        Some(Target::Handback(Handback::Ableton)) => "ableton".into(),
        Some(Target::Handback(Handback::Generic)) => "generic".into(),
    }
}

/// Deletes the remembered choice (restore defaults); a missing file is not an error.
pub fn clear(dir: &Path) -> Result<(), String> {
    let path = dir.join(CHOICE_FILE);
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// A link key as the link names sockets: `<digits>-<digits>`, short.
fn valid_key(key: &str) -> bool {
    let mut parts = key.split('-');
    let digits = |p: Option<&str>| p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    key.len() <= MAX_KEY_LEN && digits(parts.next()) && digits(parts.next()) && parts.next().is_none()
}

/// Loads the remembered choice from `dir`; missing, unreadable or invalid = automatic.
pub fn load(dir: &Path) -> Option<Target> {
    std::fs::read_to_string(dir.join(CHOICE_FILE)).ok().and_then(|t| parse(&t))
}

/// Parses a `--pick` argument: `auto`, `drums`, `ableton`, `generic` or `prk4:<pid>-<instance>`.
/// `Ok(None)` = automatic.
pub fn parse_pick(arg: &str) -> Result<Option<Target>, String> {
    match arg {
        "auto" => Ok(None),
        "drums" => Ok(Some(Target::Drums)),
        "ableton" => Ok(Some(Target::Handback(Handback::Ableton))),
        "generic" => Ok(Some(Target::Handback(Handback::Generic))),
        _ => arg
            .strip_prefix("prk4:")
            .filter(|k| valid_key(k))
            .map(|k| Some(Target::Prk4(k.into())))
            .ok_or_else(|| format!("unknown choice {arg:?} (auto, drums, ableton, generic, prk4:<pid>-<instance>)")),
    }
}

/// Notices when another process (`xl-control-hub --pick`, later the menu bar) rewrites `choice.json`,
/// so the running Hub applies it without a restart. Compares the file contents, which is cheap at 1 Hz.
#[derive(Default)]
pub struct ChoiceWatcher {
    last: Option<String>,
}

impl ChoiceWatcher {
    /// Records what the Hub itself saved, so its own write is not reported as a change.
    pub fn note(&mut self, choice: Option<&Target>) {
        self.last = Some(serialize(choice));
    }

    /// The new choice (`Some(None)` = automatic) when the file in `dir` changed to valid contents
    /// since the last call; `None` when unchanged, missing or invalid (an invalid edit is ignored).
    pub fn poll(&mut self, dir: &Path) -> Option<Option<Target>> {
        let text = std::fs::read_to_string(dir.join(CHOICE_FILE)).ok()?;
        if self.last.as_deref() == Some(text.as_str()) {
            return None;
        }
        let choice = parse_file(&text)?;
        self.last = Some(text);
        Some(choice)
    }
}

/// Like [`parse`], but tells a valid "auto" (`Some(None)`) from invalid contents (`None`).
fn parse_file(text: &str) -> Option<Option<Target>> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value.get("choice")?.as_str()? == "auto" {
        return Some(None);
    }
    parse(text).map(Some)
}

/// Saves `choice` to `dir` (write to a temporary file, then rename, so a crash never leaves half a file).
pub fn save(dir: &Path, choice: Option<&Target>) -> Result<(), String> {
    let path = dir.join(CHOICE_FILE);
    // The process id keeps the Hub's picker and a concurrent `--pick` from sharing one tmp file.
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&tmp, serialize(choice)))
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("{}: {e}", path.display()))
}
