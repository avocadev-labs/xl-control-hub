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
