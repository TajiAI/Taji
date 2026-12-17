---
id: premium
question: When implied volatility was where it is now, did the stock move more than the options priced?
params: {"symbol": {"about": "The underlying", "fills": "symbol", "default": "equity:SPY"},
  "within": {"about": "How near today's implied volatility a past day's must be, a fraction of it: 0.2 beside 30% keeps 24% to 36%", "default": 0.2},
  "horizons": {"about": "Sessions after each like day", "default": [20]}}
steps:
  - {"read": {"as": "iv", "product": "statistics", "symbols": ["$symbol"], "stat": "iv", "column": "price"}}
  - {"study": {"events": {"product": "statistics", "symbols": ["$symbol"],
       "where": {"stat": {"eq": "iv"}, "price": {"like_latest": {"within": "$within"}}}},
     "measure": "forward", "hit": "exceeds", "threshold": {"column": "price", "per_year": 252}, "horizons": "$horizons"}}
card: {"lead": "verdict", "rows": ["by_horizon", "recent_vs_rest"], "beside": "iv"}
---
## When

The user sells or buys options and asks whether premium at this level has paid. Not for which structure, strike or size to trade.

## Say

Today's implied volatility from `iv`, read now. The rule: past days whose implied volatility was within the card's fraction of today's, and how many. The record in the card's counts: n of N moved more than options priced, each day's implied volatility scaled to the horizon, beside the base rate, and the verdict. It tests the stock's move before costs, not an option's price or a structure's fills, and its history starts on the first day a provider or Taji's recorder held implied volatility. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

That premium is rich or cheap, or that it should be sold or bought. A structure, a strike, a size or a level. Odds for the coming month, or any statistic that did not come from the study.

## Keep

A volatility alert at today's level.
