# Decisions

1. **Reuse, not rewrite (2026-12-15).** Device protocol, LED and OLED bitmap code come from AvocadoDrums
   crates `avocado-lcxl3`, `avocado-display`, `avocado-hal` (hardware-verified 2026-11-24, firmware
   01 02 0C 1B: bitmap target 0x35, ~15 fps ack-paced). Pulled as git deps pinned to a rev.
2. **One owner of the device.** Only the Hub opens the LCXL3 DAW port. Instruments talk to the Hub, never to
   the device. Ableton profile = Hub releases the port so Live's native script can take it.
3. **Hub ↔ PRK-4 transport: Unix domain socket per plugin instance** (`~/Library/Application Support/
   XLControlHub/sock/<pid>-<instance>.sock`), served from a non-audio thread; audio thread sees only
   a lock-free queue. Chosen over MIDI CC (needs host routing, 7-bit, no feedback naming) and over
   OSC/UDP (no connection state). Multiple instances = multiple sockets, picked in the menu.
4. **Only real parameters.** PRK-4 has no pan (mono out) and no solo param; SOLO is Hub-side muting.
5. **Hot-plug by 1 Hz port-list check (2026-12-15).** midir exposes no CoreMIDI change
   notifications, so the hub lists ports once a second (`config::PRESENCE_POLL`) to detect plug and
   unplug; a failed send also counts as unplugged. OLED frames are ack-paced by the AvocadoDrums
   `DisplayManager` plus a 66 ms minimum gap (~15 fps). Page ◂ = previous page, ▸ = next.
