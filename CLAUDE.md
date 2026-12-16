# XL Control Hub

macOS menu bar app owning the Novation Launch Control XL 3 and routing it to instrument profiles.
Plan: `docs/PLAN.md` (Run mode: auto). Decisions: `docs/DECISIONS.md`. Device protocol facts:
AvocadoDrums `docs/LCXL3_PROTOCOL.md` (branch synth-track-order). Stack guideline: Rust.

| Task | Command |
|---|---|
| Gate | `./scripts/check.sh` (fmt, clippy -D warnings, tests, release build; quiet) |
| Land | `./scripts/land.sh <branch>` (gate, merge --no-ff into main, push only if `origin` exists) |
| Run (headless) | `cargo run --release -p xl-control-hub` (status log on stdout, Ctrl-C hands the device back; `-- --pick auto|drums|ableton|generic|prk4:<key>` writes `choice.json`; a running hub applies it within 1 s) |
| One test file | `cargo test -q -p xl-control-hub --test hub` |

Layout: `crates/hub` (lib + thin `main.rs`); tests in `crates/hub/tests` with a fake MIDI port.
PRK-4 SOUND/MIXER/MOD/SEQ/PERFORM/MASTER FX pages: `crates/hub/src/prk4/` (offsets in `perform.rs`, pure mapping in `mapping.rs`), chart in `docs/MIDI_CHART.md`.
AVOCADO DRUMS pass-through profile (TCP link, `hub.lock`): `crates/hub/src/drums/`, `lock.rs`, DECISIONS #7.
PRK-4 link (discovery + picker over Unix sockets, own thread `LinkService`): `crates/hub/src/link/`, `docs/LINK_PROTOCOL.md`.
Until the menu bar app (H10) the binary is a headless runner. AvocadoDrums is private:
`.cargo/config.toml` fetches git deps with the git CLI.
