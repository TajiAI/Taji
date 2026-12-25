# Connect your agent

Your AI app reads Taji's charts and data, and places orders, which on a live account wait for your approval. You need Taji [installed](app.md) and Claude Code signed in; [Other setups](#other-setups) covers other apps and a source checkout.

## 1. Add Taji to Claude Code

Run the command for your OS once, in a terminal:

```sh tab={"label":"macOS"}
# macOS
claude mcp add -s user taji -e TAJI_WIRE=7780 -- \
  /Applications/Taji.app/Contents/Resources/bin/taji mcp
```

```powershell tab={"label":"Windows"}
# Windows
claude mcp add -s user taji -e TAJI_WIRE=7780 -- `
  "$env:LOCALAPPDATA\Programs\Taji\resources\bin\taji.exe" mcp
```

```sh tab={"label":"Linux"}
# Linux
claude mcp add -s user taji -e TAJI_WIRE=7780 -- \
  /opt/Taji/resources/bin/taji mcp
```

Or open **Connections** and press **Connect** beside your app under **Your agent**: it registers Taji and installs Taji's skill there. On Taji's first run, the **Agents** step lists the apps it found with the likeliest ticked; one **Connect** press does the same for every app ticked.

## 2. Restart your agent

Start a new session in Claude Code. It now has Taji's tools and follows Taji's [skill](../../agent/skills/taji/SKILL.md).

## 3. Ask it something

Type:

> What's SPY at?

Your agent reads the quote from Taji and answers with the price. If Taji is not running, its first request starts Taji in the background.

## Use the conversation

You can also talk to your agent inside Taji's window.

1. Click the agent's orb at the canvas's foot or press `⌘K` (`Ctrl+K` on Windows and Linux). Enter starts the desk's chat; **New conversation** in the left bar starts another.
2. Pick an agent in the composer: it offers the first installed app, and **Other apps** lists the rest (Claude Code, Codex, Antigravity (`agy`), Grok Build (`grok`), Cursor (`cursor-agent`), Muse (`muse`)). Claude Code and Codex need nothing installed; another missing from `PATH` shows its reason and where to get it.
3. Type `/` for commands such as `/open`, `/split`, `/layout`, `/symbol` and `/alert`, which need no agent. A pane's **Ask** orb, or `⌘⇧K`, puts that pane in your draft.
4. Or [talk](#talk-to-it): press Voice or `⌘⇧V` and speak.

The conversation floats: **Place as pane** puts it in the canvas, **Pop out** in a window, and `✕` hides it while its turn runs on, as it does when you close Taji's window.

An answer that is clearer drawn than written comes as a view: figures, tables, sliders and charts floating over the canvas. Claude's views draw while it writes them, part by part, each figure reading its data as it lands, and a slider you move meanwhile stays where you put it, unless the finished view does not take that value, which a note says; another agent's appear once written. **Keep** puts a view on the desk, **Eject to TSX** opens it as a pane whose code is yours to change, and `✕` lets it go.

Ask for a change to a view ("start the slider at 10%", "add a column for volume") and your agent changes that part alone; what you moved stays where you put it.

Under an answer that changed your desks is a line, `Changed 5 things`. Click it to see each one. **Undo 3** takes back the three nothing has touched since, and **Redo** puts them back, a pane once you show the layout it was in. A drawing your agent deleted comes back with its alert. In a view Undo takes back the parts your agent changed, and a slider you moved stays where you put it. The rest is listed under **Stays**: what you changed after your agent did, with what it is now, and what Undo never takes back, such as an alert, a watchlist row, a layout move, a closed pane or a setting. Orders are never undone here: cancel them in [Trade](trading.md). Taji keeps the last 20 requests, until it restarts.

A chat opens in Auto: the client asks nothing, and only Taji's own holds apply ([below](#bound-your-agent)). In a mode that asks, such as Claude Code's Manual, you allow each call. An order asks once, in Taji's approval card.

Each chat starts in an empty directory, without your settings, MCP servers or plugins. The agent chip in the toolbar shows each chat's state and can stop it.

## Bound your agent

- **It can** read data and the desk, drive the window (desks, layouts, panes, charts, indicators, alerts, watchlists, notes and most settings), place and cancel orders, and stage one in your ticket when you ask. Removing a drawing an alert rides disarms that alert until Undo brings the drawing back.
- **It waits for you** to approve an order while its account's Agent approvals is on, as a live account's is until you turn it off ([Trade](trading.md)). A cancel or disarm that strips an exit over held shares waits too.
- **These always wait**, whatever the account:
  - linking, unlinking, renaming or preferring an account or provider, and the vault's timer and lock (`link/…`);
  - connecting or disconnecting an agent app (`agent/{detect,connect,disconnect}`) and an account's `approve`;
  - a `ui/settings/set` of `taji.trading`, `taji.plugins.registry`, `taji.keys`, `taji.open_at_login`, `taji.agent.wakes`, `update_url` or `report_url`;
  - an alert that starts your agent.
- **It cannot** seal, unlock or erase the vault, start a conversation, search your chats, set the data budget, install or remove a plugin, switch an account's approvals, or replace, clear or send an order you staged in your ticket.
- **It never sees a key you hold.** You type keys into the link sheet, and no read returns one ([0005](../decisions/0005-no-key-reaches-a-client.md)).

Given a shell, your agent runs as you and can read `wire-token`, which reaches the vault and plugin installs ([Security](../architecture/security.md)). Only your hand in Taji's window approves its acts or turns approvals off.

## Events that start your agent

Your agent can start on its own when something happens that you asked it to handle. Each event is off until you turn it on:

| Event | Turn it on |
|---|---|
| An alert fires | **Start my agent** in the alert's **Notifications**. The alert's message is the task: "check if NVDA still ranks top five". |
| A time comes | The same switch on an alert set to fire at a time ("today at 15:45 ET"). It fires once. |
| A tool your agent wrote faults | **Let my agent fix this unprompted** on the tool's pane, under Fix. |
| Taji holds a strategy | **Start my agent when Taji holds it** on the strategy's row in **Connections**. |

Each opens a new chat on the event's desk. The agent can do only what it can when you ask: an order still waits for your approval wherever Agent approvals is on.

The agent chip counts the turns you have not opened; its menu lists them under **Started by Taji**. Taji caps how often it starts your agent:

| Limit | Then |
|---|---|
| One turn at a time per alert, tool or strategy | A new event adds "+1 more" to the running one |
| Five minutes between turns on one alert, tool or strategy | The same |
| Three turns a day on one tool or strategy | Not started: "3 turns on this in 24 hours: it is yours now" |
| Six turns an hour in all | Not started: "6 turns started in the last hour" |
| A fault waits 60 s, and longer while you are working with your agent | Nothing starts if a fixed version is seated meanwhile |

With the window closed, Taji in the tray still starts the turn; an approval waits until you open the window, and a notification says what waits. While Taji is quit, nothing fires.

## Talk to it

Speak to the agent instead of typing: [Talk to your agent](../ai/voice.md). Link [OpenAI](../../plugins/openai/README.md) or [Gemini](../../plugins/gemini/README.md) in Settings › Voice mode first.

`GET /read/voice` lists each voice provider with its `state` (`unlinked` until you link its key) and its voices, the recommended one first.

<details>
<summary>The answer to <code>GET /read/voice</code></summary>

```json file="examples/agent/voice.json"
[
  {
    "id": "openai",
    "name": "OpenAI",
    "fields": [
      "key"
    ],
    "state": "unlinked",
    "error": null,
    "voices": [
      {
        "id": "marin",
        "name": "Marin",
        "tone": "Recommended by OpenAI"
      },
      {
        "id": "cedar",
        "name": "Cedar",
        "tone": "Recommended by OpenAI"
      },
      {
        "id": "alloy",
        "name": "Alloy",
        "tone": null
      },
      {
        "id": "ash",
        "name": "Ash",
        "tone": null
      },
      {
        "id": "ballad",
        "name": "Ballad",
        "tone": null
      },
      {
        "id": "coral",
        "name": "Coral",
        "tone": null
      },
      {
        "id": "echo",
        "name": "Echo",
        "tone": null
      },
      {
        "id": "sage",
        "name": "Sage",
        "tone": null
      },
      {
        "id": "shimmer",
        "name": "Shimmer",
        "tone": null
      },
      {
        "id": "verse",
        "name": "Verse",
        "tone": null
      }
    ]
  },
  {
    "id": "gemini",
    "name": "Gemini",
    "fields": [
      "key"
    ],
    "state": "unlinked",
    "error": null,
    "voices": [
      {
        "id": "Kore",
        "name": "Kore",
        "tone": "Firm"
      },
      {
        "id": "Charon",
        "name": "Charon",
        "tone": "Informative"
      },
      {
        "id": "Sulafat",
        "name": "Sulafat",
        "tone": "Warm"
      },
      {
        "id": "Iapetus",
        "name": "Iapetus",
        "tone": "Clear"
      },
      {
        "id": "Erinome",
        "name": "Erinome",
        "tone": "Clear"
      },
      {
        "id": "Schedar",
        "name": "Schedar",
        "tone": "Even"
      },
      {
        "id": "Vindemiatrix",
        "name": "Vindemiatrix",
        "tone": "Gentle"
      },
      {
        "id": "Achird",
        "name": "Achird",
        "tone": "Friendly"
      },
      {
        "id": "Puck",
        "name": "Puck",
        "tone": "Upbeat"
      }
    ]
  }
]
```

</details>

## Your phone

Message the agent from a chat app, or open the whole window on your phone: [Reach your agent from your phone](../ai/phone.md).

## Watch a session reach the wire

Each tool call is one request to Taji's local API, the wire, so anything your agent does you can send yourself. This session reads a chart, adds an RSI, puts a `taji_sim` order in your ticket, as you asked, and reads the voice providers. `{desk}` stands for the desk's id.

```json file="examples/agent/calls.json" title="calls.json"
[
  {"name": "view", "method": "GET", "route": "/read/desk/{desk}/chart/1/view", "until": ".loading == false"},
  {"name": "indicator", "method": "POST", "route": "/verb/desk/{desk}/chart/add_indicator", "body": {"pane_id": 1, "definition": "rsi", "params": {}}},
  {"name": "quote", "method": "GET", "route": "/get/quotes?symbols=equity%3ASPY"},
  {"name": "stage", "method": "POST", "route": "/verb/trading/taji_sim/draft/stage", "body": {"symbol": "equity:SPY", "side": "buy", "qty": 10, "price": 135, "spot": "{quote.[0].last}", "order_type": "limit"}, "shot": true},
  {"name": "voice", "method": "GET", "route": "/read/voice"}
]
```

![Chart 1 with an RSI below the candles, a staged 10-share buy limit on the price scale, and the order ticket open](examples/agent/shot.png)

1. **`read {route: "read/desk/<id>/chart/1/view"}`** is `GET /read/desk/{desk}/chart/1/view`: the chart's symbol, timeframe, style and settings.
2. **`describe {route: "verb/desk/<id>/chart/add_indicator"}`** answers from the bridge's copy of `GET /read/routes`: the route's summary, scopes, body and refusals. `calls.json` does not make it.
3. **`call {route: "verb/desk/<id>/chart/add_indicator", body: {pane_id: 1, definition: "rsi", params: {}}}`** adds the indicator with its defaults, the `RSI 14` in the picture.
4. **`read {route: "get/quotes", query: {symbols: "equity:SPY"}}`** is the last price, the order's `spot`.
5. **`stage {route: "verb/trading/taji_sim/draft/stage", body: {…}}`** fills the ticket, which no venue hears: you change it and send it.

<details>
<summary>The kernel's answers</summary>

```json file="examples/agent/view.json"
{
  "adjust_dividends": false,
  "axis": "right",
  "bar_count": 2319,
  "box": null,
  "box_method": null,
  "box_size": null,
  "compare": [],
  "error": null,
  "instrument": {
    "class": "equity",
    "facts": {
      "min_qty": "1",
      "multiplier": "1",
      "qty_step": "1",
      "ticks": [
        {
          "from": "0",
          "increment": "0.0001"
        },
        {
          "from": "1",
          "increment": "0.01"
        }
      ]
    },
    "item": "equity:SPY",
    "price_format": "decimal",
    "trades_as": {
      "Equity": {
        "symbol": "SPY"
      }
    }
  },
  "invert": false,
  "legs": false,
  "link": null,
  "loading": false,
  "panes": [],
  "pin": null,
  "price_range": {
    "high": "143.43",
    "low": "82.46"
  },
  "profile": false,
  "ratio": null,
  "scale": "linear",
  "session": null,
  "settings": {
    "alert_active_only": true,
    "alert_color": "#dbdbdb",
    "alert_hide_toasts": true,
    "alert_lines": true,
    "alert_sound": true,
    "alert_volume": 50,
    "area_line": "#2962ff",
    "auto_ladder": [
      "1m",
      "5m",
      "15m",
      "1h",
      "4h",
      "D",
      "W",
      "M"
    ],
    "auto_max_px": 30.0,
    "auto_min_px": 1.5,
    "auto_timeframe": true,
    "background": "#0f0f0f",
    "background_top": "#1f1f1f",
    "background_type": "solid",
    "bar_change": true,
    "bar_down": "#ff4d5e",
    "bar_up": "#1fc7a0",
    "baseline_bottom": "#ff4d5e",
    "baseline_level": 50,
    "baseline_top": "#1fc7a0",
    "bid_ask_line": false,
    "bid_ask_value": false,
    "body": true,
    "body_down": "#ff4d5e",
    "body_up": "#1fc7a0",
    "border": true,
    "border_down": "#ff4d5e",
    "border_up": "#1fc7a0",
    "box_percent": null,
    "brick_down": "#ff4d5e",
    "brick_up": "#1fc7a0",
    "column_down": "#ff4d5e",
    "column_prev_close": true,
    "column_up": "#1fc7a0",
    "countdown": true,
    "crosshair_color": "#8c8c8c",
    "crosshair_style": "dashed",
    "day_change": false,
    "day_of_week": true,
    "events_dividends": true,
    "events_earnings": true,
    "events_earnings_breaks": false,
    "events_filings": false,
    "events_insiders": false,
    "events_news": true,
    "events_splits": true,
    "executions": true,
    "ext_line": true,
    "ext_value": true,
    "grid_h": true,
    "grid_h_color": "#3c3c3c",
    "grid_h_style": "dotted",
    "grid_v": true,
    "grid_v_color": "#3c3c3c",
    "grid_v_style": "dotted",
    "high_low_color": "#2962ff",
    "high_low_line": false,
    "high_low_value": false,
    "hlc_bars": false,
    "hlc_close": "#2962ff",
    "hlc_high": "#00bcd4",
    "hlc_low": "#e91e63",
    "indicator_inputs": true,
    "indicator_labels": false,
    "indicator_titles": true,
    "indicator_value_labels": true,
    "indicator_values": true,
    "indicators_folded": false,
    "last_line": true,
    "last_value": true,
    "line_break_lines": 3,
    "line_color": "#2962ff",
    "logo": true,
    "nav_buttons": "hover",
    "no_overlap": true,
    "ohlc": true,
    "orders": true,
    "plus_button": true,
    "pnf_one_step_back": false,
    "pnf_reversal": 3,
    "precision": null,
    "prev_close_colors": false,
    "prev_close_line": false,
    "prev_close_value": false,
    "scale_modes": "hover",
    "scale_price_only": false,
    "scale_text": "#b8b8b8",
    "separator_color": "#2e2e2e",
    "session_breaks": false,
    "symbol_label": false,
    "title": true,
    "title_source": "description",
    "volume": false,
    "wick": true,
    "wick_down": "#ff4d5e",
    "wick_up": "#1fc7a0"
  },
  "style": "candles",
  "symbol": "equity:SPY",
  "timeframe": "D",
  "visible_range": null,
  "window": null
}
```

```json file="examples/agent/indicator.json"
{
  "node": "desk/01a241ad-34c0-75ea-b767-427c00000002/chart/1/indicators/01a241ad-34c0-7dfe-af99-50df00000004",
  "seq": 1796398200000032
}
```

```json file="examples/agent/quote.json"
[
  {
    "symbol": "SPY",
    "ts": "2026-12-04T15:30:00+00:00",
    "ts_init": 1796398200000000000,
    "provider": "samplefeed",
    "delayed": false,
    "delay_s": null,
    "halted": null,
    "session": null,
    "bid": 141.27,
    "ask": 141.29,
    "last": 141.28,
    "bid_size": null,
    "ask_size": null,
    "book_ts": null,
    "last_ts": null,
    "last_exchange": null,
    "last_conditions": [],
    "volume": null,
    "prev_close": 142.62,
    "change": -1.34,
    "change_pct": -0.9396,
    "session_close": null,
    "session_change": null,
    "session_change_pct": null,
    "market_session": "regular",
    "next_session": "post",
    "next_at": "2026-12-04T21:00:00+00:00",
    "computed": [
      "prev_close",
      "change",
      "change_pct"
    ]
  }
]
```

```json file="examples/agent/stage.json"
{
  "node": "trading/taji_sim/draft",
  "rev": "01a241ad-34c0-7053-986f-9c8e00000001"
}
```

</details>

*Captured 2026-12-04 on a headless kernel reading a made-up daily series and quote for SPY.*

Ask it to place an order instead, and it calls `order` with every term in the call, your ticket untouched: [Have your agent place a `taji_sim` order](../cookbook/agent-sim-order.md).

## Other setups

**Another MCP client.** Run `taji register mcp <abs taji> --agent <id>`, or add an entry to its MCP config: `command` Taji's kernel, `args` `["mcp"]`, `env` `TAJI_WIRE=7780`; then restart it. The kernel is at:

| OS | Kernel |
|---|---|
| macOS | `/Applications/Taji.app/Contents/Resources/bin/taji` |
| Windows | `%LOCALAPPDATA%\Programs\Taji\resources\bin\taji.exe` |
| Linux | `/opt/Taji/resources/bin/taji` |
| A source checkout | `target/debug/taji` |

Where your organization manages MCP servers, the client may ignore Taji's entry: ask its administrator.

**A source checkout**, with Bun on `PATH` from [`mise activate`](install.md) (a version manager's shim is refused), at the repository root:

```sh tab={"label":"macOS and Linux"}
# macOS and Linux
claude mcp add -s user taji -e TAJI_WIRE=7780 -- $PWD/target/debug/taji mcp
./target/debug/taji register skills $PWD/agent/skills/taji --agent claude-code
```

```powershell tab={"label":"Windows"}
# Windows
claude mcp add -s user taji -e TAJI_WIRE=7780 -- $PWD\target\debug\taji.exe mcp
.\target\debug\taji.exe register skills $PWD\agent\skills\taji --agent claude-code
```

Against `FRESH=1 make dev`, add `-e TAJI_WIRE=7790 -e TAJI_STATE_DIR=$PWD/target/fresh/state` instead.

**Environment.** `TAJI_WIRE` is the port the bridge reaches; `TAJI_STATE_DIR` names another state dir to read the agent token from ([Configuration](../reference/configuration.md)). `-s user` registers Taji for every project, where `taji register remove` finds it.

The nine tools are `describe`, `read`, `call`, `commit`, `stage`, `order`, `wait`, `link_choose` and `ui_open` ([the wire reference](../reference/wire.md#the-mcp-tools)). `commit` and `order` carry MCP's `destructiveHint`; `stage` does not, since no venue hears it.

## If it fails

- **A conversation's start is refused in the vendor's words** (say, a sign-in). Do as told, then press Try again, or pick another agent.
- **Codex is not signed in.** The panel shows **Sign in to Codex**: **Open sign-in page** opens OpenAI's sign-in in your browser (**Open again** reopens it), the panel says **Signed in to Codex** once it lands, and **Start Codex** starts it.
- **An agent is disabled.** Its reason, the missing command (or, for Claude Code and Codex, the Bun Taji ships), is `why` in `GET /read/agent/adapters`.
- **429 `rate_limited`.** The agent spent its 600 reads or 120 writes a minute; it waits out `rest_after`.

## Next

- [Place and cancel orders](trading.md): the ticket, and whether your agent's orders wait for you.
- [The wire](../reference/wire.md): every route, scope and refusal the tools reach.
- [The Taji skill](../../agent/skills/taji/SKILL.md): how your agent drives Taji.
- [Security](../architecture/security.md): the tokens, the vault and what an agent with a shell can reach.
