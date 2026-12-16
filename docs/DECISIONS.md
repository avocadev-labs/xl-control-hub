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
6. **PRK-4 link v1 (2026-12-15, H2).** Length-prefixed JSON over the per-instance socket,
   `docs/LINK_PROTOCOL.md`. Values normalized 0..1, ids = nih-plug ids. The Hub rescans the folder
   every `config::LINK_SCAN` (1 s), probes new sockets for `hello`, removes ones that refuse
   connections, and keeps the picked instance by key (reconnects if it comes back). The headless
   runner picks the first instance when none is picked; the real picker is H10. PRK-4 can only
   apply `set` while its panel is open (nih-plug GuiContext): open product question for H3.
7. **AVOCADO DRUMS = pass-through over its own link (2026-12-16, H9).** The Hub connects to AVOCADO
   DRUMS' editor link (TCP `127.0.0.1:47620`, wire format from the pinned `avocado-link` crate,
   protocol v3) and adds no pages: every control (Nav, Shift, Page ◂ ▸ included) goes out as an
   `Input` event, the `Frame` bitmap is shown unchanged through the ack-paced OLED renderer and
   `Leds` through the changed-LED diff. Retries every second, so an AVOCADO DRUMS restart reconnects.
   Profile choice in the headless runner: PRK-4 if an instance is linked, else AVOCADO DRUMS if its
   link is up, else Echo; the instrument picker (H10) makes this a user choice.
   **Hub-running signal:** the Hub holds an exclusive `flock` on
   `~/Library/Application Support/XLControlHub/hub.lock` for its lifetime (the kernel drops it when
   the process dies, so no stale state) and waits `HUB_TAKEOVER_DELAY` (1 s) before opening the
   device. AVOCADO DRUMS probes the lock (shared, non-blocking) every 250 ms: locked → it hands the
   device back exactly as on exit and keeps playing without it; unlocked → it opens the device again.
   A second Hub exits. Keeps decision #2 (one owner) without a socket handshake.
