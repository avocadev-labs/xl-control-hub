# PRK-4 link protocol (v1)

DFAM Companion (hello `plugin` "DFAM COMPANION") speaks the same v1 with list/get/set/subscribe,
`changed`, `status` (`bpm` null, plus `mode` and `hand_set`) and its one-step `playhead`.

LIRA-8 (hello `plugin` "LIRA-8", LIRA-8-rs `crates/lira8-app/src/link/`, plan L1) speaks v1 with
list/get/set/subscribe, `changed` and `preset` (`rev`, `name`: the loaded preset's name; the Hub lists
again). Ids are LIRA-8's Pd keys (`tune-1`, `hold-1234`...); `steps` is null for sliders, 2 for toggles,
the choice count for choices; `params` entries also carry `kind`, `min`, `max`, `choices`, `raw`.
Every `set` is echoed with a `changed`. It has no preset prev/next request yet (DECISIONS #32).
Voices (LIRA-8-rs L3a, branch `l3a-plate-link`; Hub L3b, DECISIONS #33): requests
`{"type":"touch","voice":1..8,"on":bool,"latch"?:true}` (the link is a third plate sensor source;
`latch:true` uses the latch mask, which only a release that also says `latch:true` clears) and
`{"type":"hold_all","on":bool}` (all 8 plates in their own mask, latches survive), each answered
`ok` or `error`; event `{"type":"voices","on":[bool ×8],"latched":[bool ×8]}` (`on` = sounding from
any source), sent on change and once right after the subscribe `ok`. When the last link client
drops, LIRA-8 clears link touches and hold_all but keeps latches. An older LIRA-8 answers `touch`
with `error`: the Hub shows "VOICES: NEEDS LIRA-8 UPDATE" once and sends no more voice requests.

Hub ↔ PRK-4 plugin instance, DECISIONS #3 and #6. Design, limits and security choices: PRK-4
`docs/DECISIONS.md` §34 (closed-panel sets: §36) (the one decision reference for both sides). Implemented in PRK-4 `crates/prk4-plugin/src/link/`
(server) and here in `crates/hub/src/link/` (client).

## Transport
- One Unix domain socket per plugin instance:
  `~/Library/Application Support/XLControlHub/sock/<pid>-<instance>.sock` (`XLCH_SOCK_DIR` overrides
  the folder on both sides). `<instance>` counts plugin instances within the host process from 1.
- The plugin creates the socket in its first `initialize` and removes it when the instance is
  destroyed.
- Stale sockets: a `.sock` file is removed (by either side) only when connecting fails with
  `ConnectionRefused` AND the pid in its name is not running (`kill(pid, 0)`); never a file with the
  remover's own pid. The Hub connects only to new files; a known instance stays listed while its
  file exists and its pid runs (each connection makes the plugin send a `hello`).
- Frame: 4-byte big-endian length, then that many bytes of UTF-8 JSON (one object). Max 1 MiB.
- Every object has `"type"`. Unknown fields are ignored; a breaking change bumps `v`.

## Plugin → Hub
| type | fields | when |
|---|---|---|
| `hello` | `v` (1), `plugin` ("PRK-4", "DFAM COMPANION", "QUASAR-23" or "LIRA-8"), `version`, `pid`, `instance`, `track` (string or null) | first frame on every connection |
| `params` | `params`: [{`id`, `name`, `value`, `text`, `steps`}] | reply to `list` |
| `value` | `id`, `value`, `text` | reply to `get` |
| `ok` | | reply to `set`, `subscribe` |
| `error` | `message` (`unknown param <id>`, `panel-closed`, `busy`, `bad request: ...`) | failed request; invalid JSON or an unknown `type` gives `bad request: ...` and the connection stays open |
| `changed` | `id`, `value` | subscribed: a parameter moved (panel, automation, preset load, Hub) |
| `preset` | `rev` | subscribed: state or preset loaded (re-read with `list`) |
| `mutes` | `on`: [bool ×4] | subscribed: right after a `subscribe` reply, then whenever a voice mute changes (panel, Hub, state or preset load); optional, H3b |
| `routes` | `routes`: [{`dest`: null or a voice param name, `depth`: 0..7} ×4] | subscribed: right after `mutes` on subscribe, then whenever a voice's LFO route changes (panel, Hub, state or preset load); optional, H5 |
| `offsets` | `values`: [[f32 ×8 in `tune`,`decay`,`p1`,`p2`,`cut`,`drive`,`send`,`level` order, -1..1] ×4], `global`?: [f32 ×8 in `bbd_time`,`bbd_feedback`,`bbd_rate`,`bbd_depth`,`master_volume`,`master_send`,`master_threshold`,`master_amount` order] | subscribed: right after `routes` on subscribe, then whenever an offset changes; optional, H7; `global` since PRK-4 §51 (absent = all 0) |
| `status` | `bpm` (f or null), `playing` (bool), `clock` (`host` or `internal`), optional `kit` (`{name, number: 1..16 or null, modified}` or null) | after `hello`, on subscribe, then on change at most every 250 ms; optional, PRK-4 DECISIONS §51; `kit` from PRK-4 8164788 (§52), absent in older PRK-4 = no kit shown |
| `pattern` | `voice` (1..4), `track`: PRK-4 panel form {`len` 1..16, `dir` 0..3 FWD/BWD/PP/RND, `rate` 0..7 (`/8 /4 /2 /4/3 x1 x2 x3/2 x4`), `groove` 0..3 A/B/C/RND or 4 off, `shuffle` 0..15, `mute`, `solo`, `steps` [{`on`, `acc`, `prob`, `rat` 1..5, `cond` null or [a,b], `locks` null or {param: 0..1}, `swl`? {`algo`?, `mode`?, `vcf`?}, `eng`? [0..1 or null ×6 in `e f g h crush ring` order]} ×16]} | subscribed: one per voice after `routes` on subscribe, then for each voice whose row changes (any source); optional, H6a |
| `labels` | `voices`: [{`algo` 0..3, `mode` 0..3, `labels`: [L ×6 in P1, P2, E, F, G, H order]} ×4], `table`? [voice][algo 0..2][mode 0..2][L ×6]; L = {`long`, `short`} or null (no name: the Hub shows the control dark) | after `hello`, `params` and on subscribe (with `table`), then when any ALGO/MODE host param changes (without `table`); optional, PRK-4 DECISIONS §50 |
| `playhead` | `pos`: [step 0..15 or -1 stopped ×4] | subscribed: after the `pattern`s on subscribe, then whenever a playhead moves (at most ~30 Hz); optional, H6a. DFAM Companion sends `pos`: [step 0..7 or -1 stopped] (one entry, one 8-step sequencer; DECISIONS #28) |

Replies come in request order; any event may arrive between them.

## Hub → Plugin
| type | fields |
|---|---|
| `list` | |
| `get` | `id` |
| `set` | `id`, `value` (normalized 0..1, clamped) |
| `subscribe` | `on` (default true) |
| `mute` | `voice` (1..4), `on` (bool): the panel's per-voice mute, saved with the pattern; replies `ok` (optional, H3b) |
| `route` | `voice` (1..4), `dest` (`null` = off, or `tune`/`decay`/`p1`/`p2`/`cut`/`drive`/`send`/`level`), `depth` (0..7 → 0.1..0.8): the voice's LFO route, saved with the pattern (no host param); unknown dest or depth is `bad request: ...`; replies `ok` (optional, H5) |
| `step` | `voice` (1..4), `step` (1..16), any of `on`, `accent`, `prob` (1/0.9/0.5/0.25/0.1), `ratchet` (1..5), `cond` ([a,b], 1 ≤ a < b ≤ 8, or null), `lock` {`param`: voice param name (0..1), `e`/`f`/`g`/`h`/`crush`/`ring` (0..1) or `algo`/`mode` (0, 1 or 2), `value` null clears}: panel rules (off resets the step, accent turns it on, chance < 1 clears odds, odds set chance 1); any invalid field is `bad request: ...` and nothing changes; replies `ok` (optional, H6a) |
| `track` | `voice` (1..4), any of `len`, `dir`, `rate`, `groove`, `shuffle` (ranges as in `pattern`); replies `ok` (optional, H6a) |
| `offset` | `voice` (1..4), `param` (voice param name), `value` (-1..1, absolute): temporary offset PRK-4 adds after locks and LFO, clamped 0..1; not a host param, never saved, cleared on state load; out of range is `bad request: ...`; replies `ok` (optional, H7, PRK-4 DECISIONS §44) |
| `offset` (global) | no `voice`, `param` one of the `offsets.global` names, `value` -1..1: BBD/master offset, ramped in PRK-4; same rules as a voice offset (optional, PRK-4 §51) |
| `offset_reset` | `voice` (1..4, or `null`/absent = all, global row included): clear offsets; replies `ok` (optional, H7) |
| `transport` | `play` (bool): standalone PLAY/STOP; in a host plugin the reply is `error` `host transport` (optional, PRK-4 §51) |
| `tap` | tap tempo (standalone; the first tap only answers `ok`); in a plugin `error` `host transport` (optional, PRK-4 §51) |
| `trig` | `voice` (1..4), `velocity` (above 0 up to 1, default 1; 0 or less is `bad request: ...`, as MIDI velocity 0 is a note-off; accent at the MIDI note-on threshold): hit the voice now; replies `ok` (optional, H3b) |

`mute` and `trig` are optional v1 additions (protocol stays v1). An older PRK-4 answers them
`bad request: ...` and never sends `mutes`; the Hub only uses them after a `mutes` event, so its
MUTE/TRIG/SOLO buttons stay dark there. Both reply `busy` when PRK-4's audio queue is full.
`route` (H5) works the same way: the Hub's DEST/DEPTH controls stay dark until a `routes` event,
and `busy`, an error or no echo within 1 s reverts them to the last reported route.
`step`/`track` (H6a, PRK-4 DECISIONS §41) likewise: the SEQ page is dark until all four `pattern`
events arrived. `offset`/`offset_reset` (H7): the PERFORM page is dark until an `offsets` event.
There is no transport request (the host owns PLAY), so the Hub's PLAY stays dark.

## Values and ids
- `id` = the nih-plug parameter id, frozen in PRK-4 `tests/snapshots/param_ids.txt` (e.g. `tune_1`).
- E1/E2 added `e_N f_N g_N h_N crush_N ring_N` (0..1) per voice.
- `value` is always normalized 0..1 (unmodulated); `text` is PRK-4's display string; `steps` is the
  step count for switches, `null` for continuous knobs.

## Limits (v1)
- Max frame 1 MiB: a longer length header closes the connection (checked as bytes arrive).
- Max 8 clients per instance; extra connections are closed right after accept.
- Permissions: socket folder 0700, each socket 0600 (only the logged-in user).
- A client that cannot take a whole frame within 250 ms is dropped by the plugin. The Hub drops its
  connection on any request error (the stream may be mid-frame) and reconnects on the next scan; the
  link runs on its own Hub thread, never on the controller loop.
- `set` goes through nih-plug's `GuiContext` (begin/set/end, so host automation and undo see it), the
  only host-visible path nih-plug offers. With the panel open its ~30 Hz poll applies it; with the panel
  closed (macOS) PRK-4 applies it on the host main queue with the context kept when the panel was last
  closed. That context is kept only if audio had been processed since the instance's last activation,
  and the host's deactivate drops it (to free the instance; this relies on the host contract that an
  instance whose audio ran is deactivated before it is destroyed). So closed-panel sets work once the panel
  was open at least once while audio has been running since activation; otherwise (never opened, closed
  before audio ran, after a deactivate or a state reload without audio) they fail with `panel-closed`,
  and opening and closing the panel while audio runs fixes it. PRK-4 `docs/DECISIONS.md` §36.
- `track` is always null: nih-plug does not expose the host's track name.
- Echo latency ~33 ms (the plugin diffs parameter values at ~30 Hz on its link thread).

PRK-4 clears every link offset (voice and global) when its last subscriber drops; the Hub treats a
reconnect as a fresh start (forgets its macro state, sends nothing).
