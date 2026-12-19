//! What the menu bar window shows of a running session: device state, active profile and page,
//! the instrument choices, the LEDs and the OLED image. Plain data so it crosses threads; the app
//! turns it into JSON for the webview.

use avocado_hal::{Bitmap, ControlId, Nav, Rgb};
use serde_json::{Value, json};

use crate::choice::{self, Target};
use crate::hub::Hub;
use crate::picker;
use crate::session::Links;
use crate::transport::PortProvider;

/// OLED size of the Launch Control XL 3 (pixels).
pub const OLED_WIDTH: u16 = 128;
/// See [`OLED_WIDTH`].
pub const OLED_HEIGHT: u16 = 64;

/// One instrument the user can pick, as `--pick` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// `--pick` argument (`auto`, `drums`, `prk4:<key>` ...).
    pub id: String,
    /// Display name.
    pub label: String,
}

/// One linked PRK-4 instance, for diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceInfo {
    /// Link key `<pid>-<instance>`.
    pub key: String,
    /// Host track or pid label.
    pub label: String,
    /// Plugin version.
    pub version: String,
}

/// See the module documentation.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// True while the controller is open.
    pub connected: bool,
    /// Who the controller is handed back to, if it is.
    pub handed_back: Option<&'static str>,
    /// Active profile name.
    pub profile: String,
    /// True if the active profile is PRK-4 (the mapping view applies).
    pub prk4: bool,
    /// Current page index and the profile's page names.
    pub page: usize,
    /// See [`Self::page`].
    pub pages: Vec<String>,
    /// The remembered choice as a `--pick` argument.
    pub choice: String,
    /// What can be picked right now: automatic, then the OLED picker's entries.
    pub choices: Vec<Choice>,
    /// The PRK-4 instance the link talks to.
    pub picked: Option<String>,
    /// Linked PRK-4 instances.
    pub instances: Vec<InstanceInfo>,
    /// True while AVOCADO DRUMS' link is up.
    pub drums_up: bool,
    /// Wanted LED colours of the active page.
    pub leds: Vec<(ControlId, Rgb)>,
    /// The active page's OLED image.
    pub oled: Bitmap,
}

impl Snapshot {
    /// Captures the session state (draws the OLED once).
    pub fn capture<P: PortProvider>(hub: &Hub<P>, choice: Option<&Target>, links: &Links, drums_up: bool) -> Self {
        let profiles = hub.profiles();
        let mut oled = Bitmap::new(OLED_WIDTH, OLED_HEIGHT);
        profiles.draw(&mut oled, hub.oled_graphics());
        Self {
            connected: hub.connected(),
            handed_back: hub.handed_back().map(choice::Handback::name),
            profile: profiles.name().to_owned(),
            prk4: profiles.active() == crate::runner::PRK4,
            page: profiles.page(),
            pages: profiles.page_names().iter().map(|p| (*p).to_owned()).collect(),
            choice: choice::pick_arg(choice),
            choices: choices(&links.instances, drums_up),
            picked: links.picked.clone(),
            instances: links
                .instances
                .iter()
                .map(|i| InstanceInfo { key: i.key.clone(), label: i.label(), version: i.version.clone() })
                .collect(),
            drums_up,
            leds: profiles.leds(),
            oled,
        }
    }

    /// The snapshot as the window's JSON (LED keys as in [`control_key`], OLED as hex rows).
    pub fn to_json(&self) -> Value {
        let leds: serde_json::Map<String, Value> =
            self.leds.iter().map(|(id, rgb)| (control_key(*id), Value::String(hex(*rgb)))).collect();
        json!({
            "connected": self.connected,
            "handedBack": self.handed_back,
            "profile": self.profile,
            "prk4": self.prk4,
            "page": self.page,
            "pages": self.pages,
            "choice": self.choice,
            "choices": self.choices.iter().map(|c| json!({"id": c.id, "label": c.label})).collect::<Vec<_>>(),
            "picked": self.picked,
            "instances": self.instances.iter()
                .map(|i| json!({"key": i.key, "label": i.label, "version": i.version}))
                .collect::<Vec<_>>(),
            "drumsUp": self.drums_up,
            "leds": leds,
            "oled": oled_hex(&self.oled),
        })
    }
}

/// Automatic first, then what the OLED picker lists.
pub fn choices(instances: &[crate::link::Instance], drums_up: bool) -> Vec<Choice> {
    let auto = Choice { id: choice::pick_arg(None), label: "Automatic".into() };
    let picks = picker::entries(instances, drums_up)
        .into_iter()
        .map(|e| Choice { id: choice::pick_arg(Some(&e.target)), label: e.label });
    std::iter::once(auto).chain(picks).collect()
}

/// Stable key of a control for the window: `e<row>-<col>`, `f<col>`, `b<row>-<col>`, `n<Nav>`.
pub fn control_key(id: ControlId) -> String {
    match id {
        ControlId::Encoder { row, col } => format!("e{row}-{col}"),
        ControlId::Fader(col) => format!("f{col}"),
        ControlId::Button { row, col } => format!("b{row}-{col}"),
        ControlId::Nav(nav) => format!("n{}", nav_name(nav)),
    }
}

fn nav_name(nav: Nav) -> String {
    format!("{nav:?}")
}

/// `#rrggbb`.
pub fn hex(rgb: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

/// One hex string per row, 4 pixels per digit, MSB = leftmost.
pub fn oled_hex(bitmap: &Bitmap) -> Vec<String> {
    let width = usize::from(bitmap.width);
    bitmap
        .pixels
        .chunks(width.max(1))
        .map(|row| {
            row.chunks(4)
                .map(|nibble| {
                    let bits = nibble.iter().enumerate().fold(0u32, |acc, (i, on)| acc | (u32::from(*on) << (3 - i)));
                    char::from_digit(bits, 16).unwrap_or('0')
                })
                .collect()
        })
        .collect()
}
