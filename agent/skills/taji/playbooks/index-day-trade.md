---
id: index-day-trade
question: Where are the levels today, and do they hold?
params: {"symbol": {"about": "The index or fund whose levels are read", "fills": "symbol", "default": "equity:SPY"},
  "product": {"about": "The levels product, a values product with the wall and regime columns: a bought level archive runs as a provider's", "default": "taji-gex.levels"},
  "wall": {"about": "The level column price reaches from below", "default": "call_wall"},
  "regime": {"about": "The column split above 0: positive gamma above", "default": "net"},
  "layer": {"about": "The chart layer drawing the product's levels", "default": "taji-gex.walls"},
  "bins": {"about": "A distribution bin's width in the symbol's price units", "default": 0.25},
  "vix": {"about": "The symbol whose prior-day close the VIX split reads", "default": "index:$VIX"},
  "from_utc": {"about": "The first session counted, UTC seconds; the count starts no earlier than the product's first recorded row", "default": 1704067200}}
steps:
  - {"read": {"as": "today", "product": "$product", "symbols": ["$symbol"]}}
  - {"study": {"events": {"trigger": {"symbol": "$symbol", "when": "crosses_up", "of": "price",
       "price": {"product": {"name": "$product", "column": "$wall"}}, "interval": "5m", "session": "regular"},
       "timeframe": "5m"},
     "measure": {"path": {"span": [0, 6]}}, "hit": {"touches": {"level": {"column": "$wall"}, "closes": "below"}},
     "splits": [{"of": {"product": {"name": "$product", "column": "$regime"}}, "above": 0, "as": ["Positive gamma", "Negative gamma"]},
       {"of": "time", "above": 90, "as": ["After 11:00", "Before 11:00"]},
       {"of": {"close": {"symbol": "$vix", "timeframe": "D"}}, "above": 20,
        "as": ["VIX closed above 20 the day before", "VIX closed 20 or under the day before"]}],
     "near": [{"as": "regime", "of": {"product": {"name": "$product", "column": "$regime"}}},
       {"as": "distance to the wall", "of": {"distance": {"name": "$product", "column": "$wall"}}},
       {"as": "time", "of": "time"}, {"as": "overnight gap", "of": "gap"}, {"as": "trend", "of": {"trend": 12}}],
     "bins": "$bins", "from_utc": "$from_utc"}}
card: {"lead": "verdict", "rows": ["splits", "near", "distribution", "each_event"], "marks": "events",
  "layers": [{"definition": "$layer", "params": {}}]}
---
## When

The user trades an index's same-day options, before the open or through the session, and asks where today's levels are and whether they hold. The levels are the underlying's the product is read on: for NQ or ES, say Taji draws the index's or the fund's levels, which underlying they came from, and that it draws no gamma on futures.

## Say

Today's levels from `today`'s last row: the wall, the regime, the other levels it serves, which underlying, its provider and the time read. The chart draws them on `$layer`. The rule: each 5-minute close up through that session's wall, as its row stood at that close; a hit is a 5-minute close back under the wall within the six bars from the next bar's close. The count starts on the first recorded day, which the card names: Taji has no levels before its recorder or the product's first row, and tests no day before it. Then n of N back under beside the base at each session open, and the verdict. Each side of each split the same way: the regime above 0 and not, and entries after 11:00 and before, and the prior day's VIX close above 20 and not (its daily bar's close, the last session closed before the entry). The days most like today on regime, distance to the wall, time, overnight gap and trend, with today's line so far beside theirs, and the moves binned `$bins` wide beside the base. Under 30 touches, on either side or in all: no rate, each touch listed singly, its day and time. An alert can fire inside a bar, where the study counts only closes. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

That a level will hold or break today, odds for today, or a level to trade at, fade or stop at. A rate under the floor, or any statistic that did not come from the study.

## Keep

The card: each session adds cases, and once kept it leads with since you kept this. An alert that is the study's own trigger, price crossing up `$wall` of `$product` on `$symbol`, 5-minute closes, regular session; the regime stays the card's split, not the alert's.
