# XL Control Hub

macOS menu bar app that owns the Novation Launch Control XL 3 and routes it to one instrument
profile at a time: PRK-4, DFAM Companion, LIRA-8, AVOCADO DRUMS, Ableton or a generic profile.
The same session also runs headless from the `xl-control-hub` command line.

## Build and install

| Task | Command |
|---|---|
| Gate (format, lint, tests, release build) | `./scripts/check.sh` |
| Build the app | `./scripts/build-app.sh` (writes `build/release/XL Control Hub.app`) |
| Install the app | `./scripts/install-app.sh` (replaces `/Applications/XL Control Hub.app`) |
| Run headless | `cargo run --release -p xl-control-hub` |

Requires the Rust toolchain. AvocadoDrums is a private git dependency, so the build needs access
to it. Releases go out through Avocado Sync (`avocado.json`).

## Where things are

- `crates/hub`: the hub library and the headless runner; tests use a fake MIDI port.
- `crates/app`: the menu bar app; its window is `crates/app/ui/index.html`.
- `docs/MIDI_CHART.md`, `docs/LINK_PROTOCOL.md`, `docs/INSTRUMENT_APPS.md`: controller layout, instrument link and app discovery.
- `docs/PLAN.md`, `docs/DECISIONS.md`: plan and decisions.
- `CLAUDE.md`: the full command table and layout.
