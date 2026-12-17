---
id: breakout-swing
question: What is breaking out tonight, and do breakouts like these follow through?
params: {"symbols": {"about": "The names screened tonight and replayed in history", "default": ["equity:AAPL", "equity:MSFT", "equity:NVDA", "equity:AMZN", "equity:META", "equity:GOOGL", "equity:TSLA", "equity:AMD", "equity:NFLX", "equity:AVGO"]},
  "lookback": {"about": "Sessions in the high a close must clear", "default": 50},
  "horizons": {"about": "Sessions after the breakout's close", "default": [5, 20]}}
steps:
  - {"table": {"as": "now", "universe": {"list": "$symbols"},
     "columns": ["last", {"plot": "highest", "params": {"period": "$lookback"}, "as": "high"},
       {"plot": "pvo", "params": {"fast": 1, "slow": 20, "signal": 9, "osc_type": "SMA", "signal_type": "SMA"}, "output": "pvo", "as": "volume_vs_20d"}],
     "where": {"trigger": {"symbol": "equity:SPY", "when": "crosses_up", "of": "price", "interval": "D", "session": "regular",
       "price": {"indicator": {"name": "highest", "params": {"period": "$lookback"}, "plot": "highest"}}}}}}
  - {"study": {"events": {"trigger": {"symbol": "equity:SPY", "when": "crosses_up", "of": "price", "interval": "D", "session": "regular",
       "price": {"indicator": {"name": "highest", "params": {"period": "$lookback"}, "plot": "highest"}}}, "symbols": "$symbols"},
     "measure": "forward", "horizons": "$horizons"}}
card: {"lead": "verdict", "rows": ["by_horizon", "recent_vs_rest"]}
---
## When

The user swing trades and asks what broke out tonight and whether breakouts like it tend to keep going. Not for which name to buy, nor for a target.

## Say

Tonight's table: the names whose close cleared their highest close of the lookback, each with its last close, that high and its volume against its 20-session mean. Then the rule's record from the card: up n of N times after each horizon beside the base rate, the verdict, and the recent fifth against the rest. The record is of the close above the high alone: volume is a column, not part of the rule. The names are the ones given, as listed today, so those since delisted are missing. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

Advice to buy, sell or size. A target, a stop, or that a name will follow through. A rate, a percentage or a verdict the card does not carry.

## Keep

The table, which recomputes at each close; an alert on the same trigger.
