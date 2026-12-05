# Positions as groups

`read read/trading/<acct>/groups`: `groups` (`id`, `name` the spread's or `Custom`, `members`) and `ungrouped`, a member `{item, qty}`. A verb sends no order, answers new `ids`: read again. A sim condor:

```
order {route: "verb/trading/taji_sim/groups/create", body: {members: [{item: "option:SPY261203P00700000", qty: "1"}, <3 more>]}}
→ ["7c1e5d2a-0000-4000-8000-000000000001"]: Short Iron Condor
order {route: "verb/trading/taji_sim/groups/split", body: {id: "7c1e5d2a-0000-4000-8000-000000000001", parts: [[<its puts>]]}}
→ ["0b9f4e61-0000-4000-8000-000000000002", "e4a2c8f0-0000-4000-8000-000000000003"]: Bull Put Spread, Bear Call Spread
```

`update {id, members}` (`[]` dissolves), `merge {ids}`; 2 to 4 held members, one underlying. TradeStation keeps the groups (shown in its platform); elsewhere Taji does. Refused: 400 `bad_ask`, 404 `no_group`, 409 `declined`, `refused`, 500 `unsaved`.
