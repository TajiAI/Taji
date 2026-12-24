# Composing a desk

A desk is built from parts the kernel lists, in one post. Go in this order.

1. **Read the parts, by `kind` or `q`, never whole** (about 400 KB): `read {route: "read/catalog", query: {kind: "pane,product", q: "order book"}}`. `kind` is a comma list of `indicator`, `layer`, `pane`, `product`, `playbook`, `plugin`; `q` keeps the ten rows that best share a word with it. A row's `id` is what a recipe names, `schema` its settings, each `readiness[].sentence` whether a class has its data. One row whole: `read/catalog/<kind>/<id>`. `read/desk/<id>/catalog` adds that desk's customs and saved playbooks. An answer past 24,000 bytes holds whole rows and a `meta.cursor`: `read` again with `cursor` alone for the next page, or narrow `q` or `kind`.
2. **Draft the recipe** from the picture or the description: one layout per tab of the strip, panes in its tree, each pane's `kind` a `pane` row's `id`, a chart's indicators by `definition`. Give a chart a `symbol` and `timeframe` where the picture shows them; absent, it takes the active chart's. `instructions` are the user's words alone, never yours.
3. **Dry-run it:** `call {route: "verb/desks/new", body: {name, recipe, dry: true}}` builds nothing and switches nothing. 400 `bad_recipe` lists every fault as `<path>: <why>`; fix them all, post again. The answer's `text` is the requirements sheet and `items` its rows (`ready`, `no_data`, `not_built`, each with `path` and `sentence`). Say the sheet in the user's words: what will show, and for each `no_data` item what it needs and who would serve it (the sentence names the provider to link or turn on); a `not_built` item is a part no one holds, so offer to drop it.
4. **Build on their yes:** the same post without `dry`. The new desk becomes the active one, so the window shows it; its answer carries `desk`, `path` and the canonical `recipe`.
5. **Check the build:** `read read/desk/<id>/recipe`'s `recipe` equals the answer's; `left_out` names what no recipe carries (drawings, notes, `DESK.md`). A pane the desk draws empty is in `read/desk/<id>/layout`, its `state` and `sentence`.
6. **Keep a method** the user will want again with `call {route: "verb/desk/<id>/playbooks/write", body: {id, question, params, steps, card, when, say, never, keep, desk, note?}}`, `desk` a recipe like this one with `$param` where the playbook's params go, and `note` an optional one-line note up to 1 KiB. Then `desks/new` with `playbook: {id, desk: "<id>", params}` builds the next desk from it. `id` is lowercase words and hyphens; a shipped id is taken (`run`, `runs`, and `write` are taken too). A second write of an `id` keeps the first and stores the next version, seating the newest (identical text stores nothing and seats the newest); list versions with `read read/desk/<id>/playbooks/<playbook>/versions`, read one version with `read read/desk/<id>/catalog/playbook/<id>@<N>`, and revert/seat with `call verb/desk/<id>/playbooks/<playbook>/seat {version}`.

A study card or table docked with `layout/keep` reruns after each close of its bars; with `due: "pre_open"` it reruns at 09:00 New York on each session day instead, ready at the open.
A plain `desks/new {name, instructions}` is the Trading layout on the active chart.

## A desk from screenshots

- Read each attached image. Name each tool as its screen or the user names it, never a brand guessed from looks.
- Before drafting, post what you read, which the user sees as cards: `call {route: "verb/ui/sources", body: {desk, items: [{name, image, parts}]}}`. One item per image in attach order; `image` is its 0-based index; `parts` are the 1 to 3 things you will rebuild.
- Give each pane drawn from a picture `from: "<tool>"`.
- A panel no `pane` row serves, say so and leave it out; then the dry run above.

## A recipe

A chart of `equity:SIMA` with an SMA over a table of two symbols, the table computed at build:

```json
{
  "name": "Sim pair",
  "dry": true,
  "recipe": {
    "layouts": [{
      "name": "Main",
      "tree": {"split": {"dir": "col", "at": 14,
        "a": {"stack": {"panes": [
          {"kind": "chart", "symbol": "equity:SIMA", "timeframe": "D",
           "indicators": [{"definition": "sma"}]}]}},
        "b": {"stack": {"panes": [
          {"kind": "taji.table", "props": {"source": {"table": "t"}}}]}}}}
    }],
    "tools": [{"table": {"as": "t", "universe": {"list": ["equity:SIMA", "equity:SIMB"]}, "columns": ["last"]}}]
  }
}
```

- `at` is the split's line of the canvas's 24; `dir` `col` puts `a` above `b`. A `stack` is tabs, `active` the one drawn.
- A tool is a `table`, `rank` or `study` step as `playbooks/run` takes it, named by `as`; a pane, an alert operand or a watchlist column names it by that `as`. `read` steps are refused.
- Members left out take their defaults: `active` 0, a layout's `sync`, `alerts`, `customs`, `playbooks`, `watchlist`, `watchlists`, an indicator's `params`.
- Alerts are `watches/add` bodies; a custom is `{name, source}`, its Rust source as `references/indicators.md` writes it.

## Comparing instruments for an idea

`call {route: "verb/desk/<id>/instruments/compare", body: <ask>}` prices 1 to 8 candidates over a kept study's session paths (its first path row's lines; `split: {index, above}` keeps one split side's listed sessions). The answer is kept as `cmp-<n>` (the newest 16, lost on relaunch); asked for the chosen row in the user's ticket, `draft/stage` it with `compare: "cmp-<n>"` and the ticket's `actor.instruments` serves it. The ask:

- `study` a kept study run's id on this desk; `side` `buy|sell`; `entry`, `stop`, `take` on the study's symbol (a buy's stop under `entry`, its take above; a sell's the reverse).
- `candidates`: `{kind: "item", symbol: "future:NQZ26" | "equity:QQQ", qty, price}` (`price` the item's own price now; the stop and take move by the idea's percent from it); `{kind: "spread", symbol: <underlying>, price, qty, legs: [{instrument: "option:<OCC>", side, ratio}]}` (1 to 4 option legs, every short call covered); `{kind: "event", label}` (served unpriced).

```
call {route: "verb/desk/<id>/instruments/compare", body: {study: "<run id>", side: "sell", entry: 500, stop: 505, take: 490, candidates: [
  {kind: "item", symbol: "future:NQZ26", qty: 1, price: 21000},
  {kind: "item", symbol: "future:MNQZ26", qty: 10, price: 21000},
  {kind: "item", symbol: "equity:QQQ", qty: 100, price: 500},
  {kind: "spread", symbol: "equity:SPY", price: 600, qty: 2, legs: [
    {instrument: "option:SPY261211P00600000", side: "Buy", ratio: 1},
    {instrument: "option:SPY261211P00595000", side: "Sell", ratio: 1}]},
  {kind: "event", label: "SPY closes down"}]}}
```

Each row of `rows` has `label`, `account`, `at_risk`, `reward`, `costs` (the routed row's `cost.all_in`), `ev_per_usd`, `terms` and `why`. A null figure says why in `why`; read `basis` and `idea` to the user as written. Stage the row the user picks; `ev_per_usd` is the study's after-cost figure, not a forecast.

Refusals: 400 `bad_ask` (no or over 8 candidates, a stop or take on the wrong side, an item that is no future or equity, bad legs, an uncovered short call, a split the study lacks); 404 `not_found` (no such study on the desk, or one with no card), `not_listed` (a split side above the floor lists no sessions: drop `split`), `desk`; 409 `no_sessions` (no full path), `no_multiplier` (a spread's legs state none).
