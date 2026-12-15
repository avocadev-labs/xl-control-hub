# PRK-4 link protocol (v1)

Hub ↔ PRK-4 plugin instance, DECISIONS #3 and #6. Implemented in PRK-4 `crates/prk4-plugin/src/link/`
(server) and here in `crates/hub/src/link/` (client).

## Transport
- One Unix domain socket per plugin instance:
  `~/Library/Application Support/XLControlHub/sock/<pid>-<instance>.sock` (`XLCH_SOCK_DIR` overrides
  the folder on both sides). `<instance>` counts plugin instances within the host process from 1.
- The plugin creates the socket in its first `initialize` and removes it when the instance is
  destroyed. A `.sock` file that refuses connections is stale (crashed instance): either side
  removes it.
- Frame: 4-byte big-endian length, then that many bytes of UTF-8 JSON (one object). Max 1 MiB.
- Every object has `"type"`. Unknown fields are ignored; a breaking change bumps `v`.

## Plugin → Hub
| type | fields | when |
|---|---|---|
| `hello` | `v` (1), `plugin` ("PRK-4"), `version`, `pid`, `instance`, `track` (string or null) | first frame on every connection |
| `params` | `params`: [{`id`, `name`, `value`, `text`, `steps`}] | reply to `list` |
| `value` | `id`, `value`, `text` | reply to `get` |
| `ok` | | reply to `set`, `subscribe` |
| `error` | `message` (`unknown param <id>`, `panel-closed`, `busy`, `bad request: ...`) | failed request |
| `changed` | `id`, `value` | subscribed: a parameter moved (panel, automation, preset load, Hub) |
| `preset` | `rev` | subscribed: state or preset loaded (re-read with `list`) |

Replies come in request order; `changed`/`preset` may arrive between them.

## Hub → Plugin
| type | fields |
|---|---|
| `list` | |
| `get` | `id` |
| `set` | `id`, `value` (normalized 0..1, clamped) |
| `subscribe` | `on` (default true) |

## Values and ids
- `id` = the nih-plug parameter id, frozen in PRK-4 `tests/snapshots/param_ids.txt` (e.g. `tune_1`).
- `value` is always normalized 0..1 (unmodulated); `text` is PRK-4's display string; `steps` is the
  step count for switches, `null` for continuous knobs.

## Limits (v1)
- `set` is applied by the open PRK-4 panel on the GUI thread (the only host-visible path nih-plug
  offers); with the panel closed it fails with `panel-closed`. Open question for H3.
- `track` is always null: nih-plug does not expose the host's track name.
- Echo latency ~33 ms (the plugin diffs parameter values at ~30 Hz on its link thread).
