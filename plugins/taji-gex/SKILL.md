---
name: taji-gex
description: "Dealer gamma, delta, vanna, charm and vega exposure estimated from an option chain: at spot, by strike, by hypothetical spot and by expiry, and alerts on its regime flip."
---

## GEX

Dealer exposure estimates from an option chain: `read get/taji-gex.levels?symbols=index:$SPX&lens=gamma` gives net, same-day, calls, puts, flip, walls, magnet and max pain at spot; `taji-gex.strikes`, `taji-gex.curve` and `taji-gex.expiries` give the same by strike, by hypothetical spot and by expiry. Words: `lens`, `expiries`, `units`, `rate_pct`, and `window_pct` on strikes and curve. Every figure is an estimate; say so, and cite the row's `model` when asked how.

Alert when the regime flips: `commit {route: "verb/desk/<id>/watches/add", body: {symbol: "index:$SPX", when: "crosses", of: {indicator: {name: "gex_net", params: {lens: "gamma"}, plot: "net"}}, price: 0}}`.

A desk can watch symbols for their levels; no source sells an earlier chain day to backfill yet: `levels.md`, beside this file.

The `GEX profile` chart layer is shaded: its bars fade toward the zero line and deepen with size. The shade is colour only; read the figures from `taji-gex.strikes`.
