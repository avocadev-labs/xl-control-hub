//! PRK-4 `labels` event (E3, docs/LINK_PROTOCOL.md): per-voice names of P1, P2, E, F, G, H for
//! the current ALGO/MODE, and the optional table for every ALGO/MODE (a held step locked to
//! another ALGO/MODE). Pure parsing and lookup, no I/O.

use serde_json::Value;

use super::mapping::{ENGINE_POSITIONS, VOICES};

/// Params named by the event, in its `labels` order.
pub const SLOTS: [&str; 6] = ["p1", "p2", "e", "f", "g", "h"];

/// One control's names; `None` = PRK-4 has no name for it (the control shows dark).
pub type Names = [Option<String>; 6];

/// What PRK-4 reported; empty until the first `labels` event (generic names apply).
#[derive(Debug, Default)]
pub struct Labels {
    current: Option<[Names; VOICES]>,
    /// Each voice's ALGO and MODE position as of the last event.
    base: [(usize, usize); VOICES],
    /// `[voice][algo][mode]`, from the frames that carry `table`.
    table: Option<Box<[[[Names; ENGINE_POSITIONS]; ENGINE_POSITIONS]; VOICES]>>,
}

/// The six long names of a `labels` list; `None` if malformed.
fn names(list: &Value) -> Option<Names> {
    let list = list.as_array().filter(|l| l.len() == SLOTS.len())?;
    let mut out: Names = Default::default();
    for (slot, l) in out.iter_mut().zip(list) {
        *slot = match l {
            Value::Null => None,
            l => Some(l["long"].as_str()?.to_owned()),
        };
    }
    Some(out)
}

/// `f` applied to `0..N`, `None` if any is `None`.
fn each<T, const N: usize>(f: impl Fn(usize) -> Option<T>) -> Option<[T; N]> {
    let list: Vec<T> = (0..N).map(f).collect::<Option<_>>()?;
    list.try_into().ok()
}

impl Labels {
    /// Takes a `labels` event; a malformed part is ignored and the earlier names stay.
    pub fn report(&mut self, frame: &Value) {
        if let Some(voices) = each(|v| names(&frame["voices"][v]["labels"])) {
            self.current = Some(voices);
            for (v, base) in self.base.iter_mut().enumerate() {
                let pos = |key: &str| frame["voices"][v][key].as_u64().and_then(|p| usize::try_from(p).ok());
                *base = (pos("algo").unwrap_or(0), pos("mode").unwrap_or(0));
            }
        }
        let table = &frame["table"];
        if let Some(t) = each(|v| each(|a| each(|m| names(&table[v][a][m])))) {
            self.table = Some(Box::new(t));
        }
    }

    /// Name of `param` (`p1`, `e`, ... without the voice) on voice `voice`, at the locked
    /// `algo`/`mode` when given (the other one at its base position): `None` = no labels yet (use
    /// the generic name), `Some(None)` = dark.
    pub fn name(&self, voice: usize, param: &str, lock: [Option<usize>; 2]) -> Option<Option<&str>> {
        let slot = SLOTS.iter().position(|s| *s == param)?;
        let (algo, mode) = *self.base.get(voice)?;
        let locked = (lock != [None, None]).then(|| {
            let clamp = |p: usize| p.min(ENGINE_POSITIONS - 1);
            (clamp(lock[0].unwrap_or(algo)), clamp(lock[1].unwrap_or(mode)))
        });
        let from_table = locked.and_then(|(a, m)| self.table.as_ref()?.get(voice)?.get(a)?.get(m));
        let names = from_table.or_else(|| self.current.as_ref()?.get(voice))?;
        Some(names[slot].as_deref())
    }
}
