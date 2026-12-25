---
id: value-screen
question: Which companies screen as good businesses at low multiples, and how has the screen done?
params: {"universe": {"about": "The names screened: an index's members as of today, the user's own (`{\"list\": [\"equity:KO\"]}`), or a watchlist (`{\"watchlist\": null}`, which no record replays yet)", "default": {"constituents": "index:$SPX"}},
  "tests": {"about": "What a name must pass to be kept; `{}` keeps every one, for names the user gave to compare", "default": {"roe": {"above": 15}, "debt_to_equity": {"below": 0.5}, "profitable_years": {"above": 9}}},
  "weights": {"about": "Each column's weight in the score; a negative one ranks low values as good", "default": {"roe": 1, "operating_margin": 1, "debt_to_equity": -1, "pe": -1}},
  "top": {"about": "How many of the best scores each year's record holds", "default": 20},
  "from_utc": {"about": "The first year ranked, UTC seconds", "default": 1262304000},
  "horizons": {"about": "Sessions held after each year's ranking", "default": [250]}}
steps:
  - {"table": {"as": "t", "universe": "$universe", "columns": [
       {"line": "return_on_equity", "as": "roe"}, {"line": "debt_to_equity"}, {"line": "operating_margin"}, {"line": "pe"},
       {"fold": "count", "product": "fundamentals", "line": "consolidated_net_income_loss", "period": "annual",
        "where": {"value": {"above": 0}}, "last": 10, "as": "profitable_years"}],
     "where": "$tests"}}
  - {"rank": {"of": "t", "weights": "$weights"}}
  - {"study": {"events": {"rank": "t", "top": "$top", "each": "year"}, "measure": "forward", "horizons": "$horizons", "from_utc": "$from_utc"}}
card: {"lead": "verdict", "rows": ["by_horizon", "each_event"]}
---
## When

The user invests for the long run and asks what is a good business at a low multiple, the way a value investor screens. Not for what a company is worth, nor for what to buy.

## Say

The table: the names with return on equity above 15%, debt under half their equity and a profit in each of their last ten fiscal years (or every name compared), ranked by the score, each cell's provider and date on focus; `filtered` counts the names read that failed those tests, so say that and never call their figures missing. It is a screen of reported figures, not a valuation. Then the score's record: its top names each year since the card's first, up n of N after the horizon beside the base rate; a few years are under the floor, so read out each year and claim no rate. The limits, every time: fundamentals not from EDGAR are as fetched, not as first filed (the column's note names them); the members are today's, so companies that left the index are missing, which flatters the record. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

That a stock is cheap, undervalued, a bargain or worth a price. Advice to buy, sell or size. That the record could have been earned, or any statistic that did not come from the study.

## Keep

The table, which recomputes as filings arrive.
