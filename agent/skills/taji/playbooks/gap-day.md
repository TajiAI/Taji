---
id: gap-day
question: It gapped this morning. What do days like this usually do?
params: {"symbol": {"about": "The item that gapped", "fills": "symbol", "default": "equity:SPY"},
  "within": {"about": "How near today's gap a past one must be, a fraction of its size: 0.5 beside a 4% gap keeps 2% to 6%", "default": 0.5},
  "from_utc": {"about": "The first session counted, UTC seconds; no deeper than the provider's minute bars", "default": 1704067200}}
steps:
  - {"read": {"as": "session", "product": "taji.sessions", "symbols": ["$symbol"]}}
  - {"study": {"events": {"product": "taji.sessions", "symbols": ["$symbol"], "timeframe": "1m",
       "where": {"gap_pct": {"like_latest": {"within": "$within"}}, "outside": {"eq_latest": true}}},
     "measure": {"path": {"span": [0, 388]}}, "horizons": "session",
     "hit": {"touches": {"level": {"column": "prior_close"}}}, "from_utc": "$from_utc"}}
card: {"lead": "verdict", "rows": ["paths", "distribution", "today"], "marks": "events",
  "layers": [{"definition": "taji.path_bands", "params": {}}, {"definition": "taji.session_levels", "params": {}}]}
---
## When

A stock opened with a gap and the user asks what days like this do. From the end of the first minute the card reads today's row. Before the open there is no row for today: read `get/quotes` for the symbol and take its `session_change_pct`, the kernel's move since the last close, and run this study yourself with `gap_pct` bounded to within `within` of it (`{"above": g − within·|g|, "below": g + within·|g|}`) in place of `like_latest`, and without `outside`, which today's open has not settled; say the gap is the pre-open quote's, from its provider at its `ts`. Where `session_change_pct` is null, nothing has traded since the close: say today's gap is not yet stated and give the last session's card as that. Not for why it gapped, nor yet for a future, whose minutes here run on its overnight session too.

## Say

Today's gap from `session`: its percent, its size in ATRs, and above, below or inside the prior day's range. The rule: past gaps within the card's fraction of today's, the same way, the same side of the prior range, since the card's first day, and how many. The fill: back through the prior close by the close, counted from the second minute's close, n of N beside the base rate, and the verdict. Other products define a fill differently. The path at the close, median and 10th to 90th, and the tenth of the session the highs and lows came most. The distribution: the close's returns binned 1% wide beside the base's on the same n, and their median. Where today is now, its percentile at this minute and the time it was read; reading the study again moves it. The levels from `session`: prior close, high and low, the prior week's and month's, the nearest swings. Under 30 like days: no rate and no bands, each day singly. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

A price or a time to come: where or when today fills, turns, peaks or closes, or a level to buy, sell or stop at. Odds for today. A rate under the floor, or any statistic that did not come from the study.

## Keep

A price alert at the prior close or at a level. The card, whose today line moves each time it is read.
