# Indicators

Indicators gives the chart its built-in technical indicators: 106 of them, one `[[kernel.indicators]]` row each in `taji-plugin.toml`, defined in `substrate/taji-indicators/src/defs.rs` (`DEFS`). The kernel computes every one; the chart draws what it serves. Four more are scripts in `indicators/`, each a lower pane over a `statistics` row held at its session: `iv` (Implied volatility, with HV on its input), `iv_rank`, `iv_percentile` and `put_call` (Put/call ratio, by volume or open interest). Each declares its statistic as a `needs` field, so the catalog says which linked provider lacks it.

## Use

1. Click **Indicators** in the chart pane's head, or press `/`. Pick **Technicals** under Built-In, then **Indicators** or **Profiles**, or type in **Search**. A click adds the indicator to the chart at its defaults, and the dialog stays open for the next.
2. Click an indicator's star to keep it under **Favorites**, on this device. The caret right of **Indicators** lists your favorites; a click adds one to the focused chart.
3. To change an indicator's inputs, hover its row in the chart's legend and click its settings gear, or double-click its title. **Inputs** holds its parameters, source and timeframe, **Style** its plots, fills and levels, and **Visibility** the intervals it shows on. Each edit previews on the chart; **Ok** keeps it, **Cancel** puts it back, and **Defaults** resets the inputs.
4. Hover the legend row to hide or remove the indicator.
5. To write your own, follow [Add an indicator](../../docs/plugins/first-plugin.md#3-add-the-indicator) for a plugin, or [Writing an indicator](../../agent/skills/taji/references/indicators.md) for a script on a desk. Scripts your agent writes on a desk show under **My scripts**.
