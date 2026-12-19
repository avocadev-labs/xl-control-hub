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
8. **Positive release acknowledgement (2026-12-16, H9 review).** The 1 s delay alone let a stalled
   AVOCADO DRUMS and the Hub both talk to the port. AVOCADO DRUMS now holds an exclusive `flock` on
   `drums-device.lock` (same folder as `hub.lock`) exactly while it has the controller open: taken
   *before* it opens the ports and re-checks `hub.lock`, released after it hands the device back.
   After taking `hub.lock` and the delay, the Hub opens the controller only once that lock is free;
   after `DRUMS_RELEASE_WARN` (5 s) it prints one status line and **keeps waiting** (never opens while
   AVOCADO DRUMS claims the device; Ctrl-C quits). Not running or crashed = no lock = proceed. A file
   lock rather than a link message: no wire change, so the pinned `avocado-link` rev stays valid and
   either app can land first (an older AVOCADO DRUMS simply never holds the lock: delay-only as before).
   Link hygiene from the same review: a protocol mismatch is reported once per version and retried
   quietly; input is buffered (64 KiB) across partial non-blocking writes; leaving the AVOCADO DRUMS
   profile sends `Released` for controls still held (`Profile::leave`).
9. **Instrument picker and hand-back profiles (2026-12-16, H10a).** The Mode button opens a picker on
   the OLED. In DAW mode the device sends no CC for Mode, only the surface-mode report ch7 CC 30
   `B6 1E vv` (PRG p9-10, p17; AvocadoDrums LCXL3_PROTOCOL.md §2 and §display), so any report other
   than `01` (DAW Mixer) counts as a press; the Hub then re-sends `init` (back to DAW Mixer) as before.
   Encoder / Page / Track move, Play or a grid button selects, Mode again or 10 s idle cancels.
   The pick overrides the automatic order while that instrument is available; while it is gone the
   automatic order runs and the pick takes over again when it returns. It is remembered in
   `choice.json` (support folder), validated on load (unknown or malformed = automatic).
   **Ableton Live** and **Generic MIDI** are hand-backs: the Hub sends its exit release (LEDs off,
   display `04 35 00`, DAW mode off `9F 0C 00`, PRG p8) and closes its DAW ports, and does not reopen
   them while handed back. Live's `Launch_Control_XL_3` script talks to the **DAW** port (it matches
   the identity reply member `00 01` = DAW interface and sends its hello `02 7F` there; [ABL] in
   LCXL3_PROTOCOL.md §2 and identity notes), so the Hub cannot keep any part of that port; the MIDI
   port carries only Custom-mode output and reports nothing in DAW mode (§1). Consequence: the Hub
   cannot see Mode while handed back. Returning needs `xl-control-hub --pick auto` now and the menu
   bar (H10b) later: `--pick` only rewrites `choice.json` atomically (no `hub.lock`, so it runs
   beside the Hub) and exits; the running Hub re-reads the file every second and applies a changed,
   valid choice (invalid edits are ignored). A remembered hand-back is applied before the first
   tick, so a restart never opens the DAW ports Live owns. The release of the press that selected
   in the picker is swallowed too, so no unmatched `Released` reaches the instrument. **Generic MIDI** = Standalone/Custom mode: DAW mode off returns the device to
   Standalone, where the surface sends its Custom mode's messages on the `LCXL3 1 MIDI` port (PRG p5,
   p7) that any app opens; the Hub never opens that port. The Hub does not select a Custom mode slot
   (CC 30 `06`+ in Standalone is not verified), so the device stays on the last one used.
   **Locks:** the Hub keeps `hub.lock` while handed back (it is still running), so AVOCADO DRUMS
   keeps off the controller while the user chose Live or Generic MIDI; quitting the Hub frees it.

10. **Menu bar app architecture (2026-12-16, H10b).** `crates/app` is a Rust tao event loop
    (Accessory policy + `LSUIElement`, no Dock icon) with a tray-icon status item and one wry
    webview window; the UI is static HTML/JS compiled in (`ui/index.html`, CSP `default-src 'none'`,
    navigation to http/https/file refused, no CDN fonts). The Hub session runs on its own thread
    (`session::run`, shared with the CLI; its profiles hold `Rc`s so it is built there) and publishes
    a `Snapshot` (~15 Hz: device, profile/page, choices, LEDs, OLED bitmap); the main thread pushes it
    to the window every 100 ms and rebuilds the menu only when it changed. The window and menu send
    JSON messages that `ipc::parse` validates (size cap, known types, choices through
    `choice::parse_pick`) before they become `session::Command`s; a pick is saved to `choice.json`
    exactly like an OLED pick. The app holds `hub.lock`, so app and CLI exclude each other. Quit (menu,
    window or SIGTERM) clears `running`, joins the session thread (which hands the controller back),
    then exits. Page tabs in the window are view-only (they do not move the device's page); LED colours
    are displayed, not edited (the mock-up shows no editor). The controller labels come from
    `prk4::view`, built from the same mapping functions the profile uses.

11. **Settings import/export = the instrument choice, versioned (2026-12-16, H10c).** A "profile" file
    holds the Hub's user-changeable state, which today is only `choice.json` (the support folder
    otherwise holds `hub.lock`, the link sockets and AVOCADO DRUMS' lock; mappings are compiled in,
    no user mapping file exists), so no other fields were invented. Format (`settings.rs`):
    `{"format":"xl-control-hub-settings","schema":1,"app_version":"…","choice":"<--pick arg>"}`.
    Import is strict: at most 4096 bytes (the reader stops past that), a JSON object with only those
    keys, none repeated (a duplicate key is refused, not last-wins), a regular file (FIFOs and devices are refused before opening), the right `format`, `schema` exactly 1 (a newer schema is refused, not half-read),
    `app_version` informational (≤32 chars), the choice through `choice::parse_pick`. A later
    setting adds a key and bumps `schema`. Export writes a pid-suffixed tmp file and renames it over the target. Apply = `choice::save` (tmp + rename), so a running Hub
    picks it up through `ChoiceWatcher`; in the app the import goes through `Command::Pick` (same
    save). CLI `--export <path>` / `--import <path>` need no `hub.lock` (like `--pick`); `--import`
    prints the changes and applies. Window: Export/Import buttons in the Settings file panel; the
    rfd panels and file I/O run on a short-lived worker thread, never in the IPC callback (PRK-4
    DECISIONS §32), and the result returns through the event loop proxy. A valid import is shown as
    a change list and applied only after Apply (`importApply` with `confirm:true`, accepted only
    while the Rust-side `ImportGate` holds a validated import); errors show in the panel and log.

12. **SOUND layout + voice colours from brief v2 (2026-12-16, H11).** Approved brief v2
    (https://claude.ai/artifact/JwmGi26C5w1snY6oqi9Sgc) supersedes the H3 SOUND layout and the first
    voice colours. Per voice: TUNE | DECAY, P1 | P2, CUTOFF | DRIVE; left fader VOLUME (`level`),
    right fader FX SEND (`send`): volume on the left of every voice was asked for explicitly. Buttons
    unchanged (ALGO/MODE top, VCF/MUTE bottom, SHIFT ◂ALGO ◂MODE TRIG SOLO). Page names and order stay
    SOUND, MIXER, MOD, SEQ, PERFORM, MASTER FX (the brief's rename/reorder was withdrawn). The four
    voice FX sends also sit on MASTER FX encoder row 3 cols 1-4 (row 3 was fully dark, so no existing
    control moved). Colours V1 red, V2 orange, V3 purple, V4 cyan, fully saturated because the XL 3
    takes 7-bit RGB per LED and dims by scaling; the window gets them from `VOICE_COLOURS` via the
    mapping JSON (`voices`), not a JS copy. Labels: `cut` = CUTOFF, `level` = VOLUME.

13. **OLED home shows only what the Hub knows (2026-12-16, H12).** The approved mock-up's home screen
    has BPM and KIT, but the link carries neither (and `preset` events carry no name), so the info
    line is the link/mute state instead; BPM came with H18b (#21), KIT has no source. The screen is a pure `Screen` value
    (`prk4/screen.rs`) so tests check its text; touch info holds while touched, 1.5 s after release.

14. **MOD hold gesture uses only the existing link `route` (2026-12-16, H13).** Solo/Arm held on any
    page picks a voice's LFO destination by touching one of its encoders; PRK-4 keeps one route per
    voice (`dest` from its eight `VOICE_PARAMS`, depth index 0..7 = 0.1..0.8), so the OLED shows depth
    as 10%..80% and no new params or ranges were added. Replacing another destination needs a turn
    after the `REPLACE …?` warning, and keeps the depth. While held, every encoder input is consumed
    so nothing is edited by accident; SHIFT + Solo/Arm is reserved for ASSIGN (H15).

15. **ENGINE page and locks from SOUND/ENGINE (2026-12-17, E3).** ENGINE is page 2 of 7 as in the
    approved mock-up; page constants moved (MIXER 2 ... MASTER FX 6). Names come only from PRK-4's
    `labels` event (no Hub copy of the Sidecar table); before it arrives the generic names show, so an
    older PRK-4 still works. The Hub steps ALGO/MODE through positions 0..2 because PRK-4's 4th repeats
    the 3rd; PRK-4's params keep their 4 positions so automation and presets are unchanged. Held SEQ
    steps are the lock target on SOUND and ENGINE (only for the SEQ voice; other voices edit their base),
    kept across SEQ/SOUND/ENGINE and dropped on other pages so a stray hold never locks from MIXER.
    Step locks share one index space (`seq::LOCK_PARAMS`: 8 knobs, 6 engine, ALGO, MODE). While a step
    is held, the held voice's encoders whose param any held step locks are white (after MOD-hold LEDs;
    CONTROL ALL is off while a step is held), and faders use the normal soft takeover against the
    first held step's lock (else the base value) before writing a lock; any change of the held set,
    including the hold ending, resets every fader's pickup (issues #9, #10).

16. **CONTROL ALL on Mute/Select, Hub only (2026-12-17, H14).** Mute/Select (`Nav::FunctionB`, unused
    before) held, or latched by a double-tap within 350 ms (tap again unlatches), makes a voice
    encoder or caught voice fader on SOUND, ENGINE, MIXER or MOD apply the same change to that param
    on all four voices with plain `set`s; no new link request or param. No drift: per param the
    Hub keeps each voice's start value and one summed change, and sends clamp(start + change), so
    values pinned at 0 or 1 regain their spacing. The summed change stays within
    [-max(start), 1 - min(start)] (no dead zone); a fader that catches a pinned voice rebases that
    voice's shadow onto its clamped value (the catch moves nobody), then moves all by the same delta.
    A voice that lights up mid-gesture joins at its current value. A value changed outside the Hub mid-gesture (PRK-4 mouse, automation) rebases that
    param's shadows on the current values, so nothing jumps. SHIFT + Mute/Select sets the gesture's
    first values back. A preset load or reconnect clears everything (and unlatches).
    Off on SEQ, PERFORM and MASTER FX (OLED `VOICE PAGES ONLY`; a press there while latched
    unlatches: `CONTROL ALL OFF`), while a step is held (locks win),
    under the MOD hold (Solo/Arm wins), and for discrete params (ALGO/MODE). Voices whose ENGINE
    control is dark in PRK-4's `labels` are skipped. OLED: `ALL VOICES` / name / `+24%`.

17. **PERFORM macros sum in the Hub (2026-12-17, H15).** PRK-4's link has one absolute `offset` per
    (voice, param) and no multi-destination request, so the Hub keeps manual offsets and macro fader
    positions apart and sends clamp(manual + Σ position × depth) for each cell that changed; PRK-4
    adds it as a temporary offset (never a stored sound value), so a macro back at the bottom gives
    the original sound. The manual part changes only by our own input (manual ± delta). Offsets set
    outside the Hub (PRK-4's PERFORM panel, another source) are a separate base: an outside change
    sets base = shown − our last-sent part, and we send clamp(base + manual + macros). A preset
    change, leaving the profile and quitting the Hub (leave runs before shutdown, and its
    requests are flushed while the link is up) put macros and manual back to neutral by sending each
    cell we moved back to its base with a per-cell `offset`; never a global `offset_reset`, which
    would wipe the panel's offsets (review P1/P2). Faders catch again. A reconnect only clears macro,
    manual, ours and base state and resets the takeover, sending nothing (the old base is stale for the next PRK-4). A settings import reloading
    the bank cancels an ASSIGN in progress (unsaved) and resends the totals at the current macro
    positions. Faders 1-7 are M1-M7,
    the old TUNE/DECAY offsets moved to SHIFT + fader. Assignments (max 4 per macro, params from
    `DESTS` only) live in `prk4_macros.json` and the settings export (optional key `prk4_macros`,
    schema stays 1; an import writes both files to tmp first and renames only if all writes worked, then
    the running profile reloads the bank); never in PRK-4 presets. M5's BBD
    part came with H18b (#21).
    Report ordering (#11, PRK-4 origin/main `crates/prk4-plugin/src/link/server.rs`): one thread
    loops `read_requests` then `echo_changes`; `handle` applies an `offset` to shared state before
    returning `ok`, and `offsets` is sent after it on the same stream. So a report includes every
    request whose `ok` came before it, but sends still unread in the socket are missing from it.
    The Hub copes per cell: `OffsetState` (`prk4/offsets.rs`) keeps a sent cell pending and shows
    our value, ignoring differing (stale) reports until one matches or `PRK4_MUTE_PENDING` passes,
    so `offsets_moved` does not fold a pending send into `base` while PRK-4 replies within that
    1 s timeout. On a slower link an expired send is remembered per cell (last `LATE_SENDS`, for
    `PRK4_LATE_REPORT`, cleared on reconnect, preset and leave): a later report matching one is our
    send confirmed late, so `ours` and manual follow it and `base` stays; a report matching nothing
    is still an outside change (#13, voice and global rows alike) (a match drops that send and older ones, keeping newer sends).
    Built-in ambiguity: an outside change within `PRK4_LATE_REPORT` that exactly equals a remembered
    send is read as ours; the `LATE_SENDS` cap and the 5 s window limit how often that can happen. Pinned by
    `report_before_our_latest_send_keeps_neutral_exact`,
    `late_report_after_expiry_keeps_neutral_exact` and `outside_change_after_expiry_stays_outside`
    (tests/prk4_macros.rs).
18. **SCENE MORPH is one more summed part (2026-12-17, H15b).** A scene is our part of the offsets
    (manual + macros + morph as sent, clamped per cell, `DESTS` only, so ALGO and MODE are never in it) at
    the time Play is pressed: fader 8 below half stores A, from half up B. Fader 8 adds
    f × (B − A) to the same per-cell sum as the macros, and only when both scenes exist, so an
    empty scene or fader 8 at the bottom changes nothing. Anchoring: a scene is our part of what
    PRK-4 actually gets (sent total minus the outside base, so saturation never stores a value
    nobody hears). When the capture leaves both scenes set, the manual part (kept unclamped in
    i32; only the sent total is clamped) is set to that heard part minus the macros and the new
    morph part, so the sound does not move and, with the macros where they were, the bottom of
    fader 8 is A and the top is B exactly. `f` is a straight line 0..1, except after a capture
    between the ends at position p: then the morph bends through it (B captured at p: A..B over
    0..p, then B up to the top; A captured at p: A up to p, then A..B), because a straight line
    through the captured sound at p cannot also hit both ends. The bend is temporary and dropped
    when fader 8 reaches either end (where both shapes agree, so nothing jumps), on SHIFT + Play,
    neutral, SHIFT RESET, reconnect and import. Moving a macro or the manual offsets after a
    capture shifts the whole morph by that amount (summed parts). Audible effects:
    SHIFT + Play with fader 8 up drops the morph part at once, so each cell jumps from its morph
    value back to manual + macros (with fader 8 at the top that is from B to A, the manual part
    staying); a settings import that replaces the scenes while fader 8 is up re-sends the totals at
    once, so the sound jumps to the new A..B line at the current fader position (or to manual +
    macros if the import has fewer than two scenes). Neither is smoothed: both are explicit actions.
    Neutral (preset, leave, quit), SHIFT RESET and reconnect reset the fader position like the
    macros; the scenes themselves are settings: saved with the bank in `prk4_macros.json` and the
    export as `scenes` (`[A, B]`, each null or 4 × 8 units), with bank `version` 2; files without
    them load with no scenes.

19. **SEQ step gestures from what the Hub knows (2026-12-17, H16).** Copy, paste, lock clear and undo
    are built in the Hub from the `pattern` echo and sent as ordinary link `step` requests: one
    request for the trig fields, then one per lock (a request carries one lock). The echo carries every
    field a request can write, so a copy is exact, except `swl.vcf`: the link cannot lock VCF. A step
    with a VCF lock is therefore never copied (`VCF: NO COPY`); clearing or pasting over one resets it
    with `on:false` first and rebuilds it, and an undo of that cannot bring the VCF lock back
    (`UNDO (VCF LOST)`). The PRK-4 panel can set a VCF lock on a held step whose trig is off
    (`ui/panel.html` `swLock` leaves `on` alone; the link's `apply_step` keeps locks on an off step),
    so the `on:false` reset is sent for a fixed step whether or not its trig is on (#12). Undo is one
    snapshot of the voice's 16 steps taken before each paste or clear.
    Page ▲ reaches the profile only while SEQ steps are held (`Profile::claims_page_button`); a
    gesture marks the hold used, so releasing the steps never toggles a trig. SHIFT + RECORD is undo
    and no longer arms RECORD.
20. **OLED graphics with a text fallback (2026-12-17, H17).** Bars, icons, page squares, the voice
    strip, the step grid and the logo are drawn by `prk4/gfx.rs` into the same 1-bit bitmap; the
    renderer still sends a frame only when the pixels changed and the last one was acknowledged, on
    the control loop (input is handled first; nothing waits on a frame). The LCXL3 has no "refused"
    reply, so a lost acknowledgement is the signal: `OLED_TEXT_FALLBACK_LOST` (3) in a row switches
    to the H12 text pictures until the next connect; `OLED_GRAPHICS = false` forces text only.
    `Screen::draw(.., graphics)` keeps both pictures in one place.
    The fallback starts after 3 ack timeouts in a row (about 0.9 s with no ack); any ack, including a
    late one, resets the counter. A device stall of about 1 s (USB hiccup, mode switch) therefore
    drops the display to text until the next connect.
21. **PRK-4 status, transport and global offsets (2026-12-17, H18b).** The home line shows tempo and
    a play marker from PRK-4's `status` (PRK-4 §51); no kit, PRK-4 sends none. Transport lives on the
    Play nav button outside PERFORM (PERFORM keeps Play = scene store): Play toggles from the last
    reported `playing`, SHIFT + Play taps; a `host transport` error shows `HOST TRANSPORT`. The global
    BBD/master offsets are a fifth offset row (`perform::GLOBAL`, `GLOBAL_PARAMS` order) that runs
    through the same accounting as the voices (`base`/`ours`/`manual`, pending echoes, neutral
    restores per cell, reconnect forgets and sends nothing; SHIFT RESET clears it like PRK-4's
    voice-less reset, a voice RESET leaves it). Scenes stay voice-only. A macro destination without
    `voice` in `prk4_macros.json` is global; older files (all with `voice`) load unchanged. M5 DELAY
    THROW now defaults to V1/V3 send + BBD feedback + master send. ASSIGN still picks destinations
    by touching voice knobs only, so a global destination comes from the defaults or a settings file.
22. **MIXER faders match SOUND (2026-12-17).** Left fader = VOLUME (`level`), right = FX SEND (`send`) on every voice, so the hands never learn two layouts; only ENGINE differs (CRUSH/RING).
23. **Link fixes #1-#3 (2026-12-18).** A picked PRK-4 instance whose socket refuses a reconnect while its pid still runs (plugin crashed in a live DAW) is dropped from the list; the file stays (stale rule) and is re-probed as new each scan. A PRK-4 `preset` event drops sets queued in the bridge before it. The link thread sends `Connected` right after a Pick, before later commands' replies in the same batch.
    The `preset` clear also drops a knob move made between PRK-4 loading the preset and the Hub
    applying it; acceptable, since that move was computed from the old preset.
    A very busy plugin with a full listen backlog can refuse a reconnect and be dropped briefly;
    the next scan lists it again.
24. **Feel fixes #4-#6 (2026-12-18).** Pending link state (routes, mutes, SEQ rows) keeps every value sent while a voice is pending; a PRK-4 echo of any of them is ours, so fast DEST turns and fast RECORD pad hits no longer flicker or revert (and a pad can't overwrite an accent from a reverted row). Any value we never sent is still an outside change. DEST/DEPTH encoders move by the full delta (one step per detent; the MOD hold keeps one step per event). SEQ "used" is tracked per hold: a gesture (turn, copy/paste, clear, undo, page change) marks only the steps held at that moment, and those never toggle on release (H16 rule kept); a step pressed after the gesture starts a fresh hold and toggles on a plain tap, like PRK-4's panel.
25. **Kit on the home line, LAUNCHCONTROL DRUMS label (2026-12-18).** PRK-4's `status.kit` (its DECISIONS §52) completes the approved `138 BPM | KIT 01` line: `KIT nn` for a panel slot, else the name upper-cased and cut, `*` when modified, nothing when null or absent (older PRK-4). The line is capped at 21 characters (one scale-1 OLED line); on overflow the name is cut and the play marker stays, since play state matters more live than a name's tail (3-digit tempo: 8 name characters). The instrument is now called LAUNCHCONTROL DRUMS in every user-visible string (picker, profile name, status lines, window); ids, `--pick drums`, lock files, ports and settings keys keep their old names so stored settings still load.
26. **PRK-4 always in the menu (2026-12-18).** The menu bar's Instrument list always shows "PRK-4" for
    the standalone app. The standalone is recognised by the pid in its link key: `ps -o comm=` gives the
    executable, and its outermost `.app` must be `PRK-4.app` (no `unsafe` libc call, and the workspace
    forbids `unsafe`). If none is linked, the entry launches PRK-4 with `open -b com.avocado.prk4`, polls
    the link list every 200 ms for up to 10 s, brings the app to the front and picks it; if it never links,
    a status line says so and the choice stays. Picking any linked instance also runs `open <bundle>` for
    the app of its pid, which activates the standalone or a plugin's host DAW. Lookups, launches and
    activations run on short-lived worker threads (`crates/app/src/prk4_app.rs`), never on the main
    or session thread. Until a pid's lookup returns (milliseconds), it counts as a plugin instance.
27. **Instrument app registry (2026-12-18).** #26 generalised: instrument apps declare themselves with an
    `AvocadoHubInstrument` dict (`name`, `link`) in their Info.plist, and the Hub lists every such app
    in `/Applications` and `~/Applications` with the same launch, activate and pick behaviour as #26
    (`crates/app/src/registry.rs` for discovery, `instrument_app.rs` for the worker). A marker in the
    plist, not a list in the Hub, so a new app needs no Hub release. Scans run on a worker; the main
    thread only compares the folders' mtimes every 5 s. The built-in PRK-4 entry stays as a fallback
    until a PRK-4 with the marker is found. Only `link = prk4-socket` exists; others are skipped.
    Keys and rules: `docs/INSTRUMENT_APPS.md`.
28. **DFAM Companion profile (H19b, 2026-12-19).** DFAM Companion speaks link v1 (its `h19a-hub-link`,
    hello `plugin` "DFAM COMPANION"); the link client accepts both plugin names and `Instance.plugin`
    keeps it. Link keys stay one namespace (`Target::Prk4(key)` = any linked instance, so `choice.json`
    and `--pick prk4:<key>` work for DFAM too); `choice::for_instances` turns the route of a DFAM key
    into `Route::Dfam`, runner profile index 3 (`crates/hub/src/dfam/`). Each profile has its own
    `LinkBridge`; frames go to the picked instance's one, a new connection resets both.
    Pages exactly as the approved mock-up (layout in `dfam/mapping.rs`, chart in MIDI_CHART). The
    Companion's link has no transport, trigger/advance, audition/jump or PITCH ROW/scale requests yet,
    so Play, TRIGGER, ADVANCE say so on the OLED, PITCH ROW and SCALE are dark, a step tap only shows
    the step; Solo/Arm (MOD) and Rec stay dark. EXTERNAL (`status.hand_set`): every control but TEMPO
    shows `EXT: SET BY HAND` and its LED is dimmed; sets still go out, because the mock-up has the Hub
    edit the Companion's patch sheet (the hardware's knobs are set by hand from it). Switch `steps` from
    the Companion = choice count (positions), unlike PRK-4's nih-plug step count.
29. **Registry scans subfolders, matches by path (2026-12-19, closes #14).** Marked apps are found in
    plain subfolders of `/Applications` and `~/Applications` down to 3 levels, since DFAM Companion installs
    to `Avocado/Hardware Companions/`. Never inside a `.app`; hidden entries are skipped (installer temp
    copies). The rescan trigger compares the mtime of every scanned folder, not just the roots (a cheap
    `read_dir` walk every 5 s). `InstrumentApp::matches` compares the full bundle path, so same-named
    apps in two places are not mixed up; a renamed copy at another path is no longer taken for the app.
    Marked apps outside these trees are still ignored (documented limit).
30. **QUASAR-23 profile (H20b, 2026-12-19).** QUASAR's link v1 (its D-13, hello `QUASAR-23`) reuses the
    DFAM pattern: own profile (`crates/hub/src/quasar/`), same `LinkBridge`. The Hub keeps only param ids
    in `mapping.rs`; names, ranges, display text and switch choice counts come from QUASAR's `list`,
    which QUASAR builds from its `q23-params` table, so there is no cross-repo crate dependency and no
    copied range. Switch positions the Hub selects directly (`*.recplay` MUTE=1/PLAY=2, `lfo.range`
    LOW=0/HI=1/MID=2, `bass.mode` CV=0/MIDI=1/PRC=2) are hard-coded in `mapping.rs`; the tests mirror
    today's `q23-params` order, so a reorder there must update `mapping.rs`. MIX's Mute buttons
    toggle a voice's `recplay` between MUTE and PLAY (QUASAR serves no `mute`). Mock-up controls with no
    QUASAR param stay dark: BD/HHT `k2b ext`/`k3b ext` (jacks), BD Add/Del, LFO wave button (`lfo.wave` is a knob), row 2 Rec/Play, Bank,
    Clk reset. The OLED writes `>` for the mock-up's `▸` (ASCII font). H20c routes it like DFAM:
    `Route::Quasar` from the instance's `hello`, its own bridge and profile slot; the choice file keeps
    the link-key form (`prk4:<key>`, no new keyword) so old settings files load unchanged. The menu puts
    QUASAR-23 under DFAM COMPANION, greyed "QUASAR-23 not running" while none is linked.
31. **LAUNCHCONTROL DRUMS joins the registry (2026-12-19).** Link type `drums-tcp` maps a marked app to
    the existing `drums` route (TCP `127.0.0.1:47620`, `drums-device.lock` handover, both unchanged,
    #7). The app has no pids, so its standalone is "the `drums` choice is listed"; the launch worker
    now watches choice ids (`prk4:<key>` or `drums`) and picks the linked one via `choice::parse_pick`.
    Link down: a launch entry; link up: the old `pick:drums` entry relabelled with the marker name,
    so the menu id stays and nothing is listed twice. No marked app: the built-in entry as before.
32. **LIRA-8 profile, VOICES + MOD (2026-12-19, LIRA-8 plan L2).** Approved mock-up
    `LIRA8_XL3_mockup_v2.html`. Routed like QUASAR-23: hello `LIRA-8`, `Route::Lira`, own bridge, profile
    index 5 appended last so stored indices (0-4) never shift; the choice file keeps `prk4:<key>`. Encoders
    and faders are shared by both pages; only the bottom button row changes (VOICES: FAST/TOTAL FB/
    VIBRATO/SWITCH/LINK, MOD: SOURCE/AND-OR/DELAY MOD/LFO WAVE/QUANTIZE). Fader 7 DRONE sets both HOLDs
    (takeover follows HOLD 1-4). A `preset` event shows its name and lists again; faders re-arm takeover.
    LIRA-8's link (e645b59) has no preset prev/next request, so Track ◂ ▸ only show
    "PRESETS: NEEDS LIRA-8 UPDATE": **LIRA-8 needs a `preset_step` (or similar) request** before the Hub
    can browse presets. Voice row, SHIFT fine tune, FUNC A/B, RECORD, PLAY (L3-L6) stay dark with a
    "later" note. The mode label is fixed `ORIG` until L4. LIRA-8's plan is not in this repo: L2 is
    tracked here and ticked in LIRA-8-rs `docs/PLAN.md` when shipping.

33. **LIRA-8 voices (2026-12-19, LIRA-8 plan L3b).** Mock-up v2: the top row plays LIRA-8's plates
    through link `touch` (LIRA-8 L3a: the link is its own sensor source, so a latch never fights the
    mouse or MIDI), SHIFT+press toggles a latch, FUNC B holds all while pressed (`hold_all`), SHIFT+FUNC B
    sends 8 latch releases, SHIFT+TUNE moves 1/10 step. LEDs come only from LIRA-8's `voices` event
    (latched green > sounding yellow > idle dim amber); the Hub sets its own latch bit at once so a fast
    second SHIFT+press toggles back. `leave()` queues releases of the momentary touches and hold-all
    the Hub sent, flushed by the H19b route switch to the old instance; latches stay, matching LIRA-8's
    rule when the link closes. An `error` to `touch`/`hold_all` (LIRA-8 without L3a) shows
    "VOICES: NEEDS LIRA-8 UPDATE" once and stops voice requests until a reconnect; everything else keeps
    working. The mock-up's "latched and touched again: green flashes once" is not built (no state for it
    in the `voices` event).
