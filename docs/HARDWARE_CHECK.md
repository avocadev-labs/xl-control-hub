# H1 hardware check: Launch Control XL 3

Status: not yet run

Before starting: stop AVOCADO DRUMS. It owns the device, and `avocado-drums` also runs as a background
agent, so quit the app and stop that agent too.

1. Plug in the LCXL3 and start the Hub: the DAW port (`LCXL3 * DAW`) is found by name.
2. DAW mode turns on at start: the device echoes `9F 0C 7F` and the Hub takes over the screen.
3. Page ◂ / ▸ change pages: no CC is sent, and the OLED shows the page.
4. EchoProfile: touching a control shows its name and value on the OLED.
5. LEDs only update on change (watch a MIDI monitor: nothing is resent while idle).
6. Ctrl-C returns the device to standalone. Start again, then `kill -TERM <pid>`: same result.
7. Unplug, then replug: the Hub reconnects within about 1-2 s.
8. Turn encoders fast: the OLED stays at about 15 fps with no stalls.
9. 30-minute soak: the presence poll creates a CoreMIDI client every second. Check memory stays flat
   (no leak, e.g. Activity Monitor or `ps -o rss`) and CPU is near idle.

# H10a hardware check: picker, Ableton Live, Generic MIDI

Status: not yet run

1. Mode press with the Hub running: the picker opens (one `B6 1E vv` per press, vv ≠ 01; check
   whether release also reports, e.g. `B6 1E 01`, which the Hub ignores). The device returns to DAW
   Mixer and the picker stays drawn (no firmware mode screen left on top).
   FW 1.1 "momentary Mode" risk: if the firmware also reports on release with a value ≠ 01, the Hub
   counts it as a second press. Expected: one press = picker opens and stays open.
   Failure looks like: the picker flashes open and closes on a single press. Actual: ________
2. Mode again closes it; 10 s idle closes it; encoder / Page / Track move; Play selects.
3. Pick ABLETON LIVE with Live open and the Launch Control XL 3 control surface set to the DAW ports:
   Live's script takes over (its LEDs and screen), and the Hub sends nothing more (MIDI monitor).
   If Live only picks it up after toggling the surface in Preferences, note it.
4. Pick GENERIC MIDI: the device shows its Custom mode, a MIDI monitor sees the controls on
   `LCXL3 1 MIDI`, nothing from the Hub.
5. With Ableton or Generic picked, start AVOCADO DRUMS: it must not open the controller.
6. Quit, restart the Hub: it stays handed back (remembered) and never opens the DAW ports (Live
   keeps its LEDs, no flicker). With the Hub running, `xl-control-hub --pick auto` in another terminal
   prints "saved" and the Hub takes the device back within a second; `--pick ableton` hands it back.

# H20c hardware check: LCXL3 + QUASAR-23 standalone

Status: not yet run

1. Hub running, QUASAR not running: the XL menu shows "QUASAR-23 not running" greyed out, directly
   under DFAM COMPANION; the OLED picker (Mode) has no QUASAR-23 line.
2. In `~/github/QUASAR-23` run `cargo run --release -p q23-standalone`. Within about 2 s the menu
   entry becomes a pickable "QUASAR-23" and the OLED picker lists it under the same name.
3. With no PRK-4 / DFAM running and Instrument = Automatic, the Hub picks QUASAR-23 by itself
   (status line `connected · QUASAR-23`, Hub window shows its pages and live OLED/LEDs).
4. Pick QUASAR-23 from the menu, then from the OLED picker: both switch to it, the choice is remembered
   across a Hub restart.
5. Page ◂ ▸ walk every QUASAR page as in `docs/mockups/quasar-profile.html`; each encoder and fader moves
   the matching QUASAR control (watch the QUASAR window), and moving it in QUASAR updates the OLED value.
6. Trigger buttons fire BD, BASS, SD, HHT; mute/switch buttons toggle; LEDs show the mock-up colours
   and only change on change (MIDI monitor quiet while idle).
7. While the Hub owns the controller (`hub.lock` present), QUASAR ignores the LCXL3's own MIDI input:
   no double moves or double triggers. Quit the Hub: QUASAR takes LCXL3 input again.
8. Quit QUASAR while picked: the Hub falls back (Automatic order) and the menu line greys out again;
   restart it and the remembered choice takes over again.
9. Export settings with QUASAR-23 picked, pick something else, import: QUASAR-23 is picked again
   (same key while that QUASAR run stays up).
