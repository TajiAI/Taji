# Pinning an answer to the desk

A takeaway is your answer's card over the desk the window shows: a headline and a few facts, each fact pointing at the pane or chart level it is about. Post one once per answer about what is on the desk; it replaces the last.

```
call {route: "verb/ui/takeaway", body: {
  desk: "<id>",
  headline: "SPY holds **above the 50-day**",
  tally: "14 inputs · 3 matter",
  facts: [
    {tone: "up", label: "50-day", value: "SPY **512.40** closed over it", to: [{pane: 1, price: 508.2}]},
    {tone: "accent", label: "Flow", value: "calls **2:1** on the day", to: [{pane: 3}]},
    {label: "VIX", value: "**14.2**, flat"},
    {label: "How they meet", value: "Turned back at the wall", bars: [{tone: "up", label: "γ+ days", hits: 15, of: 19}, {tone: "down", label: "γ− days", hits: 9, of: 15}]},
    {tone: "up", label: "Positive gamma", value: "Dealers sell rallies and buy dips (the definition of positive gamma).", note: true, sketch: {path: [0, 19, -18, 13, -12, 8, -6, 4, -2, 1]}, to: [{pane: 3}]}
  ],
  aside: {items: ["CPI", "breadth"], why: "neither moved the open"},
  next: "The open set the range",
  asks: ["Where does the stop sit?", "What would invalidate it?"],
  spotlight: [1]
}}
```

- **Bounds:** `desk` and a non-blank `headline` (≤ 200 characters) are required; `tally` ≤ 40; ≤ 6 `facts`, each `label` ≤ 24, `value` ≤ 80, `to` ≤ 3 anchors; `aside` ≤ 4 `items` of ≤ 24 and `why` ≤ 120; `next` ≤ 120; `asks` ≤ 3, each ≤ 48 characters, not blank, not starting with `/`, no repeats; `spotlight` ≤ 12 panes; `bars` ≤ 4, each `label` ≤ 24, `of` ≥ 1, `hits` ≤ `of`; `sketch.path` 2–24 numbers. A bound broken is 400 `bad_ask` naming it; an unknown member or tone is a 400 too.
- **Anchors:** `{pane}` is a pane id from `read/desk/<id>/layout`. `{pane, price}` is a level on a chart pane, ringed where it meets the price axis: only a level already named on the chart (a drawing's, a position's `stop` or `target`) or read off a served row. A pane not in the layout, or a `price` on a pane that is not a chart, is 404 `pane`; an unknown desk 404 `desk`. `{pane, row}` rings the pane's row whose `data-row` is `row` (≤ 40 characters; not with `price`). A fact with no `to` shows as a plain row.
- **Notes:** `note: true` pins a fact beside its first anchor: over a pane's top edge, or under a level, left of the price axis. Its value is a one-line definition. Use it when the user asks what something on the desk means: at most two, each where the term shows. It needs a `to`. A window without notes draws it as a row, so the value must read on its own.
- **Sketch and bars:** `sketch` (on a note only) is an illustrative shape, never market data. Interior highs and lows get sell and buy arrows. `level` draws a dashed line, so pick the path to show the idea. `bars` compare served counts (`hits` of `of`), each restated as its read answered it.
- **Tones:** `accent`, `up`, `down`, `ink` (the default) colour a fact's chip, ring and connector. `**…**` accents those words in `headline` and bolds them in a fact's `value`, as its figure; no other markdown.
- **`asks`:** what the user may ask next, worded as they would ask it. Each shows as a button under the card. A press sends its words to the chat that posted the card, as the user's message, and nothing else: it approves nothing and places nothing. Post from your own chat: a card posted from outside one fills the user's composer instead. `next` is the line the card closes on.
- **`spotlight`:** the panes the answer is about. With any, every other pane dims while the card shows, except panes a fact points into. Leave it `[]` to dim nothing.
- **Values restate served figures,** each as its read answered it, never one you computed.
- **Clearing:** `call {route: "verb/ui/takeaway", body: {}}` takes it down; deleting its desk does too. The user may dismiss it: `wait {path: "ui/takeaway"}` hears that. `read read/ui/takeaway` is the newest held across desks, with its `at_utc`.

## Your chats and what acted on a desk

`read read/agent/chats/<desk>` is the desk's chats in the Agent panel, pinned first, then newest, each with its `title` and `at`. `read read/agent/clients/<desk>` is each outside MCP client session that wrote to the desk, newest first, its `acts` each with the `undo` that reverts it while that is still the desk's newest. `read read/agent/adapters` is the agents the panel offers, `installed` or `why` not. Searching chats' text (`read/agent/search`) is refused to your token: a transcript may hold a key.

`read read/voice` is each voice provider this build holds, its `state` (`unlinked`, `locked`, `linked`) and its voices, the recommended one first. Linking one and starting a call are the user's, in Taji's window (Voice or ⌘⇧V): your token can do neither, and a call's voice hands its requests to the desk's agent.
