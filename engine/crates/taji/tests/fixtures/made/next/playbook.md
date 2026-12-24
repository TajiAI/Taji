---
id: made-gap
question: What does this item's session look like?
params: {"symbol": {"about": "The item", "fills": "symbol", "default": "equity:SIMA"}}
steps:
  - {"read": {"as": "session", "product": "taji.sessions", "symbols": ["$symbol"]}}
---
## When

The user asks what an item's session looks like.

## Say

The gap, the range and the levels from `session`, each with its provider.

## Never

A price or a time to come.

## Keep

An alert at the prior close.
