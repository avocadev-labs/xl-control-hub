//! Settings import/export (H10c): one versioned JSON file with the Hub's user settings, so a setup
//! moves between Macs: the instrument choice (`choice.json`) and the PRK-4 macro assignments
//! (`prk4_macros.json`, H15); mappings are compiled in, so they are not part of it (docs/DECISIONS.md #11). Imports are validated strictly
//! (format, schema, size, known keys, the choice through `choice::parse_pick`) before anything is written.

use std::fmt;
use std::io::Read;
use std::path::Path;

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde_json::{Map, Value, json};

use crate::choice::{self, Target};
use crate::config::CHOICE_FILE;
use crate::prk4::macros::{self, Bank};

/// Value of the `format` key, so an unrelated JSON file is refused.
pub const FORMAT: &str = "xl-control-hub-settings";
/// Schema this build reads and writes. A newer one is refused (fields it does not know).
pub const SCHEMA: u64 = 1;
/// Largest settings file accepted (bytes); a real one is under 200.
pub const MAX_FILE: u64 = 16384;
/// Longest `app_version` string accepted.
const MAX_VERSION_LEN: usize = 32;
/// Every key schema 1 knows; anything else is refused (`prk4_macros` is optional).
const KEYS: [&str; 5] = ["format", "schema", "app_version", "choice", "prk4_macros"];

/// The user settings a file carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The instrument choice (`None` = automatic).
    pub choice: Option<Target>,
    /// PRK-4 macro assignments (`None` = not in the file: left as they are on import).
    pub macros: Option<Bank>,
}

/// The export file contents for `settings` (pretty JSON, newline-terminated).
pub fn to_json(settings: &Settings) -> String {
    let mut value = json!({
        "format": FORMAT,
        "schema": SCHEMA,
        "app_version": env!("CARGO_PKG_VERSION"),
        "choice": choice::pick_arg(settings.choice.as_ref()),
    });
    if let Some(bank) = &settings.macros {
        value["prk4_macros"] = bank.to_json();
    }
    format!("{}\n", serde_json::to_string_pretty(&value).unwrap_or_default())
}

/// Validates an import file's contents.
pub fn parse(text: &str) -> Result<Settings, String> {
    if text.len() as u64 > MAX_FILE {
        return Err(format!("file too large ({} bytes, at most {MAX_FILE})", text.len()));
    }
    let UniqueKeys(object) = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let object = &object;
    if let Some(key) = object.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(format!("unknown key {key:?}"));
    }
    if string(object, "format")? != FORMAT {
        return Err("not an XL Control Hub settings file".into());
    }
    match object.get("schema").and_then(Value::as_u64) {
        Some(SCHEMA) => {}
        Some(other) => return Err(format!("schema {other} is not supported (this Hub reads {SCHEMA})")),
        None => return Err("missing or invalid \"schema\"".into()),
    }
    if string(object, "app_version")?.len() > MAX_VERSION_LEN {
        return Err("\"app_version\" too long".into());
    }
    let choice = choice::parse_pick(string(object, "choice")?)?;
    let macros = match object.get("prk4_macros") {
        Some(value) => Some(Bank::from_json(value).map_err(|e| format!("\"prk4_macros\": {e}"))?),
        None => None,
    };
    Ok(Settings { choice, macros })
}

/// A JSON object whose top-level keys are all distinct: serde_json's own map silently keeps the last
/// of a repeated key, which would let two different readers disagree about the same file.
struct UniqueKeys(Map<String, Value>);

impl<'de> de::Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Unique;
        impl<'de> Visitor<'de> for Unique {
            type Value = UniqueKeys;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<UniqueKeys, A::Error> {
                let mut map = Map::new();
                while let Some((key, value)) = access.next_entry::<String, Value>()? {
                    if map.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate key {key:?}")));
                    }
                    map.insert(key, value);
                }
                Ok(UniqueKeys(map))
            }
        }
        deserializer.deserialize_map(Unique)
    }
}

fn string<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    object.get(key).and_then(Value::as_str).ok_or_else(|| format!("missing or invalid {key:?}"))
}

/// The settings now in the support folder `dir`.
pub fn current(dir: &Path) -> Settings {
    Settings { choice: choice::load(dir), macros: Some(macros::load(dir)) }
}

/// One line per setting that `new` would change compared to `old`; empty when nothing changes.
pub fn changes(old: &Settings, new: &Settings) -> Vec<String> {
    let arg = |c: &Option<Target>| choice::pick_arg(c.as_ref());
    let mut lines = Vec::new();
    if old.choice != new.choice {
        lines.push(format!("instrument: {} -> {}", arg(&old.choice), arg(&new.choice)));
    }
    if new.macros.is_some() && new.macros != old.macros {
        lines.push("PRK-4 macro assignments replaced".to_owned());
    }
    lines
}

/// Reads and validates an import file, refusing anything over [`MAX_FILE`] without reading it all.
pub fn read_file(path: &Path) -> Result<Settings, String> {
    let shown = path.display();
    // `metadata` follows symlinks; a FIFO or device would block (or never end) in `read`.
    let meta = std::fs::metadata(path).map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown}: not a regular file"));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text)
}

/// Writes the export file for `settings` to `path` through a pid-suffixed tmp file in the same folder
/// and a rename, so a failed write never leaves a half-written file over an existing export.
pub fn write_file(path: &Path, settings: &Settings) -> Result<(), String> {
    let mut tmp_name = path.file_name().ok_or_else(|| format!("{}: not a file path", path.display()))?.to_owned();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    std::fs::write(&tmp, to_json(settings)).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// Applies imported settings to `dir` all or nothing: every file is written to a pid-suffixed tmp
/// file first and only renamed into place once all writes succeeded, so a failed write applies
/// nothing. A running Hub picks `choice.json` up through its `ChoiceWatcher`; the macros need
/// [`crate::prk4::LinkBridge::reload_macros`].
pub fn apply(dir: &Path, settings: &Settings) -> Result<(), String> {
    let mut files = vec![(CHOICE_FILE, choice::serialize(settings.choice.as_ref()))];
    if let Some(bank) = &settings.macros {
        files.push((macros::MACROS_FILE, bank.to_json().to_string()));
    }
    let staged: Vec<_> = files
        .iter()
        .map(|(name, _)| {
            let path = dir.join(name);
            (path.with_extension(format!("json.{}.tmp", std::process::id())), path)
        })
        .collect();
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| staged.iter().zip(&files).try_for_each(|((tmp, _), (_, text))| std::fs::write(tmp, text)));
    if let Err(e) = written {
        staged.iter().for_each(|(tmp, _)| {
            let _ = std::fs::remove_file(tmp);
        });
        return Err(format!("{}: {e}", dir.display()));
    }
    staged.iter().try_for_each(|(tmp, path)| std::fs::rename(tmp, path)).map_err(|e| format!("{}: {e}", dir.display()))
}
