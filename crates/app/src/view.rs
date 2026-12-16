//! The PRK-4 mapping as the window's JSON: for every page, with and without SHIFT, the label and
//! colour of each control keyed like the snapshot's LEDs. Static, sent once at start.

use serde_json::{Map, Value, json};
use xl_control_hub::prk4::view;
use xl_control_hub::snapshot::{control_key, hex};

/// `{"pages": [{"name", "controls": {key: {label, colour}}, "shift": {...}}]}`.
pub fn mapping_json() -> Value {
    let pages: Vec<Value> = view::page_names()
        .iter()
        .enumerate()
        .map(|(page, name)| json!({"name": name, "controls": controls(page, false), "shift": controls(page, true)}))
        .collect();
    json!({ "pages": pages })
}

fn controls(page: usize, shift: bool) -> Map<String, Value> {
    view::page_controls(page, shift)
        .into_iter()
        .map(|(id, v)| (control_key(id), json!({"label": v.label, "colour": hex(v.colour)})))
        .collect()
}
