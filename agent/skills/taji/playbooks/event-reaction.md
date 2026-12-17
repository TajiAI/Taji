---
id: event-reaction
question: How does it trade around this release?
params: {"release": {"about": "The calendar row's event, as get/economic names it: fomc.rate, cpi.mom", "default": "fomc.rate"},
  "symbols": {"about": "The items measured; each release is an event on every one", "default": ["equity:SPY"], "fills": "symbols"},
  "from_utc": {"about": "The earliest release counted, UTC seconds; the calendar is read 31 days at a time from here", "default": 1577836800},
  "timeframe": {"about": "The bars' interval word: D, or 30m for the minutes after", "default": "D"},
  "horizons": {"about": "Bars from the close before the release; 1 is the release's own bar", "default": [1, 5]}}
steps:
  - {"study": {"events": {"product": "economic", "where": {"event": {"eq": "$release"}}, "symbols": "$symbols", "timeframe": "$timeframe"},
     "measure": "window", "horizons": "$horizons", "from_utc": "$from_utc"}}
card: {"lead": "verdict", "rows": ["by_horizon", "each_event"], "marks": "events"}
---
## When

The user asks how something trades into or out of a scheduled release: a Fed decision, CPI, payrolls. Not for what the next release will be, nor for a surprise where the calendar carries no estimate.

## Say

How many releases were counted and from when, the move across each in the card's counts beside the base rate, and the recent fifth against the rest. A few releases a year rarely reach the floor: then say no rate is claimed and read out the cases. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

Advice to buy, sell or size. A level, a direction or a date for the next release. A surprise, a split by hike or cut, or any figure the card does not carry, or any statistic that did not come from a study.

## Keep

A timed alert before the next release.
