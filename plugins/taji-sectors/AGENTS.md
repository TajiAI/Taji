# taji-sectors

A window-only Taji plugin: one pane, `taji-sectors.map`, a treemap of an index's members. No backend, no `Cargo.toml`, no `taji-sdk`.

## Files

- `taji-plugin.toml`: manifest, grant `constituents`, pane `taji-sectors.map` reading `/get/constituents`, its icon `ui/icon.svg`.
- `ui/plugin.tsx`: the pane, `ui/sectors.css` its sheet. `Chart`, `treemap` and `stepped` come from `@taji/plugin/chart`; `useRows` from `@taji/plugin`.
- `fixtures/constituents.jsonl`: 503 synthetic members, the rows `check` draws the pane from: line 1 `{"item": "<class>:<symbol>"}`, then one batch `{"knowable_utc", "rows"}` a line; the newest batch is drawn.

## Check

Run from inside a Taji checkout; outside one the `pane` step skips.

```sh
taji plugin check .
taji plugin check . --bless   # when a change to the picture is meant
```

`check` packs `ui/plugin.tsx`, draws the pane at 960 by 600 from `fixtures/` and compares it with `golden/pane.map.png`. It fails a `Chart` that states `"rects": 0`.

## Rules

- Never edit `golden/` by hand; `--bless` regenerates it.
- The kernel computes, the pane draws: a figure with trading meaning is a column a read serves, not one the pane computes.
- `taji plugin dev` plays fixtures to a backend, so it refuses a plugin with no `[process]`.

The pane guide is `docs/plugins/pane.md` in the Taji checkout.
