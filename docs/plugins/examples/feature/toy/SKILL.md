---
name: toy
description: "Option open-interest peaks and put/call ratio from recorded chain snapshots, and alerts when put/call crosses 1."
---

## toy

Option open-interest peaks and put/call ratio: `read get/toy.levels?symbols=index:$SPX&min_oi=0` gives `spot`, `call_peak`, `put_peak` and `put_call` from recorded snapshots. Word: `min_oi` (minimum contract open interest, default 0).

Alert when put/call crosses 1: `commit {route: "verb/desk/<id>/watches/add", body: {symbol: "index:$SPX", when: "crosses", of: {indicator: {name: "toy_ratio", params: {min_oi: 0}, plot: "put_call"}}, price: 1}}`.
