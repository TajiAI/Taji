# The Taji API

Taji's backend is one local API, the wire: HTTP and WebSockets on your own machine, served by the kernel. Every piece of data and every action in Taji is a route on it, and every client calls the same routes:

- **The window** draws what it reads and sends every click as a call.
- **Your agent** calls them through Taji's MCP bridge ([Connect your agent](../guide/agent.md)).
- **Your phone** opens the window through Remote Control.
- **Your scripts** call them directly, as below.

```mermaid
flowchart LR
  win["Window"] -->|"HTTP, WebSocket"| wire["Wire, 127.0.0.1"]
  phone["Your phone"] -->|"Remote Control"| win
  agent["Your agent"] -->|"MCP"| bridge["MCP bridge"]
  bridge --> wire
  scripts["Your scripts"] -->|"HTTP, WebSocket"| wire
  wire -->|"token's scope"| kern["Kernel"]
```

Read it from the left. Your phone opens the window's page, your agent's tool calls pass through the bridge, and your scripts call the wire themselves; every request reaches the kernel on the same wire, carrying a token whose scope the kernel checks before any work. So anything one client can read or do, the others can too. What differs is the token's scope: your agent's cannot open the vault, install a plugin or approve its own live order ([Wire](../reference/wire.md#token-scopes)).

There is no account, no API key to buy and no server between you and it: the wire listens on `127.0.0.1` and answers only a token Taji writes for you on each launch.

## Explore it

- **[API reference](../../schema/wire.json)**: every route, grouped by area, with its query words, body, answers, refusals and a `curl` to copy.
- **The OpenAPI document**: the same routes as OpenAPI 3.1, served on this site as `/wire.json` and downloadable from the reference. A running Taji serves its own at `GET /read/openapi`, with the routes its enabled plugins add.
- **TypeScript types**: `@taji/wire` (`packages/wire/wire.ts`) is generated from that document and never edited by hand.

The document is generated from the kernel: `the_wire_fixture_is_the_kernels` (`engine/crates/taji/src/wire/fixture.rs`) fails when the file and the kernel differ, so the reference cannot drift from what Taji serves.

## Areas

The reference groups every route by area; each link opens its routes.

| Area | What it covers |
|---|---|
| [Market data](../../schema/wire.json#tag/market-data) | Bars, quotes, chains and every other data product, what the store holds, and the market socket. |
| [Trading](../../schema/wire.json#tag/trading) | Each account's book, orders, drafts, plans, approvals and strategies. |
| [Desks and charts](../../schema/wire.json#tag/desks-and-charts) | Desks, panes, charts, indicators, drawings, watchlists, alerts, studies and playbooks. |
| [Connections](../../schema/wire.json#tag/connections) | Linking providers and accounts: the forms, guided flows and keys. |
| [Agent](../../schema/wire.json#tag/agent) | Your agent's sessions, tools and socket. |
| [Plugins](../../schema/wire.json#tag/plugins) | Installed plugins, their pages and nodes, and the catalog of every part a desk is composed of. |
| [Phone and channels](../../schema/wire.json#tag/phone-and-channels) | Messaging channels and Remote Control. |
| [Voice](../../schema/wire.json#tag/voice) | The realtime voice in front of your agent. |
| [Window](../../schema/wire.json#tag/window) | The window's page, its state and quitting. |
| [Wire](../../schema/wire.json#tag/wire) | The root, the route catalog, the OpenAPI document, the change feed, the event log and reports. |

## What you can call

| You want to | Call | Answer |
|---|---|---|
| Read state: desks, charts, accounts, settings | `GET /read/<node>` | JSON |
| Read market data: bars, quotes, chains, trades and every other product | `GET /get/<product>?...` | Apache Arrow |
| Change something: draw, bind an indicator, stage an order | `POST /verb/<node>/<verb>` | JSON; 202 where the outcome arrives later or waits for your approval |
| Hear what changed | `/ws/live` | WebSocket frames naming the paths to read again |
| Stream rows: live bars, quotes, trades, the book | `/ws/market` | WebSocket frames carrying Arrow |

How each kind behaves, the token scopes, refusals and frames: [Wire](../reference/wire.md).

## Your first call

With Taji running, its port and token are files in its state directory. One read, the window's time zone and stage, and the Windows update the sandbox lacks (`null` where none is missing):

```sh
curl -s -H "x-taji-token: $(cat "$TAJI_STATE_DIR/wire-token")" "http://127.0.0.1:$(cat "$TAJI_STATE_DIR/wire-port")/read/ui"
```

```json file="examples/first-call/ui.json"
{
  "display_tz": "America/New_York",
  "floor": null,
  "stage": "paper"
}
```

*Captured 2026-12-04 on a headless kernel with no key.*

A Taji you can call without touching your own: [Build from source](../guide/install.md) runs one headless, with its state in a directory you choose.

## Find a route and read what happened

`GET /read/routes` lists every route the running Taji answers, its enabled plugins' included: each row's method, scopes, effect, refusals and body schema. Your agent's `describe` tool searches it.

A keyless Taji placed a paper limit order on `taji_sim`, then read what the run logged. `GET /read/events` is the run's last 500 events, oldest first: each order's outcome, an approval parked, an agent's write to a desk, a phone signed in. `?after=<seq>` returns only the newer ones.

```json file="examples/wire-and-agent/events.json" title="events.json"
{
  "seq": 1796398200000001,
  "rows": [
    {
      "seq": 1796398200000001,
      "at_utc": 1796398200,
      "kind": "placed",
      "title": "Limit order placed on SPY",
      "words": null,
      "order": "01a241ad-34c0-7053-986f-9c8e00000002",
      "side": "buy",
      "qty": "10",
      "price": "140",
      "stop": null,
      "was": null,
      "instrument": {
        "Equity": {
          "symbol": "SPY"
        }
      },
      "source": "Human",
      "who": "you",
      "sent_by": "you",
      "draft_rev": "01a241ad-34c0-7053-986f-9c8e00000001",
      "account": {
        "id": "taji_sim",
        "alias": "sim",
        "brokerage": "sim",
        "tail": "",
        "live": false
      },
      "approval": null,
      "venue": null,
      "agent": null,
      "call": null,
      "request": null,
      "node": null,
      "undo": null,
      "desk": null,
      "client": null,
      "session": null,
      "plugin": null,
      "notice": false,
      "strategy": null
    }
  ]
}
```

`GET /read/reports` lists the bug reports `POST /verb/report/write` has written under the state directory, newest first; this run wrote none:

```json file="examples/wire-and-agent/reports.json" title="reports.json"
[]
```

The `agent` routes that need no model: `GET /read/agent/adapters` is every agent the Agent panel offers, `GET /read/agent/chats/<desk>` a desk's chats, `GET /read/agent/clients/<desk>` the outside MCP clients that acted on it (none here), `GET /read/agent` the bridge and each platform it is registered with, and `GET /read/agent/search?q=` the chats holding `q` (refused to your agent's token: a transcript may hold a key).

```json file="examples/wire-and-agent/chats.json" title="chats.json"
[]
```

## The catalog

`GET /read/catalog` lists every part a desk is composed of, one row each, and is where you find what to call next. A row's `kind` is one of:

| `kind` | A row is | Its `id` is |
|---|---|---|
| `product` | a data product: its query words in `schema`, its typed rows in `columns` | the `<product>` of `GET /get/<product>` |
| `playbook` | a shipped playbook: its question in `about`, its params in `schema` | the playbook to run |
| `pane` | a pane kind a desk can hold, its props in `schema` | the pane kind to add |
| `layer` | a plugin's chart layer, drawn over its product's rows | `<plugin>.<word>`, the layer to bind |
| `plugin` | an enabled plugin | the plugin's id |
| `indicator` | an indicator a plugin registers | what `add_indicator` takes |

Each row also says what it `needs` and, per class, its `readiness`: a sentence saying whether a linked provider serves it now, or which to link, and the same in a list's few words, `short` (`Ready · Yahoo Finance`). `kind=<kinds>` keeps those kinds and `q=<words>` the rows whose words match; `GET /read/catalog/<kind>/<id>` is one row.

The core products are `bars`, `trades`, `quotes`, `depth`, `chains`, `corporate_actions`, `news`, `screener`, `fundamentals`, `earnings`, `filings`, `filing_sections`, `insider_trades`, `holdings`, `ownership_stakes`, `executive_comp`, `political_trades`, `estimates`, `ratings`, `transcripts`, `search`, `statistics`, `imbalance`, `status`, `instrument`, `details`, `index_daily`, `constituents`, `option_flow`, `economic`, `series`, `ipos`, `taji.sessions` and `taji.paths`; an enabled plugin's follow them as `<plugin>.<name>`.

- `estimates` is analysts' consensus as it stands: a low, mean and high per fiscal period and line, for `period=annual`, `period=quarterly` or both.
- `ratings` is analysts' upgrades, downgrades and price target changes, newest first: a symbol's, or the market's latest without `symbols`.
- `transcripts` is one company's earnings calls: the list of them, or, with `call=2025Q3`, what each speaker said on that one.

`constituents` reads one item: an index's members (`index:$SPX`) or a fund's US-listed holdings (`equity:XLK`), largest weight first, `limit` the largest. Where the source states no weight (`index:$NDX`, `index:$DJI`), `weight` is null and the rows, and so `limit`, go by symbol. A stock that is no fund is `not_served`.

### Each kind, read

Define `call` once, then read one row of each kind by its id:

```sh
call() { curl -s -H "x-taji-token: $(cat "$TAJI_STATE_DIR/wire-token")" "http://127.0.0.1:$(cat "$TAJI_STATE_DIR/wire-port")$1"; }
call "/read/catalog/product/ipos"
call "/read/catalog/playbook/is-this-real"
call "/read/catalog/pane/notes"
call "/read/catalog/layer/taji.session_levels"
call "/read/catalog/plugin/samplefeed"
call "/read/catalog/indicator/rsi@1"
```

The product row: `schema` holds the words `get/ipos` takes (`from` and `to`, both required). `columns` is `null` for `ipos`, `series` and `economic`, whose rows no route types; every other product lists its typed columns there:

```json file="examples/catalog/product.json"
{
  "id": "ipos",
  "kind": "product",
  "title": "IPOs",
  "about": "Upcoming and recent IPOs by listing day.",
  "origin": "taji",
  "needs": [
    {
      "product": "ipos",
      "span": "history"
    }
  ],
  "uses": [],
  "readiness": [],
  "schema": {
    "type": "object",
    "properties": {
      "at": {
        "description": "Answer as of this instant: only what was knowable then.",
        "type": [
          "integer",
          "string"
        ]
      },
      "from": {
        "description": "The start, inclusive: epoch seconds, a `YYYY-MM-DD` New York date, or RFC 3339.",
        "type": [
          "integer",
          "string"
        ]
      },
      "to": {
        "description": "The end, exclusive, as `from`; a date runs through its end.",
        "type": [
          "integer",
          "string"
        ]
      }
    },
    "additionalProperties": false,
    "required": [
      "from",
      "to"
    ]
  },
  "columns": null
}
```

The playbook row: its question in `about`, its params in `schema`:

```json file="examples/catalog/playbook.json"
{
  "id": "is-this-real",
  "kind": "playbook",
  "title": "Is this real",
  "about": "Does this pattern, level or print have an edge?",
  "origin": "taji",
  "needs": [],
  "uses": [],
  "readiness": [],
  "schema": {
    "type": "object",
    "properties": {
      "horizons": {
        "description": "Bars after each event",
        "default": [
          5,
          20
        ]
      },
      "when": {
        "description": "The events: a trigger replayed on its symbols, a product's rows, or a list of instants"
      }
    },
    "additionalProperties": false,
    "required": [
      "when"
    ]
  },
  "desk": false
}
```

The pane row, the notes pane, which needs no data:

```json file="examples/catalog/pane.json"
{
  "id": "notes",
  "kind": "pane",
  "title": "Notes",
  "about": "The Desk's notes.",
  "origin": "taji",
  "needs": [],
  "uses": [],
  "readiness": [],
  "forkable": false
}
```

The layer row: `taji.session_levels` draws over `bars`, ready on equities here, its style words in `schema`:

```json file="examples/catalog/layer.json"
{
  "id": "taji.session_levels",
  "kind": "layer",
  "title": "Session levels",
  "about": "Prior, week and month levels from the session bars before the session (an equity's D bars, a future's regular 30m bars), swings a high or low beyond the 5 sessions each side, ATR(14, RMA) at the prior session; the gap off the session's first regular bar at the bar word's tier.",
  "origin": "taji",
  "plugin": "taji",
  "version": "0.1.0",
  "needs": [
    {
      "product": "bars",
      "span": "history"
    }
  ],
  "uses": [],
  "readiness": [
    {
      "class": "equity",
      "missing": [],
      "sentence": "Ready: bars from CSV source or Samplefeed",
      "short": "Ready · CSV source, Samplefeed"
    },
    {
      "class": "future",
      "missing": [
        {
          "product": "bars",
          "span": "history",
          "providers": [
            "databento",
            "ibkr",
            "massive",
            "robinhood-agentic",
            "schwab",
            "tradestation",
            "yahoo"
          ]
        }
      ],
      "sentence": "Needs bars on futures: link Databento, Interactive Brokers, Massive, Robinhood, Schwab or TradeStation or turn on Yahoo Finance",
      "short": "Needs a source · Databento, Interactive Brokers +5"
    }
  ],
  "schema": {
    "type": "object",
    "properties": {
      "bar": {
        "description": "The tier whose first regular bar opens the session.",
        "type": "string",
        "default": "1m",
        "enum": [
          "1m",
          "5m",
          "15m",
          "30m"
        ]
      },
      "style": {
        "type": "object",
        "properties": {
          "columns": {
            "description": "Which price columns draw, comma-separated.",
            "type": "string",
            "default": "prior_close,prior_high,prior_low,week_high,week_low,month_high,month_low,swing_above,swing_below"
          },
          "emphasis": {
            "description": "The column drawn solid in the accent.",
            "type": "string",
            "default": "prior_close"
          }
        },
        "additionalProperties": false,
        "x-order": [
          "columns",
          "emphasis"
        ]
      }
    },
    "x-order": [
      "bar",
      "style"
    ]
  },
  "indicator": {
    "name": "taji.session_levels",
    "short": "Session levels",
    "category": "Plugins",
    "pane": "overlay",
    "defaults": {
      "bar": "1m"
    },
    "plots": []
  },
  "streams": false
}
```

The plugin row:

```json file="examples/catalog/plugin.json"
{
  "id": "samplefeed",
  "kind": "plugin",
  "title": "Samplefeed",
  "about": "",
  "origin": "plugin",
  "plugin": "samplefeed",
  "version": "0.1.0",
  "needs": [],
  "uses": [],
  "readiness": []
}
```

The indicator row, the built-in RSI, which the `indicators` plugin registers, runs to some 700 lines: `indicator` holds its `category`, `pane`, `defaults` and `plots`, and `schema` the `params` `add_indicator` takes, `style` the most of them.

### Each product the capture's kernel serves

The capture's kernel, keyless and with the keyless sources' data off (Yahoo, EDGAR, Cboe, SSGA and the crypto venues; `engine/crates/taji/src/plugin_dev/keyless.json`), answers seven products. `bars`, `quotes`, `chains` and `earnings` come from its sample sources and are captured in [Read market data](../guide/market-data.md); `search`, `details` and `taji.sessions` are read off them. Each is `GET /get/<product>`, Arrow decoded as that page's `get` does:

```sh
get "/get/search?search=SPY&limit=1"
get "/get/details?symbols=equity:SPY"
get "/get/taji.sessions?symbols=equity:SPY&limit=1"
```

`search` matches listings first, so SPY's own row leads:

```json file="examples/catalog/search.json"
[
  {
    "symbol": "SPY",
    "item": "equity:SPY",
    "knowable_utc": 1796398200,
    "provider": "listings",
    "served_by": [
      "csv-source",
      "samplefeed"
    ],
    "name": "SPDR S&P 500 ETF Trust",
    "class": "equity",
    "kind": "etf",
    "exchange": "ARCA",
    "mic": "ARCX",
    "active": true,
    "delisted": false,
    "underlying": null,
    "expiry_date": null
  }
]
```

`details` joins what the sources say of one instrument, `sources` naming who said each column:

```json file="examples/catalog/details.json"
[
  {
    "symbol": "SPY",
    "item": "equity:SPY",
    "knowable_utc": 1793040297,
    "name": "SPDR S&P 500 ETF Trust",
    "kind": null,
    "exchange": "AMEX",
    "currency": "USD",
    "country": null,
    "sector": null,
    "industry": null,
    "description": "The investment seeks to provide investment results that, before expenses, correspond generally to the price and yield performance of the S&P 500® Index.\n The Trust seeks to achieve its investment objective by holding a portfolio of the common stocks that are included in the index (the “Portfolio”), with the weight of each stock in the Portfolio substantially corresponding to the weight of such stock in the index.",
    "ceo": null,
    "headquarters": null,
    "employees": null,
    "founded_year": null,
    "homepage": null,
    "cusip": null,
    "figi": null,
    "cik": null,
    "logo_url": null,
    "price_decimals": null,
    "price_fraction": null,
    "session_hours": null,
    "session_liquid_hours": null,
    "session_time_zone": null,
    "list_date": null,
    "expiry_date": null,
    "underlying": null,
    "strike": null,
    "right": null,
    "tradable": null,
    "shortable": null,
    "fractionable": null,
    "market_cap": null,
    "pe": null,
    "pb": null,
    "eps_ttm": null,
    "beta": null,
    "shares_outstanding": null,
    "float": null,
    "high_52w": null,
    "low_52w": null,
    "high_52w_date": null,
    "low_52w_date": null,
    "avg_volume_10d": null,
    "avg_volume_30d": null,
    "avg_volume_2w": null,
    "avg_volume_3m": null,
    "avg_volume_1y": null,
    "dividend_yield": null,
    "dividend_per_share": null,
    "ex_dividend_date": null,
    "next_earnings": null,
    "sources": [
      {
        "column": "name",
        "provider": "listings"
      },
      {
        "column": "exchange",
        "provider": "listings"
      },
      {
        "column": "currency",
        "provider": "listings"
      },
      {
        "column": "description",
        "provider": "listings"
      }
    ]
  }
]
```

`taji.sessions` is the kernel's own, one row per session off the bars:

```json file="examples/catalog/sessions.json"
[
  {
    "ts_utc": 1796394600,
    "open": 141.91,
    "prior_close": 142.62,
    "prior_high": 143.43,
    "prior_low": 141.23,
    "week_high": 140.3,
    "week_low": 134.81,
    "month_high": 140.3,
    "month_low": 127.08,
    "swing_above": null,
    "swing_below": 127.08,
    "gap_pct": -0.4978263918104052,
    "gap_atr": -0.39542912110354433,
    "outside": "inside",
    "basis": "raw",
    "knowable_utc": 1796394660,
    "recorded": false,
    "version": "0.1.0",
    "stated": false
  }
]
```

*Captured 2026-12-04 on a headless kernel reading made-up SPY bars and quotes.*

On that kernel every other product answers 501 `not_served`, naming each provider passed over. Your own keyless Taji also reads those keyless sources, and links a provider for the rest; [Coverage](../reference/coverage/README.md) says which serves which.

## Built to be called by code

- **Typed end to end.** Every body and every JSON answer has a schema in the document; every refusal is `{"error", "reason"}` with `error` from one closed set of codes, each answered with one status.
- **Market data as Arrow.** A data read is one Arrow IPC stream: decimals stay exact, and the schema's metadata says which source and provider served each item.
- **Orders wait for you.** While an account's approvals are on, an order sent with a script's or your agent's token waits in the window until you approve it ([Security](../architecture/security.md)).
- **Versioned.** Every answer carries `x-taji-api`, the wire's version, and `x-taji-version`, the release. What may change, and how a client learns of it: [Compatibility](../reference/compatibility.md).

A refusal is a typed body too. On a keyless Taji, a script that sends the market socket `{"type": "stream", "id": "d1", "product": "depth", "symbols": ["equity:SPY"], "session": "regular"}` gets the socket's `hello`, then an `error` frame: no source it has streams SPY's order book, so the kernel answers 501 `not_served` and names each provider it passed over. `GET /get/depth` answers a body of the same shape over HTTP:

```json file="examples/first-call/refused.json"
[
  {
    "header": {
      "type": "hello",
      "seq": 0
    }
  },
  {
    "header": {
      "type": "error",
      "id": "d1",
      "status": 501,
      "error": {
        "class": "equity",
        "error": "not_served",
        "product": "depth",
        "reason": "csv-source: streams no equity depth; samplefeed: streams no equity depth; taji: streams no equity depth",
        "skipped": [
          {
            "provider": "csv-source",
            "reason": "streams no equity depth"
          },
          {
            "provider": "samplefeed",
            "reason": "streams no equity depth"
          },
          {
            "provider": "taji",
            "reason": "streams no equity depth"
          }
        ],
        "tried": [
          {
            "provider": "csv-source",
            "why": "streams no equity depth"
          },
          {
            "provider": "samplefeed",
            "why": "streams no equity depth"
          },
          {
            "provider": "taji",
            "why": "streams no equity depth"
          }
        ]
      },
      "seq": 1
    }
  }
]
```

*Captured 2026-12-04 on a headless kernel with no key.*

## Next

- [Read bars over the wire with curl](../cookbook/wire-read-bars.md): a full read, its Arrow answer decoded.
- [Stream live quotes over the wire](../cookbook/wire-stream-quotes.md): the market socket, frame by frame.
- [Connect your agent](../guide/agent.md): the same API through MCP, with what your agent may and may not do.
