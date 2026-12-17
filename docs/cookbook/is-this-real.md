# Ask whether a signal is real

You ask your agent whether a signal has an edge, and it runs Taji's `is-this-real` playbook: the kernel replays the signal on past bars, counts what followed each time, and answers with a card your agent reads back to you in the kernel's own words.

You need your agent [connected to Taji over MCP](../guide/agent.md) and a daily chart for each symbol you ask about.

You type:

> SPY fell 1.5% in a day. Is it real that something follows, or is that noise? Check SPY and QQQ.

Your agent reads `read/playbooks` and picks `is-this-real`, the playbook for "does this pattern have an edge". It makes one call. `calls.json` lists the wire request it makes; `{desk}` stands for your desk's id:

```json file="examples/is-this-real/calls.json" title="calls.json"
[
  {"method": "POST", "route": "/verb/desk/{desk}/playbooks/is-this-real/run", "body": {"params": {"when": {"trigger": {"symbol": "equity:SPY", "when": "moving_down_pct", "value": 1.5, "bars": 1, "interval": "D", "session": "regular"}, "symbols": ["equity:SPY", "equity:QQQ"], "timeframe": "D"}}}}
]
```

1. **`call {route: "verb/desk/<id>/playbooks/is-this-real/run", body: {params: {...}}}`** is `POST /verb/desk/{desk}/playbooks/is-this-real/run`. A playbook is a short recipe of steps the kernel runs; this one runs one study. The kernel, not your agent, counts the events and judges them.
2. **`when`** is the signal: a `trigger` is the same condition an [alert](../guide/alerts.md) takes, here a one-day fall of 1.5% on SPY, replayed on every symbol in `symbols`.
3. **`horizons`** is not given, so the playbook takes its default, 5 and 20 bars after each event, and says so under `assumed`.

The kernel's answer, once the study has ended, is a `PlaybookRun`: its `card` is the study's findings, `text` is the card in words, and `gaps` would list a symbol it could not read and the providers it tried. The page shows no copy of it: its study's `elapsed_ms` is how long the run took on the machine that ran it. Its `text`, between the line naming what was measured and the assumptions, reads:

> 5 days: up 98 of 194 times; any five days, 99 of 194: no different from usual. Recent fifth: 20 of 39, no different from usual; before it: 78 of 155, no different from usual.
> 20 days: up 47 of 92 times; any 20 days, 48 of 92: no different from usual. Recent fifth: 8 of 19, insufficient; before it: 39 of 73, no different from usual.

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY and QQQ.*

- `text` is what your agent quotes: the first line says what was measured (the symbols, the bars, the span) and that this is variant 1 of 1; each horizon's line says how often the price was up after an event against any bar, and whether that differs from usual; the last lines say what was assumed, that the figures are before costs, and the fixed line it must repeat word for word.
- Five days after a fall, the two were up 98 of 194 times, against 99 of 194 for any five days. The verdict is `no different from usual`: the kernel claims no edge, and your agent says so.
- The card also scores the most recent fifth of the events apart from the rest, so a rate that only held long ago shows. Here both read no different from usual.
- `insufficient`, on the 20-day recent fifth's 19 periods, is the floor: fewer separate periods than the study needs to claim a rate, so the card claims none.
- The study enters each event on the first bar that starts at or after the instant it was knowable, so it never scores a move that was already over. [Constraints](../architecture/constraints.md#c6-a-statistic-shown-for-a-signal-is-a-kernel-study-entered-after-the-event-was-knowable) states the rule and the tests that hold it.

## Change it

Ask about a larger fall. It is rarer, and where the study finds too few events the card reads `insufficient` and lists its cases instead of a rate:

```diff
-"value": 1.5
+"value": 3
```

Ask about a rise instead:

```diff
-"when": "moving_down_pct"
+"when": "moving_up_pct"
```

Measure one, five and twenty bars after each event:

```diff
-"body": {"params": {"when": {...}}}
+"body": {"params": {"when": {...}, "horizons": [1, 5, 20]}}
```

## Next

- [Have your agent write an indicator](agent-writes-an-indicator.md): the same `call` and `read` tools, writing and binding an indicator.
- [Alerts](../guide/alerts.md): the trigger a study replays is the alert's condition, so an alert on it fires where the study counted.
- [Constraints](../architecture/constraints.md): why a statistic is a kernel study and enters after the event was knowable.
