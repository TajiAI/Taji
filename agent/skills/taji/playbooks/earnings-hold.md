---
id: earnings-hold
question: Should I hold this through earnings?
params: {"symbols": {"about": "The company whose past reports are measured", "fills": "symbols", "default": ["equity:AAPL"]},
  "report": {"about": "The coming report's date, YYYY-MM-DD, as get/earnings lists it: the implied move is the straddle on the first expiry after it"},
  "horizons": {"about": "Bars from the last close before each report; 1 is the reaction", "default": [1]}}
steps:
  - {"read": {"as": "implied_move", "product": "statistics", "symbols": "$symbols", "stat": "implied_move", "after": "$report"}}
  - {"study": {"events": {"product": "earnings", "symbols": "$symbols"}, "measure": "window", "horizons": "$horizons"}}
card: {"lead": "each_event", "rows": ["by_horizon"], "marks": "events", "beside": "implied_move"}
---
## When

The user holds, or is about to hold, a name into its report and asks what it has done before. Not for what this report will say, nor for guidance: Taji holds none. Ask once for a fact only the user holds (a holding period, a risk limit), stating the default you will take.

## Say

Each past report's reaction, one line each from the card's cases: its date and its window return, from the last close before the report, and where the case has one, the move its options implied at that close, as the card words it. Then the card's `Implied moves:` line, word for word: for how many reports Taji recorded that night's chain, and from when. Then the count up beside the base rate; under the floor, that no rate is claimed. Beside them, the move the options price now, `implied_move`'s `price`: today's figure, read off today's chain. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

Advice to hold, sell, buy or size. A move or a level to expect this time. How many reactions beat their implied move, past or today's: a count the card does not make. An average under the floor, any figure conditioned on a beat or on guidance, or any statistic that did not come from a study.

## Keep

A timed alert before the report. Where few or no cases carry an implied move, offer to watchlist the name, so Taji records its chain from the next close.
