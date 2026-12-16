# MIDI chart

What each Launch Control XL 3 control does per profile and page. Device messages (DAW mode, ch 16
CCs, relative encoder rows) are in AvocadoDrums `docs/LCXL3_PROTOCOL.md`; PRK-4 ids and the link
are in `docs/LINK_PROTOCOL.md`.

## PRK-4 · SOUND

All four voices at once, no voice selection: columns 1-2 = voice 1, 3-4 = voice 2, 5-6 = voice 3,
7-8 = voice 4 (`_n` below = the voice number). Column A is the odd column, B the even one.
LEDs use the voice colours V1 #ff7a1a, V2 #f2c14e, V3 #35c4b5, V4 #5b8cff (encoders dimmed by
value). Values come back from PRK-4 (`changed`, `value`, `list` after `preset`), so mouse,
automation and preset loads update LEDs, the OLED and fader targets. Nothing is sent on page entry.

| Control | Param id | Message in | Behaviour |
|---|---|---|---|
| Encoder row 1, A | `tune_n` | relative CC | 1/128 per detent, clamped |
| Encoder row 2, A | `decay_n` | relative CC | as above |
| Encoder row 3, A | `p1_n` | relative CC | as above |
| Encoder row 1, B | `p2_n` | relative CC | as above |
| Encoder row 2, B | `drive_n` | relative CC | as above |
| Encoder row 3, B | `send_n` | relative CC | as above |
| Fader A | `cut_n` | absolute CC | soft takeover: sends only after reaching/crossing the value; OLED shows ▲/▼ until caught |
| Fader B | `level_n` | absolute CC | as above |
| Button row 1, A | `algo_n` | button CC | ALGO ▸: next position (wraps); SHIFT: ◂ ALGO |
| Button row 1, B | `mode_n` | button CC | MODE ▸: next position (wraps); SHIFT: ◂ MODE |
| Button row 2, A | `filter_n` | button CC | VCF LP → BP → HP (cycles); SHIFT: TRIG (link `trig`, velocity 1; LED dim voice colour, full for 120 ms on a hit) |
| Button row 2, B | link `mute` | button CC | MUTE toggle (LED lit = muted; the muted voice's other LEDs dim); SHIFT: SOLO (Hub-side, LED lit on the soloed voice) |

Stepped params (ALGO, MODE, VCF) step through PRK-4's `steps` (positions = steps + 1) and wrap at
the ends: forward from the last position goes to the first, SHIFT back from the first to the last.
Touching or moving a control shows voice, parameter and PRK-4's `text` on the OLED for 1.5 s; the
page name shows for 1 s on page entry. Knob traffic is coalesced: at most one pending `set` per
param (latest value wins) on the link thread. A set equal to the current value is not sent.
While you keep turning or moving a control you own it: automation on that same parameter is
ignored until ~200 ms after you stop. A preset load clears this and its values are taken at once.

**MUTE, TRIG, SOLO (H3b):** mute is PRK-4's own per-voice mute (the panel's SHIFT + black key,
saved with the pattern), not a host parameter; the Hub reaches it with the link `mute` request and
follows it through `mutes` events (panel, preset load, Hub). SOLO is Hub-side: soloing voice n
mutes the other three and remembers their states; SOLO on the soloed voice restores them; SOLO on
another voice moves the solo (the remembered states stay); any mute change while soloed (MUTE
button, PRK-4 panel) ends solo without restoring, and so does every preset load, even one whose
mutes happen to equal the solo pattern. A `mute` PRK-4 refuses (e.g. `busy`) or does not confirm
within ~200 ms shows PRK-4's last reported state again (and ends solo). The OLED shows `V2 MUTE ON`,
`V3 SOLO OFF` etc. for 1.5 s. The three buttons stay dark and do nothing until PRK-4 sent `mutes`
(an older PRK-4 never does), and go dark again on every new connection (reconnect or another
PRK-4 picked) until that PRK-4 sends `mutes`, so no state or solo carries over between instances.

## PRK-4 · MIXER

Page 2 (Page ▸ from SOUND, Page ◂ back: the Hub's existing page engine; nothing is sent on page
switch, LEDs and OLED are redrawn and the page name shows for 1 s). Same voice columns and colours
as SOUND. No pan: PRK-4 has a mono output.

| Control | Param id | Behaviour |
|---|---|---|
| Encoder row 1, A | `drive_n` | relative, 1/128 per detent |
| Encoder row 2, A | `cut_n` | as above |
| Encoder row 3, A | `decay_n` | as above |
| Encoder row 1, B | `send_n` | as above; also moves the FX send fader's takeover target (the fader must catch again) |
| Encoder row 2, B | — | dark: LFO depth has no per-voice param in PRK-4 (only global `lfo_level`, MOD page) |
| Encoder row 3, B | `tune_n` | relative |
| Fader A | `send_n` | soft takeover (shares the value with encoder row 1 B) |
| Fader B | `level_n` | soft takeover |
| Button row 1, A | link `mute` | MUTE toggle; SHIFT: MUTE all (any voice unmuted → mute all, else unmute all; ends solo without restoring). LED dim, lit when all muted |
| Button row 1, B | Hub SOLO | SOLO as on SOUND; SHIFT: SOLO clear (end solo, restore the earlier mutes; nothing without a solo). LED dim, lit while a solo is on |
| Button row 2, A | link `trig` | TRIG, with or without SHIFT |
| Button row 2, B | `filter_n` | VCF LP → BP → HP (cycles); SHIFT: dark (PRK-4's filter has no off/bypass) |

MUTE/SOLO state is shared with SOUND (same rules as H3b: dark until PRK-4 sent `mutes`).
