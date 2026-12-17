---
id: earnings-season
question: Who reports soon and sets up well, and has this ranking worked week by week?
params: {"universe": {"about": "The names ranked: an index's members as of today, or a list; the record replays it each week", "default": {"constituents": "index:$SPX"}},
  "weights": {"about": "Each column's weight in the score; a negative one ranks low values as good", "default": {"surprise": 1, "momentum": 1, "volume": 1}},
  "top": {"about": "How many of the best scores each week's record holds", "default": 5},
  "from_utc": {"about": "The first week ranked, UTC seconds", "default": 1577836800},
  "horizons": {"about": "Sessions held after each week's ranking", "default": [5]}}
steps:
  - {"table": {"as": "t", "universe": "$universe", "columns": [
       {"fold": "count", "product": "earnings", "where": {"eps_surprise_pct": {"above": 0}}, "last": 8, "as": "surprise"},
       {"plot": "roc", "params": {"length": 5}, "as": "momentum"},
       {"plot": "pvo", "params": {"fast": 1, "slow": 20, "signal": 9, "osc_type": "SMA", "signal_type": "SMA"}, "output": "pvo", "as": "volume"},
       {"statistic": "implied_move", "after": "next_earnings"}]}}
  - {"rank": {"of": "t", "weights": "$weights"}}
  - {"study": {"as": "record", "events": {"rank": "t", "top": "$top", "each": "week"}, "measure": "forward", "horizons": "$horizons", "from_utc": "$from_utc"}}
card: {"lead": "verdict", "rows": ["by_horizon", "recent_vs_rest"]}
---
## When

The user trades around earnings and asks which names report soon and set up well. Not for what a report will say, nor for guidance: Taji holds none. Ask once for a fact only the user holds (a holding period, a risk limit), stating the default you will take.

## Say

The ranked table: each name's beats in its last eight reports, its last five sessions' move, its volume against its 20-session mean, and, where Taji knows its next report, the move its options price across it now. The score weighs those columns' percentiles; its parts show on focus. Then the score's record, tested week by week: its top names each week since the card's first, up n of N after the horizon beside the base rate, and the verdict; under the floor, untested. The members are today's, so names that left the index are missing. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

Advice to buy, sell, hold through a report or size. What a report will bring, a beat or guidance. That a name will move more or less than its implied move, or any implied move but today's. A figure the card or the table does not carry.

## Keep

The table, which recomputes at each close; a timed alert before a report.

## Desk

```json
{"layouts": [{"name": "Earnings", "tree": {"split": {"dir": "row", "at": 16,
  "a": {"split": {"dir": "col", "at": 14,
    "a": {"stack": {"panes": [{"kind": "chart", "timeframe": "D"}]}},
    "b": {"stack": {"panes": [{"kind": "taji.table", "props": {"source": {"table": "t"}}}]}}}},
  "b": {"split": {"dir": "col", "at": 10,
    "a": {"stack": {"panes": [{"kind": "taji.card", "props": {"study": "record", "table": "t"}}]}},
    "b": {"stack": {"panes": [{"kind": "calendar"}, {"kind": "chain"}, {"kind": "watchlist"}]}}}}}}}]}
```
