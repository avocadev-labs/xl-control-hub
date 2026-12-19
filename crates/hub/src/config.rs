//! Tunable constants, in one place.

use std::time::Duration;

/// How often the hub checks the MIDI port list for hot-plug (connect and unplug). CoreMIDI change
/// notifications are not exposed by midir, so a cheap 1 Hz port-list check is used instead.
pub const PRESENCE_POLL: Duration = Duration::from_secs(1);

/// Control loop period of the headless runner.
pub const LOOP_PERIOD: Duration = Duration::from_millis(5);

/// Minimum gap between OLED frames: the device acknowledges about 15 frames per second.
pub const OLED_FRAME_INTERVAL: Duration = Duration::from_millis(66);

/// OLED bitmap graphics (bars, icons, grids; H17). `false` = the text-only pictures.
pub const OLED_GRAPHICS: bool = true;

/// Frames in a row whose acknowledgement never came before the OLED falls back to text only
/// (the device refuses our bitmaps or does not ack-pace); a reconnect tries graphics again.
pub const OLED_TEXT_FALLBACK_LOST: u32 = 3;

/// How long the OLED shows a touched or moved parameter.
pub const OLED_OVERLAY_HOLD: Duration = Duration::from_millis(1500);

/// A touched control with no touch or move for this long is treated as released (lost touch-off).
pub const TOUCH_STALE: Duration = Duration::from_secs(10);

/// How long the OLED shows the page name after page entry.
pub const PAGE_BANNER_HOLD: Duration = Duration::from_millis(1000);

/// How often the PRK-4 link folder is rescanned for instances that appeared or went away.
pub const LINK_SCAN: Duration = Duration::from_secs(1);

/// How long the link thread sleeps waiting for a command between scans.
pub const LINK_IDLE: Duration = Duration::from_millis(20);

/// How long the hub waits for a PRK-4 instance's `hello` or reply.
pub const LINK_TIMEOUT: Duration = Duration::from_millis(500);

/// How long a TRIG button LED flashes after a hit.
pub const TRIG_FLASH: Duration = Duration::from_millis(120);

/// How long a PRK-4 value the hub set stays pending: until then link values that differ from it are
/// stale echoes (PRK-4 applies sets asynchronously) and are ignored; after it, PRK-4's value wins.
pub const PRK4_PENDING_SET: Duration = Duration::from_millis(200);

/// How long a MUTE/SOLO or route request waits for PRK-4's `mutes`/`routes` echo before reverting. Longer than
/// `PRK4_PENDING_SET`: a late but valid echo must not revert the LED and end solo.
pub const PRK4_MUTE_PENDING: Duration = Duration::from_secs(1);

/// How long after expiry an unconfirmed PERFORM offset send still counts as ours when PRK-4 finally
/// reports it (issue #13), and how many such sends each cell remembers.
pub const PRK4_LATE_REPORT: Duration = Duration::from_secs(5);
/// See `PRK4_LATE_REPORT`.
pub const LATE_SENDS: usize = 4;

/// AVOCADO DRUMS link address (its `LinkServer` listens on localhost, `avocado_link::DEFAULT_PORT`).
pub const DRUMS_ADDRESS: &str = "127.0.0.1:47620";

/// How often the hub retries the AVOCADO DRUMS link while it is down (e.g. AVOCADO DRUMS restarting).
pub const DRUMS_RETRY: Duration = Duration::from_secs(1);

/// Connect timeout for the AVOCADO DRUMS link (localhost: refused or accepted at once).
pub const DRUMS_CONNECT_TIMEOUT: Duration = Duration::from_millis(200);

/// Name of the advisory lock file the hub holds for its lifetime in its support folder. AVOCADO DRUMS
/// leaves the controller alone while it is locked (docs/DECISIONS.md #7).
pub const HUB_LOCK_FILE: &str = "hub.lock";

/// How long the hub waits after taking the lock before opening the controller, so an AVOCADO DRUMS
/// build without the release lock (which re-checks `hub.lock` every 250 ms) has handed the device back.
pub const HUB_TAKEOVER_DELAY: Duration = Duration::from_millis(1000);

/// Lock AVOCADO DRUMS holds in the hub's support folder exactly while it has the controller open; the
/// hub does not open the controller while it is held (docs/DECISIONS.md #8).
pub const DRUMS_DEVICE_LOCK_FILE: &str = "drums-device.lock";

/// After this long still waiting for AVOCADO DRUMS to release the controller, the hub says so once.
pub const DRUMS_RELEASE_WARN: Duration = Duration::from_secs(5);

/// How often the hub re-checks the release lock while waiting.
pub const DRUMS_RELEASE_POLL: Duration = Duration::from_millis(50);

/// Most unsent bytes kept for the AVOCADO DRUMS link while its socket is full; beyond it the link is
/// dropped and reconnected (AVOCADO DRUMS is not reading).
pub const DRUMS_SEND_BUFFER: usize = 64 * 1024;

/// The instrument picker closes by itself after this long without input.
pub const PICKER_TIMEOUT: Duration = Duration::from_secs(10);

/// Settings file in the support folder that remembers the picked instrument (`choice.rs`).
pub const CHOICE_FILE: &str = "choice.json";

/// How often the running Hub re-reads `choice.json` for a choice made by another process (`--pick`).
pub const CHOICE_POLL: Duration = Duration::from_secs(1);

/// How often the session publishes a snapshot (status, LEDs, OLED) for the menu bar window.
pub const SNAPSHOT_PERIOD: Duration = Duration::from_millis(66);

/// Status and error lines a snapshot keeps for the diagnostics panel.
pub const SNAPSHOT_LOG_LINES: usize = 30;

/// LED brightness of a knob at value 0; full value lights it fully (issue #8 named it).
pub const KNOB_LED_FLOOR: f64 = 0.15;
