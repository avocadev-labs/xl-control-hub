//! XL Control Hub: owns the Launch Control XL 3 (DAW mode) and routes it to one instrument
//! profile at a time. Device protocol, LEDs and OLED frames come from the AvocadoDrums crates;
//! this crate adds the transport, profiles, page engine and diff-only renderers.

pub mod choice;
pub mod config;
pub mod dfam;
pub mod drums;
pub mod echo;
pub mod hub;
pub mod leds;
pub mod link;
pub mod lira;
pub mod lock;
pub mod manager;
pub mod midi;
pub mod oled;
pub mod picker;
pub mod prk4;
pub mod profile;
pub mod quasar;
pub mod runner;
pub mod session;
pub mod settings;
pub mod snapshot;
pub mod transport;

pub use hub::Hub;
pub use manager::ProfileManager;
pub use profile::{Action, Profile};
pub use transport::{MidiPort, PortProvider};
