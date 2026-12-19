# XL Control Hub

macOS menu bar app (`crates/app`) owning the Novation Launch Control XL 3 and routing it to instrument profiles.
Plan: `docs/PLAN.md` (Run mode: auto). Decisions: `docs/DECISIONS.md`. Device protocol facts:
AvocadoDrums `docs/LCXL3_PROTOCOL.md` (branch synth-track-order). Stack guideline: Rust.

| Task | Command |
|---|---|
| Gate | `./scripts/check.sh` (fmt, clippy -D warnings, tests, release build; quiet) |
| Land | `./scripts/land.sh <branch>` (gate, merge --no-ff into main, push only if `origin` exists) |
| Run (headless) | `cargo run --release -p xl-control-hub` (status log on stdout, Ctrl-C hands the device back; `-- --pick auto|drums|ableton|generic|prk4:<key>` writes `choice.json`; a running hub applies it within 1 s) |
| Settings file | `cargo run --release -p xl-control-hub -- --export <path>` / `-- --import <path>` (versioned JSON with the instrument choice; import validates, prints the changes, writes `choice.json`; DECISIONS #11) |
| Build app | `./scripts/build-app.sh` (`build/release/XL Control Hub.app`, LSUIElement, signed "Avocado Local Signing" or ad hoc) |
| Install app | `./scripts/install-app.sh` (replaces `/Applications/XL Control Hub.app` in place, quits the old one with SIGTERM, opens the new one) |
| One test file | `cargo test -q -p xl-control-hub --test hub` |

Layout: `crates/hub` (lib + thin `main.rs`; `session.rs` = the loop both binaries run, `snapshot.rs` = what the window shows); tests in `crates/hub/tests` with a fake MIDI port.
`crates/app`: menu bar app (tao + tray-icon + wry); UI is static `crates/app/ui/index.html`, IPC validated in `ipc.rs`; DECISIONS #10.
PRK-4 SOUND/ENGINE/MIXER/MOD/SEQ/PERFORM/MASTER FX pages (layout + colours: DECISIONS #12): `crates/hub/src/prk4/` (offsets in `perform.rs`, pure mapping in `mapping.rs`), chart in `docs/MIDI_CHART.md`.
DFAM Companion PANEL/STEPS pages (same link, own bridge, DECISIONS #28): `crates/hub/src/dfam/` (layout in `mapping.rs`).
LIRA-8 VOICES/MOD pages (same link, own bridge, DECISIONS #32): `crates/hub/src/lira/` (layout in `mapping.rs`).
AVOCADO DRUMS pass-through profile (TCP link, `hub.lock`): `crates/hub/src/drums/`, `lock.rs`, DECISIONS #7.
PRK-4 link (discovery + picker over Unix sockets, own thread `LinkService`): `crates/hub/src/link/`, `docs/LINK_PROTOCOL.md`.
Instrument menu apps (Info.plist `AvocadoHubInstrument` marker, scan of /Applications): `crates/app/src/registry.rs`, `docs/INSTRUMENT_APPS.md`.
The CLI stays a headless runner of the same session. AvocadoDrums is private:
`.cargo/config.toml` fetches git deps with the git CLI.
