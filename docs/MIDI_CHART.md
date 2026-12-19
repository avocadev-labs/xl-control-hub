# MIDI chart

What each Launch Control XL 3 control does per profile and page. Device messages (DAW mode, ch 16
CCs, relative encoder rows) are in AvocadoDrums `docs/LCXL3_PROTOCOL.md`; PRK-4 ids and the link
are in `docs/LINK_PROTOCOL.md`. The PRK-4 tables follow `crates/hub/src/prk4/` (`mapping.rs`,
`perform.rs`, `routes.rs`, `seq.rs`, `seq_page.rs`); checked against them on 2026-12-16 (H10c).

**Which profile runs:** the instrument picked on the OLED or in the menu bar (remembered in
`choice.json`) while it is available; otherwise automatic: a linked PRK-4 instance, then AVOCADO
DRUMS while its link is up, then the Echo test profile. Mappings are compiled in; the only user
setting is that choice (export/import: DECISIONS #11).

| Profile | Pages (Page ◂ ▸) |
|---|---|
| PRK-4 | SOUND, ENGINE, MIXER, MOD, SEQ, PERFORM, MASTER FX |
| AVOCADO DRUMS | its own pages (pass-through, Page buttons go to AVOCADO DRUMS) |
| Echo | ECHO 1, ECHO 2 |
| Ableton Live / Generic MIDI | none: the controller is handed back |

## PRK-4 · SOUND

All four voices at once, no voice selection: columns 1-2 = voice 1, 3-4 = voice 2, 5-6 = voice 3,
7-8 = voice 4 (`_n` below = the voice number). Column A is the odd column, B the even one.
LEDs use the voice colours V1 red #ff1818, V2 orange #ff8000, V3 purple #a030ff, V4 cyan #00e0ff
(brief v2, H11; same constants in the window; encoders dimmed by
value). Values come back from PRK-4 (`changed`, `value`, `list` after `preset`), so mouse,
automation and preset loads update LEDs, the OLED and fader targets. Nothing is sent on page entry.

| Control | Param id | Message in | Behaviour |
|---|---|---|---|
| Encoder row 1, A | `tune_n` | relative CC | TUNE; 1/128 per detent, clamped |
| Encoder row 1, B | `decay_n` | relative CC | DECAY; as above |
| Encoder row 2, A | `p1_n` | relative CC | P1 (algorithm-dependent name from PRK-4); as above |
| Encoder row 2, B | `p2_n` | relative CC | P2 (algorithm-dependent name); as above |
| Encoder row 3, A | `cut_n` | relative CC | CUTOFF; as above |
| Encoder row 3, B | `drive_n` | relative CC | DRIVE; as above |
| Fader A (left) | `level_n` | absolute CC | VOLUME; soft takeover: sends only after reaching/crossing the value; OLED shows ▲/▼ until caught |
| Fader B (right) | `send_n` | absolute CC | FX SEND; as above |
| Button row 1, A | `algo_n` | button CC | ALGO ▸: next position (wraps); SHIFT: ◂ ALGO |
| Button row 1, B | `mode_n` | button CC | MODE ▸: next position (wraps); SHIFT: ◂ MODE |
| Button row 2, A | `filter_n` | button CC | VCF LP → BP → HP (cycles); SHIFT: TRIG (link `trig`, velocity 1; LED dim voice colour, full for 120 ms on a hit) |
| Button row 2, B | link `mute` | button CC | MUTE toggle (LED lit = muted; the muted voice's other LEDs dim); SHIFT: SOLO (Hub-side, LED lit on the soloed voice) |

Stepped params (ALGO, MODE, VCF) step through PRK-4's `steps` (positions = steps + 1) and wrap at
the ends: forward from the last position goes to the first, SHIFT back from the first to the last.
OLED (H12): home screen `PRK-4` / `01 SOUND` / info line (`NO LINK` until PRK-4 sent its params,
then `V1  V2  V3  V4` with muted voices as `--`; on SEQ the SEQ status). On the voice pages the info
line is PRK-4's `status` line (below). Page entry pops up `PAGE n/7` for 1 s. Touching or moving a control
shows `V1 KICK` (V2 TOM, V3 SNARE, V4 HAT; `GLOBAL` for global params), the parameter and PRK-4's
`text`; it stays while touched and for 1.5 s after release or the last move, then home returns.
OLED graphics (H17): continuous values get a bar under the value, the VCF type an LP/BP/HP icon,
PERFORM offsets, ASSIGN depths and CONTROL ALL deltas a bipolar bar (centre mark), macro faders,
SCENE A>B and the MOD hold depth a bar; the page pop-up adds 7 page squares, home a 4-voice strip
(filled = playing, outline = muted, underline = solo), SEQ home a 16-step grid (trigs, playhead
underline, held steps boxed), and the `PRK-4` logo until the link is up. After 3 unacknowledged
frames in a row the OLED falls back to the text-only pictures until the next connect. Knob traffic is coalesced: at most one pending `set` per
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

## PRK-4 · ENGINE

Page 2 (E3, approved mock-up 2026-12-17). Same voice columns and colours as SOUND.

| Control | Param id | Behaviour |
|---|---|---|
| Encoder row 1, A / B | `p1_n` / `p2_n` | relative, 1/128 per detent |
| Encoder row 2, A / B | `e_n` / `f_n` | as above |
| Encoder row 3, A / B | `g_n` / `h_n` | as above |
| Fader A / B | `crush_n` / `ring_n` | soft takeover |
| Button row 1, A / B | `algo_n` / `mode_n` | ALGO ▸ / MODE ▸; SHIFT: ◂ |
| Button row 2, A | link `trig` | TRIG |
| Button row 2, B | link `mute` | MUTE; SHIFT: SOLO (as on SOUND) |

**Names:** P1, P2 and E..H show PRK-4's names for the voice's ALGO/MODE (link `labels` event) on
the OLED, on SOUND too; a control PRK-4 has no name for (`null`) is dark and ignores input. Before
any `labels` arrived the generic names (`PARAM 1`, `PARAM E`, ...) apply.
**ALGO/MODE positions:** on SOUND and ENGINE the Hub steps through positions 1-3 only (PRK-4's 4th
repeats the 3rd); PRK-4's params and automation are unchanged.
**Step locks:** hold a step on SEQ and page to SOUND or ENGINE while holding: the held voice's
encoders, faders and ALGO/MODE buttons write locks to the held steps (link `step` `lock`) instead
of the base value; the OLED shows `<NAME> [LOCK]` and the locked value, and names follow the
step's locked ALGO/MODE. SHIFT + turn (or SHIFT + ALGO/MODE) removes that one lock. Other voices
edit normally. The held voice's encoders whose param is locked on any held step light white (MOD
hold feedback still wins). A fader writes no lock until it picks up the first held step's value (its
lock, else the base value; OLED shows the usual ▲/▼ hint); a change of held steps, or the hold
ending, makes the faders catch again. With several steps held, the fader picks up the first held step's value, then writes to all held steps. A locked control on a muted voice is dimmed white. The hold survives SEQ ↔ SOUND ↔ ENGINE; releasing the step on another page ends it
without toggling the trig; any other page drops it.

## PRK-4 · MIXER

Page 3 (Page ▸ from ENGINE, Page ◂ back: the Hub's existing page engine; nothing is sent on page
switch, LEDs and OLED are redrawn and the page name shows for 1 s). Same voice columns and colours
as SOUND. No pan: PRK-4 has a mono output.

| Control | Param id | Behaviour |
|---|---|---|
| Encoder row 1, A | `drive_n` | relative, 1/128 per detent |
| Encoder row 2, A | `cut_n` | as above |
| Encoder row 3, A | `decay_n` | as above |
| Encoder row 1, B | `send_n` | as above; also moves the FX send fader (right)'s takeover target (the fader must catch again) |
| Encoder row 2, B | — | dark: LFO depth has no per-voice param in PRK-4 (only global `lfo_level`, MOD page) |
| Encoder row 3, B | `tune_n` | relative |
| Fader A (left) | `level_n` | soft takeover, VOLUME as on SOUND |
| Fader B (right) | `send_n` | soft takeover (shares the value with encoder row 1 B) |
| Button row 1, A | link `mute` | MUTE toggle; SHIFT: MUTE all (any voice unmuted → mute all, else unmute all; ends solo without restoring). LED dim, lit when all muted |
| Button row 1, B | Hub SOLO | SOLO as on SOUND; SHIFT: SOLO clear (end solo, restore the earlier mutes; nothing without a solo). LED dim, lit while a solo is on |
| Button row 2, A | link `trig` | TRIG, with or without SHIFT |
| Button row 2, B | `filter_n` | VCF LP → BP → HP (cycles); SHIFT: dark (PRK-4's filter has no off/bypass) |

MUTE/SOLO state is shared with SOUND (same rules as H3b: dark until PRK-4 sent `mutes`).

## PRK-4 · MOD

Page 4 (Page ▸ from MIXER; menu colour #b07cff). Approved mock-up (2026-12-16):
https://claude.ai/artifact/Fy4uDnnespVVrpkkGQZQ5G. Same voice columns and colours as SOUND.
DEST/DEPTH are each voice's LFO route, saved with PRK-4's pattern (link `route` / `routes`, not
host params).

| Control | Param id | Behaviour |
|---|---|---|
| Encoder row 1, A | link `route` dest | DEST, one step per turn event: off → tune → decay → p1 → p2 → cut → drive → send → level, clamps at the ends. OLED `V2 LFO > CUT`. LED dim while DEST is off |
| Encoder row 1, B | link `route` depth | DEPTH 0.1..0.8 (8 steps), clamps. OLED `V2 DEPTH 0.4`. LED dim while DEST is off |
| Encoder row 2, A / B | `p1_n` / `p2_n` | relative, 1/128 per detent |
| Encoder row 3, A / B | `cut_n` / `decay_n` | relative |
| Fader 1 | `lfo_rate` | global, soft takeover. OLED `LFO RATE` + PRK-4's text |
| Fader 2 | `lfo_level` | global (MOD LEVEL), soft takeover |
| Faders 3-8 | — | dark |
| Button row 1, A | link `route` dest | DEST ▸ (wraps level → off); SHIFT: ◂ DEST |
| Button row 1, B | link `mute` | MUTE; SHIFT: SOLO (as SOUND) |
| Button row 2, col 1 | `lfo_on` | toggle (purple, lit when on) |
| Button row 2, col 2 | `lfo_sync` | toggle (purple, lit when on) |
| Button row 2, col 3 | `lfo_wave` | WAVE ▸ (wraps); SHIFT: ◂ WAVE (purple) |
| Button row 2, col 4 | — | dark |
| Button row 2, cols 5-8 | link `trig` | TRIG V1..V4, with or without SHIFT |

DEST/DEPTH stay dark and do nothing until PRK-4 sent `routes` (an older PRK-4 never does), are
forgotten on a new connection, and revert to PRK-4's last report on `busy`/error or no echo
within 1 s (the same pending logic as mutes, `prk4/pending.rs`).

### MOD hold gesture (Solo/Arm, any page, H13)

| While Solo/Arm is held | Behaviour |
|---|---|
| Encoder LEDs | an encoder on a voice's LFO destination full colour, other destination params dim, the rest dark |
| Touch a voice encoder | its param becomes the voice's LFO destination (link `route`). If the voice has another one: OLED `V2 TOM LFO > CUT` / `REPLACE DECAY?` / `TURN=YES`, nothing sent |
| Turn it | on the destination: depth ±1 step (0.1..0.8, OLED `DEPTH 10%..80%`); after the warning: replaces the destination, keeps the depth |
| SHIFT + touch | removes the voice's destination if it is this param (`dest` null), else `LFO NOT ON …` |
| OLED | `V2 TOM` / `LFO > DECAY` / `DEPTH 60%` |
| Release Solo/Arm | normal editing again |

Only encoders whose param is one of PRK-4's eight route destinations (tune, decay, p1, p2, cut,
drive, send, level) take part; other encoders do nothing while held (no accidental edits). SHIFT +
Solo/Arm is ASSIGN (H15) and does not start MOD. Nothing happens until PRK-4 sent `routes`.

### CONTROL ALL (Mute/Select, SOUND / ENGINE / MIXER / MOD, H14)

| Gesture | Behaviour |
|---|---|
| Hold Mute/Select | a voice encoder (or a caught voice fader) moves that param on all four voices by the same amount; OLED `ALL VOICES` / `DECAY` / `+24%` |
| Double-tap | latches it (OLED `ALL LATCHED`); tap again unlatches |
| SHIFT + Mute/Select | restores every param moved in the last gesture to its start values (`ALL RESTORED`) |

Each voice keeps its start value plus one shared change (unclamped), so the original spacing comes
back after hitting 0 or 1. Not on SEQ, PERFORM or MASTER FX (`VOICE PAGES ONLY`), not while a step
is held (step locks win), not while Solo/Arm is held (MOD hold wins), not for ALGO/MODE. A voice
whose ENGINE control is dark (PRK-4 `labels`) is left alone.

## PRK-4 · SEQ

Page 5 (Page ▸ from MOD; menu colour #5fd38a). Approved mock-up (2026-12-16):
https://claude.ai/artifact/EXgr18uS1TDF4JopyBWsJi (tabs "steps", "hold a step" and "RECORD").
Steps live in PRK-4's saved pattern (link `step` / `track` / `pattern` / `playhead`, not host params).

| Control | Behaviour |
|---|---|
| Track ◂ ▸ | no step held: select voice V1..V4 (lit where another voice exists). OLED `SEQ V2` |
| Track ◂ (steps held) | copy the first held step: trig, accent, chance, ratchet, odds and all locks. OLED `V2 TOM STEP 05 COPIED`; a step with a VCF switch lock is refused (`VCF: NO COPY`, the link cannot write it) |
| Track ▸ (steps held) | paste the copied step onto every held step. OLED `V2 TOM PASTED x3` (`NOTHING COPIED` before a copy) |
| Page ▲ (steps held) | clear every lock of the held steps, trig and options kept. OLED `V2 TOM LOCKS CLEARED`. With no step held Page ▲ changes page as before |
| SHIFT + Track ◂ / ▸ | copy / paste the selected voice's 16 steps (switch voice in between to copy a track to another voice). OLED `TRACK COPIED` / `TRACK PASTED` |
| SHIFT + RECORD | undo the last paste, track paste or lock clear (one level). OLED `V2 UNDO`; `NOTHING TO UNDO` |
| Buttons row 1 / row 2 | steps 1-8 / 9-16 of the selected voice. Tap = trig on/off (off also clears accent, chance, ratchet, odds, locks); SHIFT + tap = accent on/off (turns the trig on). LED: empty = dark, steps 1-4 and 9-12 faintly lit; trig = voice colour dim; accent = full; playhead (only while PRK-4 plays) and held steps = white |
| Encoder row 1, cols 1-8 | no step held: the voice's tune/decay/p1/p2/cut/drive/send/level (`<param>_n`, live, relative). Steps held: lock that param on the held steps, relative from the lock or the voice value; SHIFT + turn removes the lock. OLED `V2 STEP 9 CUT 0.62`. LED white while a held step has that lock |
| Encoder row 2, cols 1-6 | no step held: LEN 1..16, SHUFFLE 0..15, GROOVE off/A/B/C/RND, DIVIDE (x1 → /4/3 → /2 → /4 → /8), MULTIPLY (x1 → x3/2 → x2 → x4), PLAY MODE FWD/BWD/PP/RND; one notch per turn event, clamped. DIVIDE and MULTIPLY share PRK-4's one `rate` (the panel's DIVIDE/MULTIPLY keys); each lit when the rate is on its side of x1 |
| Encoder row 2, cols 1-3 (held) | CHANCE 100/90/50/25/10 %, RATCHET 1-5, ODDS off/1:2/1:3/1:4/1:8/2:3/3:4/4:5/7:8 (the panel's ODDS1/ODDS2). Setting a chance turns the trig on (like the panel); chance below 100 % clears odds; odds set chance to 100 % |
| Encoder row 3 | dark |
| Faders 1-4 | `level_1`..`level_4`, soft takeover; faders 5-8 dark |
| RECORD | toggles record (lit red; OLED `REC V2  STEP 7`, the selected voice's playing step). Off on leaving the page, on a profile switch and on reconnect. Needs the pattern (dark before) |
| PLAY | `transport` (SHIFT: `tap`), see PRK-4 · Transport; a host plugin answers `HOST TRANSPORT` |

A step press only toggles on release, and not if an encoder turned or a copy/paste/clear gesture
ran while it was held (like the panel). The page is dark until PRK-4 sent all four `pattern` events, is forgotten on a new
connection, and edits revert on `busy`/error or no echo within 1 s (`prk4/pending.rs`).

### SEQ · RECORD

While RECORD is lit the 16 buttons are pads: cols 1-2 V1, 3-4 V2, 5-6 V3, 7-8 V4 (voice colours),
top row = hit (dim, `trig` velocity 0.7, below PRK-4's accent threshold 0.75), bottom row =
accented hit (full, velocity 1.0); both buttons of a pair do the same. A pad always sends `trig`
and flashes white. If that voice's `playhead` is ≥ 0 (PRK-4 playing) it also writes a trig on the
step under the playhead with the pad's accent, PRK-4's own REC rule (panel `recordHit`: no
rounding, no micro; a step already on, accent or not, is left alone). Encoder row 1 while
recording: if the selected voice's playing step has a trig, the turn locks that param on it
(panel `voiceSet`); otherwise it edits the sound as usual. Written steps are not shown in pad
view; RECORD again returns to the step view. The playhead reaches the Hub at most ~30 times a
second, so a hit just after a step boundary can land on the previous step (same as PRK-4's own
REC in its window).

## PRK-4 · PERFORM

Page 6 (Page ▸ from SEQ; menu colour #ff4f8b). Approved mock-up "Page 5 · PERFORMANCE". Encoders and
faders move temporary offsets that PRK-4 adds on top of the saved sound (after p-locks and the LFO,
clamped 0..1; PRK-4 DECISIONS §44). Offsets are not host params, never written into the preset, and
cleared when PRK-4 loads a state. Same voice columns and colours as SOUND (cols 1-2 V1 … 7-8 V4).

| Control | Link | Behaviour |
|---|---|---|
| Encoder rows 1-3, A | `offset` `cut` / `drive` / `p1` | relative, 1/128 per detent, offset -1..+1. OLED `V2 CUTOFF +0.15`. LED brighter the larger the offset |
| Encoder rows 1-3, B | `offset` `p2` / `send` / `level` | as column A |
| Faders 1-7 | `offset` (sums) | macros M1-M7 (H15): bottom = neutral, position × depth added to each destination; soft takeover. OLED `M1 GLOBAL FILTER` / `4 DEST` / `50%` (M5 DELAY THROW defaults: V1/V3 `send`, global `bbd_feedback` and `master_send`, H18b) |
| Fader 8 | `offset` (sums) | M8 SCENE MORPH (H15b): bottom = scene A as captured (neutral), top = scene B, linear between; nothing until both scenes are stored; soft takeover. OLED `SCENE A>B` / `A SET  B --` / `42%` |
| Play | `offset` (none if unchanged) | store scene A (fader 8 below half) or B (half and above): our current offsets, without a jump |
| SHIFT + Play | `offset` | clear both scenes |
| SHIFT + fader A / B | `offset` `tune` / `decay` | absolute, centre = no offset, soft takeover from the current offset (moved under SHIFT by H15) |
| Button row 1, A | `trig` | TRIG; SHIFT: SOLO |
| Button row 1, B | `mute` | MUTE (SHIFT: MUTE) |
| Button row 2, A | — | HOLD fx: dark, PRK-4 has no FX hold/freeze (BBD: time, feedback, rate, depth, long, dark) |
| Button row 2, B | `offset_reset` voice | RESET that voice's offsets; lit while it has any |
| SHIFT + row 2, A | `filter_n` | VCF ▸ (host param, wraps) |
| SHIFT + row 2, B | `offset_reset` null | RESET all voices; lit while any voice has an offset |

Macro defaults: M1 GLOBAL FILTER all cutoffs, M2 DECAY all decays, M3 GLOBAL PITCH all tunes,
M4 DESTRUCTION kick/tom drive + snare/hat P1, M5 DELAY THROW all voice FX sends, M6 KICK MORPH kick
P1/P2/decay/drive, M7 BUILD UP snare P1/decay + hat decay/cutoff. PRK-4 gets one absolute offset per
(voice, param): the Hub sends manual + every macro's share, clamped -1..+1 (DECISIONS #17).
SHIFT RESET also returns the macros to neutral.

**ASSIGN (SHIFT + Solo/Arm, any page):** hold, touch a macro fader (1-7), touch a voice encoder on
any voice page or PERFORM, turn for ±depth (1/128 per detent), release Solo/Arm to save. OLED
`M3 GLOBAL PITCH` / `V2 TOM > TUNE` / `+12` (depth in %). SHIFT + touch removes a destination
(`REMOVED`); a fifth is refused (`4 DEST MAX`). Saved in `prk4_macros.json` and the settings export,
never in PRK-4 presets; fader positions and offsets are never saved.

Offset controls stay dark until PRK-4 sent `offsets` (an older PRK-4 never does), are forgotten on a
new connection, and revert on `busy`/error or no echo within 1 s (`prk4/pending.rs`). Values travel
on a 1/256 grid so PRK-4's f32 echo compares exactly.

## PRK-4 · MASTER FX

Page 7 (Page ▸ from PERFORM; menu colour #5bc8ff). Approved mock-up "Page 6 · MASTER FX": a global
page, not split in four. Same param plumbing as SOUND: encoders relative (1/128 per detent), faders
absolute with soft takeover, pending sets confirmed by PRK-4's `changed` echo, OLED `BBD TIME <PRK-4
text>`. A param on both an encoder and a fader shares one value: an encoder turn makes the fader
catch again (as MIXER's FX send). Nothing is sent on page entry. LEDs #5bc8ff; encoders brighter
with the value, switches lit when on; the voice sends in their voice colour.

| Control | Param | Behaviour |
|---|---|---|
| Encoder row 1, cols 1-4 | `bbd_time`, `bbd_feedback`, `bbd_rate`, `bbd_depth` | relative |
| Encoder row 1, cols 5-6 | `bbd_dark`, `bbd_long` | switch: turn right = on, left = off |
| Encoder row 1, cols 7-8 | `master_send`, `master_threshold` | relative (SEND, COMP THR) |
| Encoder row 2, cols 1-2 | `master_amount`, `master_volume` | relative (COMP AMOUNT, VOLUME); cols 3-8 dark |
| Encoder row 3, cols 1-4 | `send_1` … `send_4` | relative (FX SEND of V1..V4, voice colour; same param as the SOUND and MIXER right fader, which catch again after a turn); cols 5-8 dark |
| Faders 1-5 | `bbd_time`, `bbd_feedback`, `master_send`, `master_threshold`, `master_amount` | soft takeover |
| Faders 6-7 | — | dark |
| Fader 8 | `master_volume` | soft takeover |
| Button row 1, cols 1-2 | `bbd_long`, `bbd_dark` | toggle; lit when on |
| Button row 1, col 8 | — | Tap: dark (tap is SHIFT + Play, see Transport) |
| Button row 2, col 1 | `mute` ×4 | MUTE all (not a toggle); lit while all are muted. Ends solo |
| Button row 2, col 2 | `mute` ×4 | Unmute all; lit while any is muted. Ends solo |
| Button row 2, cols 7-8 | — | Stop / Play: dark (transport is the Play nav button, see Transport) |

MUTE all / Unmute stay dark until PRK-4 sent `mutes` and revert like any mute (`prk4/mutes.rs`).

## PRK-4 · Transport (every page but PERFORM, H18b)

| Control | Link | Behaviour |
|---|---|---|
| Play | `transport` | start if PRK-4's last `status` says stopped, else stop. Standalone only: a plugin answers `host transport`, OLED `HOST TRANSPORT` |
| SHIFT + Play | `tap` | tap tempo (standalone; same `HOST TRANSPORT` in a host) |

On PERFORM, Play and SHIFT + Play stay the scene store/clear (H15b). Home screen of the voice pages:
`138 BPM > | KIT 01*` from `status` (`>` = playing, `--` without a tempo; `KIT nn` for panel slots
1..16, else the kit name in capitals cut to fit 21 characters; `*` = modified; no kit part when
PRK-4 sends `kit: null` or no `kit`), the same line on the graphics and text-fallback screens.

## DFAM COMPANION (H19b, DECISIONS #28)

Picked like a PRK-4 instance (Mode, picker entry `DFAM COMPANION`). Page ◂ ▸: PANEL / STEPS, pop-up `PAGE n/2`.
Touch or move: OLED shows name, the Companion's text and a bar; in EXTERNAL (`hand_set`) the title is
`EXT: SET BY HAND` for every control but TEMPO, whose LEDs dim. SHIFT = fine (1/8).

| Control | 1 PANEL | 2 STEPS |
|---|---|---|
| Encoders row 1 | VCO DECAY, VCO 1 EG AMT, VCO 1 FREQ, 1>2 FM AMT, VCO 2 EG AMT, VCO 2 FREQ, NOISE/VCF MOD, TEMPO | PITCH 1-8 |
| Encoders row 2 | VCO 1 LEVEL, NOISE/EXT LVL, VCO 2 LEVEL, CUTOFF, RESONANCE, VCF EG AMT, VCF DECAY, VCA DECAY | VELOCITY 1-8 |
| Encoders row 3 | PITCH 1-8 | col 1-2 PITCH ROW / SCALE (dark: not on the link yet), col 8 VOLUME |
| Faders | VELOCITY 1-8 (soft takeover) | PITCH 1-8 (soft takeover) |
| Buttons row 1 | steps 1-8: LED = velocity, white = playhead, green = held; hold = PITCH/VELOCITY edit the held steps | same |
| Buttons row 2 | VCO 1 WAVE, HARD SYNC, VCO 2 WAVE, SEQ PITCH MOD, VCF, VCA EG (tap next, SHIFT back); TRIGGER, ADVANCE (not on the link yet) | same |
| Track ◂ ▸ | rotate pitch + velocity rows one step (16 sets) | same |
| Mute/Select | CONTROL ALL (hold + turn a PITCH/VELOCITY control = all 8); SHIFT+Mute restores | same |
| Solo/Arm, Rec | dark (no LFO, no recording) | same |
| Play | green while running; RUN/STOP stays in the Companion (no transport request yet) | same |

## LIRA-8 (plan L2 + L3b, DECISIONS #32, #33)

Picked like a PRK-4 instance (Mode, picker entry `LIRA-8`). Page ◂ ▸: VOICES / MOD, pop-up `PAGE n/2`.
Home: `LIRA-8`, `ORIG`, page name, preset name. Touch or move: OLED shows label, LIRA-8's text and a bar.
Encoders and faders are the same on both pages; LEDs use the mock-up colours, brightness = value.

| Control | 1 VOICES | 2 MOD |
|---|---|---|
| Encoders row 1 (amber) | TUNE 1-8 | same |
| Encoders row 2 (cyan) | SHARP 1-2, MOD 1-2, SHARP 3-4, MOD 3-4, SHARP 5-6, MOD 5-6, SHARP 7-8, MOD 7-8 | same |
| Encoders row 3 | PITCH 1-4, HOLD 1-4, PITCH 5-8, HOLD 5-8 (purple); LFO F-A, LFO F-B, DRIVE, DIST MIX (red) | same |
| Faders (soft takeover) | TIME 1, TIME 2, MOD 1, MOD 2, FEEDBACK, DELAY MIX (green); DRONE (both HOLDs), VOLUME (white) | same |
| Buttons row 1 (voices; idle dim amber `#5a4a20`, sounding yellow `#ffd84a`, latched green `#4caf50`, from LIRA-8's `voices` event) | press = plate touch, release = off; SHIFT+press = latch / unlatch | same |
| SHIFT + TUNE encoder | fine tune, 1/10 step | same |
| FUNC B (Mute/Select) | hold: all 8 voices on (`hold_all`) | same |
| SHIFT + FUNC B | release all latches | same |
| Buttons row 2 (pink: on full, off dim, 3-way by position) | FAST 1-2, 3-4, 5-6, 7-8, TOTAL FB, VIBRATO, SWITCH, LINK | SOURCE 1-2, 3-4, 5-6, 7-8 (3-way), AND/OR, DELAY MOD (3-way), LFO WAVE, QUANTIZE |
| Track ◂ ▸ | OLED "PRESETS: NEEDS LIRA-8 UPDATE" (no link request yet) | same |
| FUNC A (Solo/Arm), Rec, Play | dark, OLED "COMING IN A LATER UPDATE" (L4-L6) | same |

Leaving the profile (route change, quit) releases the Hub's momentary touches and hold-all on the
instance being left; latches stay. An older LIRA-8 (no L3a): OLED "VOICES: NEEDS LIRA-8 UPDATE" once.

## Instrument picker (any profile)

| Control | Action |
|---|---|
| Mode | Open the picker; press again to cancel (device reports `B6 1E vv`, vv ≠ 01; DECISIONS #9) |
| Any encoder, Page ◂ ▸, Track ◂ ▸ | Move the cursor (lit white) |
| Play (green) or any grid button | Select; the choice is remembered |
| (10 s without input) | Cancel |

List: each PRK-4 instance (`PRK-4 "track"`, or `PRK-4 pid N`), AVOCADO DRUMS (while its link is up),
ABLETON LIVE, GENERIC MIDI. While the picker is open, no control reaches the instrument; the release
of the press that selected is swallowed too. Open: Page ◂ ▸ and Track ◂ ▸ lit white, Play green.

The menu bar item and window offer the same choices plus automatic.
The menu bar item always lists **PRK-4** (the standalone app) after Automatic, even when it is not
running: a click launches `/Applications/PRK-4.app` if needed, brings it to the front, and picks it
once it links (up to 10 s; if it never links a status line says so and the previous choice stays).
A running standalone appears only once, as "PRK-4"; plugin instances keep their own entries, and
picking one also brings its host app to the front (DECISIONS #26).

## AVOCADO DRUMS (pass-through)

Every control, including Shift, Page ◂ ▸, Track ◂ ▸ and the Nav buttons, goes unchanged to AVOCADO
DRUMS over its link as an input event; the OLED shows the frame AVOCADO DRUMS renders and the LEDs
its colours, so its pages behave as when it owns the device (its own chart applies). Only Mode stays
with the Hub (picker). Controls still held when the profile is left are released towards AVOCADO
DRUMS. Nothing is sent while its link is down.

## Echo (no instrument)

Test profile, pages ECHO 1 / ECHO 2: the OLED shows the last control touched and its value (raw
fader value, encoder delta, ON/OFF, TOUCH/LET GO). It changes nothing.

## Ableton Live

The Hub sends LEDs off, display release `04 35 00`, DAW mode off `9F 0C 00`, then closes the
`LCXL3 DAW` ports. Live's own Launch Control XL 3 script takes them over. Back: pick an instrument
or AUTO in the menu bar item or window, or run `xl-control-hub --pick auto` while the Hub runs (it
writes `choice.json`; the running Hub reopens the device within a second). The Hub cannot see Mode
while handed back. A remembered hand-back is applied at start before the ports are opened.

## Generic MIDI

Same release as Ableton Live; the device is back in Standalone and sends its current Custom mode on
the `LCXL3 MIDI` port for any app. Back: the menu bar, or `xl-control-hub --pick auto`, as above. `--pick` also
takes `drums`, `ableton`, `generic` or `prk4:<pid>-<instance>`.
