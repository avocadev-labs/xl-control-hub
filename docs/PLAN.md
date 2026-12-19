# XL Control Hub — plan

Goal: a macOS menu bar app that owns the Novation Launch Control XL 3 and routes it to one instrument
at a time (PRK-4 first, then AVOCADO DRUMS, Ableton Live, Generic MIDI), so a whole PRK-4 set can be
played without the mouse. Approved mock-up (2026-12-15): https://claude.ai/artifact/FHXTHfb8vCkx5fV6EJkYRZ

Run mode: auto

## Tasks (each one PR-sized; check off when landed)

- [x] H1. Hub skeleton ([hardware check](HARDWARE_CHECK.md): not yet run): Rust workspace, `scripts/check.sh`, `scripts/land.sh`, `avocado.json`; depend on
      `avocado-lcxl3`, `avocado-display`, `avocado-hal` from AvocadoDrums by git rev `dbb2da3` (no copy);
      CoreMIDI device detect + reconnect (midir, port-name match `LCXL3 * DAW`), DAW mode on/off on exit;
      `Profile` trait + `ProfileManager` (switch without reconnecting); diff-only LED and OLED renderers
      (send only changed state); page engine with native Page ◂ ▸; a test `EchoProfile`. Unit tests with a
      fake MIDI port. Hardware check listed, not claimed.
- [x] H2. PRK-4 link (sets need the PRK-4 panel open, see DECISIONS #6): a local Unix-socket server in the PRK-4 plugin (non-audio thread, lock-free queue to
      the audio thread, stable param ids = nih-plug ids), instance announce (track name if the host gives
      it), param get/set/subscribe, preset-change and automation echo. Hub side: discovery + instance picker.
- [x] H2b. Sets with the PRK-4 panel closed (spike): PRK-4 keeps the editor's host context after the first
      panel open and applies sets on the macOS main queue (still begin/set/end); `panel-closed` only before
      the first open per instance load or after the host deactivates it. PRK-4 DECISIONS §35.
- [x] H3. PRK-4 SOUND page (tune, decay, p1, p2, drive, send / cut, level; ALGO, MODE, VCF, MUTE; SHIFT
      layer ◂ALGO ◂MODE TRIG SOLO). Relative encoders, fader soft takeover, OLED param overlay.
      MUTE, TRIG, SOLO left unassigned (no PRK-4 mute param, no link trigger): see H3b.
- [x] H3b. MUTE, SOLO (Hub-side) and TRIG on the SOUND page. No `mute_n` params: PRK-4's existing
      pattern mute via optional link v1 `mute` request + `mutes` event, and a `trig` request (PRK-4
      DECISIONS §38; docs/MIDI_CHART.md, docs/LINK_PROTOCOL.md).
- [x] H4. MIXER page + Hub-side SOLO (mutes others, restores). No pan (PRK-4 is mono).
- [x] H5. MOD page (approved mock-up 2026-12-16): per-voice LFO DEST/DEPTH over link `route`/`routes`
      (PRK-4 DECISIONS §40), P1/P2/cut/decay, global LFO rate/level faders, ON/SYNC/WAVE, MUTE/SOLO, TRIG.
- [x] H6a. SEQ page, steps + locks (approved mock-up 2026-12-16): 16 steps of the selected voice, accent,
      playhead, held-step locks/CHANCE/RATCHET/ODDS, LEN/SHUFFLE/GROOVE/DIVIDE/MULTIPLY/PLAY MODE, level
      faders, over link `step`/`track`/`pattern`/`playhead` (PRK-4 DECISIONS §41). PLAY dark (host transport).
- [x] H6b. SEQ page RECORD pads (mock-up tab "Proposed · RECORD"): column-pair hit/accent pads send `trig`
      and, while PRK-4 plays, write onto the playhead step (panel recordHit); row-1 turns lock the playing trig.
- [x] H7. PERFORM page: temporary offsets layer + RESET (never written to the preset).
- [x] H8. MASTER FX page: BBD (time, feedback, rate, depth, dark, long), send, comp threshold/amount, volume.
- [x] H9. AVOCADO DRUMS profile over its existing TCP link; AVOCADO DRUMS stops opening the LCXL3 itself
      when the Hub is running (no two apps on one port). Pass-through, `hub.lock` flock (DECISIONS #7).
      Picker (H10) should let the user choose AVOCADO DRUMS vs PRK-4 instead of the fixed priority.
- [x] H10a. Instrument picker on the OLED (Mode button; PRK-4 instances, AVOCADO DRUMS, Ableton Live,
      Generic MIDI), remembered in `choice.json`; Ableton and Generic MIDI hand the device back and close
      the DAW ports (DECISIONS #9). Return from a hand-back: `--pick auto` until H10b.
- [x] H10b. Menu bar window (status, instances, instrument choice incl. taking the device back from Live,
      mapping view, LED colours, diagnostics, restore defaults).
- [x] H10c. Profile import/export: one versioned settings JSON (today only the instrument choice;
      mappings are compiled in), window Export/Import with preview + Apply, CLI `--export`/`--import`;
      MIDI_CHART completed (DECISIONS #11). All H tasks done.

Brief v2 (approved 2026-12-16): https://claude.ai/artifact/JwmGi26C5w1snY6oqi9Sgc. Page names and
order stay SOUND, MIXER, MOD, SEQ, PERFORM, MASTER FX.

- [x] H11. SOUND layout + voice colours + MASTER FX voice sends: per voice TUNE | DECAY, P1 | P2,
      CUTOFF | DRIVE; left fader VOLUME, right fader FX SEND; buttons unchanged; V1 red, V2 orange,
      V3 purple, V4 cyan; `send_1..4` on MASTER FX encoder row 3 cols 1-4 (DECISIONS #12).
- [x] H12: OLED home screen + page pop-up + touch info
- [x] H13: MOD hold gesture on Solo/Arm
## E1-E3: ENGINE page (approved mock-up 2026-12-17)

- [x] E1 (prk4): E, F, G, H, CRUSH, RING as host params `e_N f_N g_N h_N crush_N ring_N`
- [x] E2 (prk4): link `labels` event; `step` locks for `algo`/`mode` and the six engine params
- [x] E3: ENGINE page 2/7 (P1/P2, E..H, CRUSH/RING, ALGO/MODE, TRIG/MUTE), names from `labels`
      (null = dark), ALGO/MODE within 3 positions, held SEQ steps kept on SOUND/ENGINE and locked
      from there (SHIFT clears) (DECISIONS #15)

- [x] H14: CONTROL ALL on Mute/Select
- [x] H15: PERFORM macros M1-M7 with ASSIGN, plus M8 scene A/B morph
  - [x] H15a: macros M1-M7 + ASSIGN + SHIFT+fader TUNE/DECAY, saved + exported
  - [x] H15b: M8 scene A/B store (Play) + morph over continuous offsets
- [x] H16: SEQ step copy/paste/clear/undo gestures
- [x] H17: OLED bitmap graphics with text fallback
- [x] H18: PRK-4 link additions (BPM, transport, BBD/master offsets; PRK-4 sends no kit name)
  - [x] H18a (prk4): `status`, `transport`/`tap`, global offsets (PRK-4 §51)
  - [x] H18b: home BPM line, Play/SHIFT+Play transport, global macro destinations (DECISIONS #21)
- [x] H19: DFAM Companion profile
  - [x] H19a (DfamCompanion `h19a-hub-link`): link v1 server, hello `DFAM COMPANION`
  - [x] H19b: DFAM profile, PANEL + STEPS pages (DECISIONS #28)
- [x] H20: QUASAR-23 profile
  - [x] H20a. QUASAR-23 profile, design (approved 2026-12-19, `docs/mockups/quasar-profile.html`,
        https://claude.ai/artifact/TufxeapQg3TqNV8YrDJUPa; menu entry under DFAM COMPANION): a clickable mock-up of the LCXL3 pages (which knobs/faders/buttons
        drive BD, BASS, SD, HHT, LFO/MOD; OLED and LED colours), approved before any code.
        Blocked by QUASAR-23 tasks 11, 12 and 12b (engine, standalone app, hub control link).
  - [x] H20b. QUASAR-23 profile over QUASAR's control link (link v1 + hello `QUASAR-23`, same pattern as H19 DFAM):
        approved pages, mapping read from QUASAR's `q23-params` table (one source of truth, no copied ranges),
        buttons trigger voices, diff-only LEDs/OLED; tests with a fake link.
  - [x] H20c. QUASAR-23 in the picker, menu bar window (status, mapping view) and settings import/export;
        HARDWARE_CHECK.md steps for LCXL3 + QUASAR standalone.

## Out of scope for now
Mapping editor GUI beyond JSON + MIDI Learn; Windows.
