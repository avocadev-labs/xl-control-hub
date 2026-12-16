# PRK-4 link protocol (v1)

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
| `hello` | `v` (1), `plugin` ("PRK-4"), `version`, `pid`, `instance`, `track` (string or null) | first frame on every connection |
| `params` | `params`: [{`id`, `name`, `value`, `text`, `steps`}] | reply to `list` |
| `value` | `id`, `value`, `text` | reply to `get` |
| `ok` | | reply to `set`, `subscribe` |
| `error` | `message` (`unknown param <id>`, `panel-closed`, `busy`, `bad request: ...`) | failed request; invalid JSON or an unknown `type` gives `bad request: ...` and the connection stays open |
| `changed` | `id`, `value` | subscribed: a parameter moved (panel, automation, preset load, Hub) |
| `preset` | `rev` | subscribed: state or preset loaded (re-read with `list`) |
| `mutes` | `on`: [bool ×4] | subscribed: right after a `subscribe` reply, then whenever a voice mute changes (panel, Hub, state or preset load); optional, H3b |
| `routes` | `routes`: [{`dest`: null or a voice param name, `depth`: 0..7} ×4] | subscribed: right after `mutes` on subscribe, then whenever a voice's LFO route changes (panel, Hub, state or preset load); optional, H5 |

Replies come in request order; `changed`/`preset` may arrive between them.

## Hub → Plugin
| type | fields |
|---|---|
| `list` | |
| `get` | `id` |
| `set` | `id`, `value` (normalized 0..1, clamped) |
| `subscribe` | `on` (default true) |
| `mute` | `voice` (1..4), `on` (bool): the panel's per-voice mute, saved with the pattern; replies `ok` (optional, H3b) |
| `route` | `voice` (1..4), `dest` (`null` = off, or `tune`/`decay`/`p1`/`p2`/`cut`/`drive`/`send`/`level`), `depth` (0..7 → 0.1..0.8): the voice's LFO route, saved with the pattern (no host param); unknown dest or depth is `bad request: ...`; replies `ok` (optional, H5) |
| `trig` | `voice` (1..4), `velocity` (above 0 up to 1, default 1; 0 or less is `bad request: ...`, as MIDI velocity 0 is a note-off; accent at the MIDI note-on threshold): hit the voice now; replies `ok` (optional, H3b) |

`mute` and `trig` are optional v1 additions (protocol stays v1). An older PRK-4 answers them
`bad request: ...` and never sends `mutes`; the Hub only uses them after a `mutes` event, so its
MUTE/TRIG/SOLO buttons stay dark there. Both reply `busy` when PRK-4's audio queue is full.
`route` (H5) works the same way: the Hub's DEST/DEPTH controls stay dark until a `routes` event,
and `busy`, an error or no echo within 1 s reverts them to the last reported route.

## Values and ids
- `id` = the nih-plug parameter id, frozen in PRK-4 `tests/snapshots/param_ids.txt` (e.g. `tune_1`).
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
