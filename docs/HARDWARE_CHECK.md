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
