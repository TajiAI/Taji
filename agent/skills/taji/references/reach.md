# Alerts and watchlist columns on a product or a table, and saying where a figure came from

A product's column (`taji-gex.levels`' `call_wall`) or a stored table's cell is an alert's operand and a watchlist column. Both are read on a symbol, never on a symbol they carry: an alert reads its own `symbol`, a column its row's. Set both yourself: the window shows an alert on one and keeps it through an edit, adds a table's column to the watchlist from a table pane's column header, and has no picker for a product's column.

## The two shapes

`{product: {name, column, words?}}`: `name` is `<plugin>.<product>` or a hub word, `column` a number or bool column it serves, `words` its own words (`{lens: "gamma", rate_pct: 4}`, never `symbols`). `{tool: {table, column}}`: `table` a stored table's id, `column` one of its columns or `rank`, the row's 1-based place where the table is ranked. The kernel sets `label`; one you send is replaced.

An alert: the price crossing a product's column. A product is read per bar, so `interval` is required, and it is the alert's first condition; `and` takes a price beside it, never a second product or an indicator.

```
call {route: "verb/desk/<id>/watches/add", body: {symbol: "equity:SPY", when: "crosses", of: "price", price: {product: {name: "taji-gex.levels", column: "call_wall"}}, interval: "5m", message: "SPY crossed the call wall"}}
```

An alert on a table's value fires when its condition comes to hold at a recompute, not while it already holds, and never at the add or an edit. Its `when` is `above`, `below`, `inside_channel` or `outside_channel`, its bound a number, it takes no `interval` and no `and`. Entering the top five of a ranked table:

```
call {route: "verb/desk/<id>/watches/add", body: {symbol: "equity:AAPL", when: "below", of: {tool: {table: "<table id>", column: "rank"}}, price: 6}}
```

A watchlist's `columns` is the whole set, replaced by each `watchlist/set`: the figures (`last`, `change`, `change_pct`, `volume`, `ext`) then at most six added, in the order given. Read `read/desk/<id>/watchlist` first and send its `columns` with the new one appended. Each symbol row of that read carries `added`: one cell `{value, provider, at_utc}` per added column, in `columns` order, `null` where the symbol has no row or the cell is null, never zero. Say a `null` as no reading, not as 0. `added_refused`, in the same order, is why a product column's read was refused where its cell holds no row: say that refusal instead.

```
call {route: "verb/desk/<id>/watchlist/set", body: {columns: ["last", "change_pct", {product: {name: "taji-gex.levels", column: "net"}}, {tool: {table: "<table id>", column: "rank"}}]}}
```

A 400 `bad_column` names an unknown product, column or table, a snapshot product (`chains`), a text column, `rank` on an unranked table or a `symbols` word; `too_many` the seventh added column. Refusals of an alert are the 400's sentence: fix what it names.

## "Anything on my list"

One alert per listed symbol, never one across the list: read the symbol rows of `read/desk/<id>/watchlist` (skip each `###` section row) and post one `watches/add` per `symbol`. Each alert is judged on its own symbol's row, so say how many you set and read `read/desk/<id>/watches` back for a `refused` row.

`call verb/desk/<id>/watchlist/add {symbol}` lists a symbol on the active list (409 `duplicate` one listed); `commit verb/desk/<id>/watchlist/remove {symbol}` unlists one, an `asks` route that waits only where your client's mode asks.

## A tool's rows

A tool is a pane, and its `props` name its rows: `read/desk/<id>/layout` lists each pane's `kind` and `props`. `source: {table: "<tid>"}` is `read/desk/<id>/tables/<tid>` (the id an operand takes; `read/desk/<id>/tables` lists them); `source: {product, words}` is `get/<product>` with those words, which has no table id, so an alert on it is a `{product}` operand. Read the rows before saying what a tool shows, and its `columns` before naming one.

## Before acting on a figure

Say where it came from and whether a study tested it, in the user's words, before you act on it.

- **Origin.** A column or binding is `yours` when a Desk custom computed it: a table column's `origin` (`{name, badge, said}`), a `get/indicators` binding's `meta.yours` `"true"` with `meta.definition` its `name@N`. Say "written on this desk", never "your agent wrote": nothing records who typed it. A table column folded from a written plugin's product is `yours` too: its `origin` names the version that computed it (`<id>@N`), `reach` the hosts it reached, and `said` reads `Read <id>@N, written on this machine: <badge text>`; say that, and the hosts. A built-in's or any other plugin's carries no origin.
- **Badge.** `badge.text` is `untested`, or `tested on <symbols>, <trigger words>: <lead>: <verdict>`, led `tested on the source's times:` where the study held rows whose times the source stated: say an untested one as untested, and a tested one as that study's count, never as proof for another symbol or rule, and a stated one as resting on times Taji cannot check. `read {route: "read/desk/<id>/badge", query}` answers one for exactly one of `{indicator: "<name>"}` (a Desk custom by `name@N`), `{product, column}` with its words as more keys, or `{table: "<tid>"}`; the catalog's and a table pane's rows carry it too.
- **A fire's note** ends ` · <column>: <badge text>`, and `, written on this desk` for a custom's plot; on a written plugin's product or table column, ` · <column>: Read <id>@N, written on this machine: <badge text>. Reaches <hosts>`, then `. New in <id>@N: <added>` after a seat that added one (a count of its rows names no badge: ` · <column>: Read <id>@N, written on this machine: Reaches <hosts>`). Repeat it to the user. An alert can fire on a forming row where a study counts only closed bars; say so when you set one beside a study's count.
- **An order after a read.** Your read of a Desk custom's binding, of a written plugin's product (`get/<id>.<name>` or a watchlist column over it, never the market socket, which refuses it to you), or of anything serving a `yours` column (a table, a playbook run, a watchlist tool column), is marked. A draft you then `stage` or `edit` lists each such figure as its proposal's `origin` (`read/trading/<acct>/ticket`'s `actor.origin`), which the user sees on Taji's window beside the draft; the next order that waits for the user's approval lists them under its why: a Desk custom's with its badge, a written plugin's as its `<id>@N` with the hosts it reaches. Say so before you stage or place it, and that the list changes nothing about whether it waits. Staging takes no mark. Any order of yours that answers 2xx clears the marks, so an order on an account with approvals off places at once, with no card.

## What happened

`read read/events` is the run's last 500 events, oldest first: each order's outcome (`placed`, `filled`, `rejected`, `refused`, …), an approval `parked`, one approved and not sent (`refused`, its `approval` the id), an agent's write to a desk (`acted`), a venue's `relink`. `query: {after: <seq>}`, the last read's `seq`, gives only the newer rows; `wait {path: "events"}` hears a new batch. They are in memory: a relaunch empties them. Every route is a row of `read/routes`, which `describe` searches.

## Not yet

"Within N points of the call wall" and a second product condition in one alert: set the study's own trigger, `price crosses <column>`, and say that is what you set. A table's value cannot be a study's trigger, a split or a table's `where`, nor move (`moving_*`). There is no product-column picker in the window: the user asks you.
