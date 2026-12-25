# Data: how the hub reads market data

Every bar, quote and headline Taji shows comes through one door, the hub (`engine/crates/taji-trading/src/hub.rs`). The window, your agent, charts and granted process plugins all read through one typed contract (`substrate/taji-brokerage/src/read.rs`) and one store on your machine, so two callers asking the same question get the same rows from the same source. This page explains how a read is routed, what it can see, where its rows are kept and what it refuses.

## How does a read reach the data?

```mermaid
flowchart LR
  clients["Window, agent, plugins"] --> wire["Wire: parse, set the Policy"]
  wire --> walk["Source walk: the pin, else the order"]
  walk --> held{"Store holds the span?"}
  held -->|"yes"| cut["Cut at at"]
  held -->|"gap, metered"| miss["409 fetch_first"]
  held -->|"gap, free"| vendor["Provider, through its gate"]
  vendor --> write["pulls.db, then taji.duckdb and catalog.db"]
  write --> cut
  cut --> ans["Answer: rows, source, cursor, missing"]
```

Read it from the left. A client sends `GET /get/<product>` on the wire (`engine/crates/taji/src/wire/data.rs`), which parses the words and sets the caller's `Policy`. The hub picks the providers that may answer, best first. It answers from the store where the store holds the span. For a gap, a metered provider (one that bills per call) refuses until you buy with `fetch`; a free one is called, and its answer is logged and written before it is read back. Every answer is cut at the read's instant `at`, so no row you could not have known then comes back.

## What does a read ask for?

A read names a product, a list of items and an instant. The product is a `DataProduct` word (`bars`, `quotes`, `news`, ...) or `series:<name>` for a dataset you registered. An item is `kind:text`, such as `equity:SPY`; a malformed one fails `400 bad_ask` before any routing. Items of different kinds mix in one read, each read under its own class. A vendor never appears in a product's name: it appears only as a pin, a provider the read names.

Four calls form the contract:

| Call | What it does |
|---|---|
| `get` (`Hub::get`) | History up to `at`, over `[from, to)` or the last `N` rows. Answers typed Arrow batches, or per symbol a `Miss` naming the gaps and what filling them costs |
| `stream` (`Hub::stream`) | Updates after `at`, in time order, within an equity session (`24h` covers all of them) |
| `held_spans` (`Hub::held_spans`) | What the store holds, per product, provider, symbol, interval and basis (`GET /held`) |
| `fetch` (`Hub::fetch`) | The only call that spends: it prices the gaps (`dry_run`) and buys only under `Policy::buy`, against your `data_budget` |

Each product has one schema (`read.rs`, `substrate/taji-brokerage/src/reference.rs`). Prices and quantities are `Decimal128(38,10)`. A vendor field that no column names is not served, so a second provider can always fill the same product ([0004](../decisions/0004-capabilities-through-the-hub.md)).

## Which provider answers?

One function decides, for every read: `engine/crates/taji-trading/src/hub/source.rs`. It lists the linked providers that serve the ask, best first, and the read walks that list, passing over a provider that has no source for it, is rate limited, errs or answers no rows. Where none answers rows, the first empty answer stands; where none answers at all, the first failure is the refusal. Either names in `tried` each provider asked or passed over and why (`empty` for no rows); a joined product's candidates and `economic`'s two sources are named alike. Nothing else routes.

A pin (`Policy::provider`) restricts the read to that one provider. It fails `not_linked` when the provider is not linked or its data is switched off, `vault_locked` when the vault holding its key is locked, and `not_served` when it does not serve the ask. With no pin, the eligible providers sort by these keys, in order:

| Key | Puts first |
|---|---|
| Live `24h` equity bars | A live feed before a delayed one, and overnight, one that is live overnight |
| Hotlist rank | For a hotlist ask, the provider's own rank of it |
| `Policy::prefer` | The provider the read prefers |
| `Ties::live_first`, streams only | The providers Taji's `Ties` (`engine/crates/taji-open/ties/src/lib.rs`) streams first |
| `link.prefer.data` | Your own list for the class, in its order |
| `Ties` names it | A provider Taji's build names, before one it does not |
| Rank | Your access tier, then `Ties`' order; for streams, a whole pushed tape, then a sampled one (`Facts::sampled`), then a polled one |

An unpinned crypto `trades` history read then keeps the order its pair's live trades stream in, after `Policy::prefer`, so history and live name one venue, each venue being its own tape; a provider that does not stream them comes last. An equity print is the one consolidated tape whichever provider serves it, so its history keeps its own order.

The window and your agent read at the current instant. A chart's first load names the provider the class streams on, so history and live are one vendor's prints, unless your `link.prefer.data` names one (`first_named` in `engine/crates/taji/src/data/mod.rs`).

## Why does one answer carry one basis?

Providers serve an equity's bars on different bases: `raw`, `split`, `split-spinoff` or `split-dividend-spinoff`. A wrong basis reads exactly like a right one, so mixing them would show only as a wrong price. Every equity bar in one answer therefore shares one basis, chosen before routing: the one you asked for; else the pin's own; else `split-spinoff` where any ranked provider states it; else the first ranked provider's (`source::unasked_basis`). A provider that cannot serve that basis refuses `not_served`. Values stay as the vendor gives them ([0007](../decisions/0007-vendor-basis-as-given.md)).

Quotes at the current instant may be delayed rows. A stream that asks `live_only` refuses a delayed plan when it opens and lapses on the first delayed tick. A stream an order is placed on (an exit's, `Policy::acts`) also refuses a plugin's process, at open and after a reroute; a recorded one (the recorder's tape) takes it. A stored read an order acts on (`HistoryAsk::acts`, a strategy's bars from the store) reads no series a plugin's process holds: a span only such a series holds is `missing` to it, as a span the store lacks is. A cursor from a single-provider read pins that provider; a composed read's cursor pins none.

## What can a read see at an instant?

Nothing knowable after `at`. A `to` past `at`'s second (`at + 1`) is refused `400 lookahead`; with no `to` the span runs through it, and every row is cut by when it became knowable:

| Rows | Knowable at |
|---|---|
| Bars | Their end, or their session's close where that is sooner (`engine/crates/taji-trading/src/hub/store/knowable.rs`). A daily bar at its date's session close, early closes included |
| Reference rows | `knowable_utc`: the vendor's instant, else the next `America/New_York` midnight after their date, else when Taji first saw them (`reference.rs`). Earnings carry their report instant; a study takes a report from before the open, where its row is stamped later that day, as known at that open (`before_open`) |
| Ticks, depth, status, imbalance, statistics | `ts_init` in nanoseconds, kept beside the vendor's `ts_event` |
| Registered datasets (`series:<name>`) | Their release instant (`release_at` in `engine/crates/taji-trading/src/hub/store.rs`), rounded up to the minute. A row whose time is missing or does not exist is withheld, never released early |

This read asks for SPY's daily bars from 25 November with `at` at 17:00 UTC on 27 November, the half day after Thanksgiving:

```json file="examples/data/past.json"
{
  "metadata": {
    "adjustment": "raw",
    "dataset_id": "bars:csv-source:SPY:D:raw",
    "provider": "{\"equity:SPY\":\"csv-source\"}",
    "source": "{\"equity:SPY\":\"store\"}",
    "timeframe": "D"
  },
  "rows": [
    {
      "symbol": "SPY",
      "provider": "csv-source",
      "start_dt": "2026-11-25T00:00:00+00:00",
      "knowable": "2026-11-25T21:00:00+00:00",
      "open": 137.31,
      "high": 140.3,
      "low": 136.39,
      "close": 139.53,
      "volume": 2000000,
      "vwap": null,
      "trade_count": null,
      "up_volume": null,
      "down_volume": null
    }
  ]
}
```

The 27 November bar is not there. Its session closed at 13:00 New York time, 18:00 UTC, an hour after `at`, so at 17:00 nobody could have known it. The 26th was a holiday and has no bar.

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

The kernel also reads many symbols as of one instant at once: `Hub::history` (`engine/crates/taji-trading/src/hub/history.rs`), which no route serves yet. It hands out one symbol's page at a time, at the caller's pace, 10,000 rows a page unless the ask names a `limit`; each page is the read `?at=` makes, from the store alone, so it fetches and buys nothing, but it names each gap with no quote (`quote_usd` absent) and asks no vendor, or that vendor's rate gate, what the gap would cost. A symbol the store does not hold, or whose read is refused, is handed out as that symbol's `missing` entry; an ask the read refuses as malformed (`bad_ask`, such as bars with no timeframe) is the ask's refusal. Its `to` is optional and never passes the instant.

Each page also names every dataset it read and that dataset's version, all from one state of the store. The page is read inside a window the store opens before the read (`Store::window`), and each version is read after the rows. A write queued after the window opened that touches one of the page's datasets, or does not say which it touches, has the page read again once that write ends; a page raced on three reads is refused `Moving`. Only bars, chains, `series:` datasets and news pinned to one provider name their datasets, so a history read of any other product is refused. A composed bars page with a member whose provider states several bases, which only held corporate actions choose among, is refused unstamped, and an unversioned `series:<name>` is read at the registration that is newest when its first page is read. A version does not yet promise the same rows: a pull applied after a newer one, a trim, or a catalog write that failed after its rows changes a dataset and leaves its version.

## Where are the rows kept?

The store is three files under its root (`engine/crates/taji-trading/src/hub/store.rs`):

| File | Holds |
|---|---|
| `pulls.db` (SQLite, `store/pulls.rs`) | The money log and the raw answers. A fetch is logged `pending` at its expected cost, reserved against `data_budget`, before the vendor call; then its raw answer. Spend is the sum of `cost_usd`. A plugin's buy is also reserved against the plugin's own budget, and its pulls name the plugin and its call's desk (`buyers`), whose sum is the plugin's spend |
| `taji.duckdb` (DuckDB) | The typed rows. One bar series per provider, class, symbol, interval and basis, held at its tier (`1m`, `5m`, `30m`, `1h`, `4h` or `D`, `Interval::of`); a `15m` or `2h` read aggregates from its tier and is never stored. Registered datasets live here too |
| `catalog.db` (SQLite, `store/catalog.rs`) | What the store holds: the coverage reads trust |

One writer thread commits rows first, then the catalog, so a failed write leaves no coverage. A crash mid-fetch is safe: on open, `pending` pulls turn `lost` and keep their cost, an answer that would not parse is parsed again rather than bought twice, and `catalog::replay` applies every logged pull before the first read. What `pulls.db` keeps an answer for is rebuilt with no vendor call; the recorded tape, a plugin's pushed rows and streamed bars are in `taji.duckdb` alone. So an open deletes no rows' file. A damaged `catalog.db` is set aside and rebuilt beside the rows (`a_damaged_catalog_is_rebuilt_beside_the_rows`). A damaged `taji.duckdb`, or one of an older layout, is set aside with the tape it holds, and the rest is rebuilt in a new one (`a_schema_upgrade_rebuilds_from_the_log_and_keeps_the_old_rows_aside`). A file set aside is `<file>.bad`, then `<file>.bad-2` and on, so none is overwritten. Nothing is set aside while `pulls.db` does not open, and a file that is not damaged but will not be read or written stops the start with one sentence naming it (`only_damage_is_damage`). `Store::dump` (`store/dump.rs`) drops a dataset's rows and coverage and keeps its pulls and spend, logged in `pulls.db` first, so a rebuild does not bring it back and only a new ask buys it again.

A product a provider serves only at the current instant answers a past `at` from the newest stored answer at or before it, else `not_served`.

## What happens when you read the same bars twice?

The first read of a span the store does not hold goes to the provider, here `csv-source` serving a made-up series. SPY's session of 2025-06-02 is one the desk's chart, which has already read the last year, never asked for:

```json file="examples/data/first.json"
{
  "metadata": {
    "adjustment": "raw",
    "dataset_id": "bars:csv-source:SPY:D:raw",
    "provider": "{\"equity:SPY\":\"csv-source\"}",
    "source": "{\"equity:SPY\":\"vendor\"}",
    "timeframe": "D"
  },
  "rows": [
    {
      "symbol": "SPY",
      "provider": "csv-source",
      "start_dt": "2025-06-02T00:00:00+00:00",
      "knowable": "2025-06-02T20:00:00+00:00",
      "open": 119.56,
      "high": 119.98,
      "low": 119.16,
      "close": 119.65,
      "volume": 5500000,
      "vwap": null,
      "trade_count": null,
      "up_volume": null,
      "down_volume": null
    }
  ]
}
```

`source` says `vendor`. The same read again comes from the store, with the same rows:

```json file="examples/data/again.json"
{
  "metadata": {
    "adjustment": "raw",
    "dataset_id": "bars:csv-source:SPY:D:raw",
    "provider": "{\"equity:SPY\":\"csv-source\"}",
    "source": "{\"equity:SPY\":\"store\"}",
    "timeframe": "D"
  },
  "rows": [
    {
      "symbol": "SPY",
      "provider": "csv-source",
      "start_dt": "2025-06-02T00:00:00+00:00",
      "knowable": "2025-06-02T20:00:00+00:00",
      "open": 119.56,
      "high": 119.98,
      "low": 119.16,
      "close": 119.65,
      "volume": 5500000,
      "vwap": null,
      "trade_count": null,
      "up_volume": null,
      "down_volume": null
    }
  ]
}
```

`GET /held` shows what the store now holds of SPY:

```json file="examples/data/held.json"
[
  {
    "product": "bars",
    "provider": "csv-source",
    "symbol": "equity:SPY",
    "timeframe": "D",
    "adjustment": "raw",
    "spans": [
      {
        "from": 1505662200,
        "to": 1796342400,
        "session": "regular"
      }
    ],
    "rows": 2318
  },
  {
    "product": "bars",
    "provider": "samplefeed",
    "symbol": "equity:SPY",
    "timeframe": "1m",
    "adjustment": "raw",
    "spans": [
      {
        "from": 1796394600,
        "to": 1796398200,
        "session": "regular"
      }
    ],
    "rows": 60
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

The daily series reaches back to 2017: the hub stored more than the one row the read asked for, so a later read of any of it calls no one. Each entry is one series: its provider, timeframe and basis (`adjustment`), its spans, each with the session whose minutes it holds, and its row count. The second entry is not from these reads: it is one session of 1m bars from `samplefeed`, which the chart's own reads put there.

## When does a read spend money?

Only through `fetch`. A `get`, and every read the window or your agent makes, never buys from a metered provider: an uncovered span answers `409 fetch_first`, a `Miss` priced by `dry_run`. `fetch` reserves the cost against `data_budget` before it calls, so two buys gated at once never pass the ceiling together. `store_only` answers from the store alone.

A gap is fetched once. A read claims the gap's pieces, and a second reader of the same pieces waits for them, then asks for the rest. A claimed piece lands even when the reader that claimed it goes away (`dropped_waiter_fetch_lands` in `engine/crates/taji-trading/src/hub/tests.rs`). A provider that is rate limited part way returns what it stored and when to ask again (`rest_after`).

## How do several providers make one series?

An unpinned bars read of one instrument with two or more members (ranked providers, plus providers the store already holds it from) is composed (`engine/crates/taji-trading/src/hub/compose.rs`). Each instant goes to the best-ranked member that holds it, and no timeframe bar is split between two. A narrower session (`regular`, `extended`) feeds its minutes into a wider view (`24h`).

Gaps are fetched from the best members at once. On interactive and live lanes (`engine/crates/taji-plugin/src/vendor/gate.rs`), a member silent for 5 s (`FIRST_PAGE`) lets the next one start too, and the first rows win. A member that answers no rows is passed over for that span alone.

Where two members meet, the join is checked against stored bars: the median OHLC difference must stay within 0.2% (`SEAM_PRICE`), zero-volume bars skipped except on indexes. A join is checked again only after a write. A rejected join refetches the staler side once; still rejected, the read refuses `409 seam` and the chart stops there. A member on another basis joins only while the symbol's held `corporate_actions` show no separating action from the read's start to its instant (`source::equity_basis`).

## How does a chart keep its series whole?

A chart reads through a `Series` (`engine/crates/taji-trading/src/hub/series.rs`): the held spans plus an in-memory span of the live 1m stream. It finds gaps on events (a read landing, a stream break, the first close), never by polling, and asks for each gap once, and again the second its provider holds through its end: a deadline on the hub's clock, which a lapsed stream does not hold up. A gap it cannot fill is reported as `SeriesEvent::Gaps`.

## How are news, earnings and search joined?

Unpinned `corporate_actions`, `earnings`, `ipos`, `news` and `search` reads union their providers' rows by exact key, filling each field group from providers in that group's order, after the cut at `at` (`engine/crates/taji-trading/src/hub/join.rs`, `products.rs`). A search waits at most 1 s on the extra providers, or takes the first to answer with `first`. At the current instant, a union read answers from the store and refreshes behind you once per freshness window (`tail_fresh`: 5 min for `news`, 15 min for `earnings`, 1 h for `corporate_actions`); `wait`, `store_only` or a past instant reads inline. Tick spans and option chains stitch by `America/New_York` day.

## How do live bars and ticks arrive?

One upstream per provider, product, symbol and timeframe fans out to every consumer in the kernel (`hub.rs`, `engine/crates/taji-trading/src/hub/feed.rs`, `stream.rs`), because a vendor subscription is scarce. Bar relays subscribe to 1m bars and fold coarser intraday bars from them.

A bar arrives `Closed`, and `Forming` while it builds if you ask. A window closes on the vendor's close, a later frame, or the kernel clock at its end plus 2 s (`CLOSE_GRACE_S`) and the plan's delay. Only the vendor marks a close `confirmed`, or, where a source sends no explicit closes, the next window's frame after it watched the window whole; a clock close never is. A source outside its hours sends `Shut` without ending the stream. A dead upstream is `Lapsed` to everyone attached and is never restarted on its own: asking again opens a fresh one.

An unserved continuous future streams and charts the contract it trades as (`trades_as`, `engine/crates/taji-trading/src/hub/contracts.rs`), reopening at each roll. A quote's `session` is the vendor's, never the clock's; its day figures are the kernel's (`hub/read.rs`).

Ticks are best effort. An upstream keeps its newest 128 rows (`TICK_DEPTH` in `hub/stream.rs`); a consumer further behind resumes at the oldest kept row, after a `Lost` update counting the prints it missed.

## What does the recorder keep with no window?

Some data cannot be bought back later, so the kernel records it on its own, window open or not. At each US equities session close it reads the whole chain of every symbol on a watchlist, in a position or a plugin that is on names (GEX's watched symbols, its last list kept across restarts), once a New York date: one read at a time per provider, on the Bulk lane, and a provider's refusal is not asked again that day. And it holds a standing subscription to each `store = true` `values` product that a layer in any desk's layout binds, on that pane's symbol, or that a desk names: a kept card's study on the study's symbols, an alert's operand on the alert's symbol, a watchlist column on each listed symbol. The store records its rows as the plugin pushes them (`engine/crates/taji/src/recorder.rs`).

It also keeps a tape of the symbols you name in `recorder_tape` ([Settings](../reference/configuration.md#recorder_tape)) and of the symbol of each pane, active or shelved, holding an order-flow layer that draws the book or the prints, and of no others. For each one it holds three live streams: the quote, the whole book, and the prints. Each stream is live (no delayed plan) and unbilled. A provider that bills for its stream is refused before anything opens, and a plugin's process may feed it. The quote and the prints are folded into one row a second while the feed is live: the quote standing, or that second's prints with the volume the kernel sided. Rows are written fifteen at a time into the same store (`engine/crates/taji/src/recorder/tape.rs`), so a stopped stream loses at most the last 15 s. A second with no row was not watched: a gap, a lost or shut feed, a stale book, or a clock jump over 5 s.

The book and the prints also go into the flow store, `flow.db` in the store root, a SQLite file of zstd segments beside `taji.duckdb` that no `taji.duckdb` rebuild deletes (`engine/crates/taji/src/recorder/book.rs`, `engine/crates/taji-trading/src/hub/flow.rs`). Each 100 ms it keeps every level whose size changed, with its last size and its peak in the 100 ms; each minute is sealed in one transaction as 100 ms, 1 s and 15 s segments, with a keyframe of the whole book where a run starts and every 15 minutes. The 1 min and 15 min tiers are rolled up an hour at a time and the 1 h and 1 d tiers a day at a time, on the first pass and each minute after. Prints are kept as they come and sealed by the minute. A killed kernel loses at most the open minute; sealed segments survive a restart and a `taji.duckdb` `SCHEMA` bump. A segment is its own coverage: a run ends where the feed is not live, the provider changes or the stream stalls, and a read names each run it served and the gap between them. The newest recorded UTC day and the `recorder_tape_days` (default 30) recorded before it are kept, pruned at the first pass and each close, and `recorder_tape_gb` (default 20) bounds the flow store's recorded days across all symbols, the oldest whole UTC day first.

A read names the tape with `tape=1s` on `get/quotes`, `get/depth` or `get/trades` and is answered off the store alone, never a vendor. `get/depth` also takes `tape=<width>` from `100ms` to `1d` in multiples of 100 ms, with `levels`, `ticks` and a `peak` per level, and `get/trades` takes `tape=ticks`; each answer's `spans` name the runs it read. [Order flow's heatmap](../../plugins/taji-orderflow/README.md) reads its history from it. A quote tail whose `to` is a recorded second is answered off it unbilled. `GET /read/recorder` lists each tape stream's holder, or why it is refused, `tape_bytes`, the tape's row text, and `flow_bytes`, the flow store's recorded segments. Measured, one symbol's 1 s tape is about 5.6 MB of quotes, 15 MB of book and 2.7 MB of prints a 6.5 h session, before compression. A footprint is kept only while a pane shows it.

The flow store's limits are targets, measured on a release build on Coinbase `crypto:BTC/USD` (its whole book, about 38.5k levels, when the source sent all of it; it now sends the best 1,000 a side) with a warm file cache; `engine/crates/taji/scripts/flow_measure.sh` measures them. Measured 2026-12-15, 06:47 to 07:47 UTC:

| Limit | Target | Measured |
|---|---|---|
| Disk | at most 1.0 GB per symbol-day for the whole-book crypto symbol, all tiers, keyframes and prints; at most 50 MB per symbol-day for a 10-level book | PASS: 29425 kB in 3600s, 0.706 GB a symbol-day; a 10-level book not measured |
| Retention | recorded segments: `recorder_tape_days` (default 30) and `recorder_tape_gb` (default 20, all symbols), whole UTC days dropped oldest first | not measured here: `prune_cuts_on_a_utc_day_keeps_bought_rows_then_fits_the_cap` |
| CPU | recording adds at most 10% of one core for the whole-book symbol over the same kernel streaming it unrecorded; at most 2% for a 10-level book | PASS: taped 15.5%, untaped 13.1% of a core: 2.4% added; a 10-level book not measured |
| Zoom | a one-day view (1,440 columns of 60 s, 200 levels a side) and a one-hour view (3,600 columns of 1 s): `GET /get/depth?tape=` in 1 s or less; the heatmap's `GET /get/taji-orderflow.depth` in 3 s or less | read as the window reads each view, rows of about two pixels of price, on the recorded hour (`to` 07:46 UTC): day `get/depth` (`tape=60s&ticks=500`): PASS 0.36s 0.29s 0.29s (4601 kB); hour `get/depth` (`tape=5s&ticks=100`): PASS 0.94s 0.95s 0.91s (57065 kB); day heatmap (`every=120&span_ms=1000&row=5`): PASS 0.70s 0.41s 0.42s (332 kB); hour heatmap (`every=5&span_ms=1000&row=1`): PASS 1.48s 1.47s 1.48s (7686 kB), a release kernel on the same recorded store. Reported, not a limit: the raw hour at one-cent rows (`tape=1s`), REPORTED 2.58s 2.34s 2.35s (362012 kB). The day view held one recorded hour |
| Crash | `SIGKILL` loses at most the open minute of each stream; every sealed segment reads back whole; the hour and day tiers are rebuilt at boot | not measured here: `heavy_a_killed_writer_loses_only_its_open_minute` |
| Restart | sealed segments survive a restart and a `taji.duckdb` `SCHEMA` bump | not measured here: `a_store_of_an_older_schema_keeps_every_flow_segment` |

`GET /read/recorder` lists what it holds: each item with its provider, the day of its first row held and the rows held. A study that counts from recorded rows counts from that first day, and its card names it. Set `recorder_off` to `true` ([Settings](../reference/configuration.md#recorder_off)) and all three stop; the answer is `off: true` and still lists what is held.

## Who may read through the hub?

| Caller | What it gets |
|---|---|
| Window and agent | Every product over the wire. The kernel computes each figure with trading meaning (ratios, surprises, day changes, session labels, seam checks, pushed views in `engine/crates/taji/src/views/mod.rs`), so clients only scale, format and draw ([0001](../decisions/0001-kernel-computes.md)) |
| Process plugins | One read door, `get/<product>`, bounded by their manifest's `[grants] reads` and `[[sources]]` ([Manifest](../plugins/manifest.md)) |
| Vendors | Nothing above the hub. Vendor clients and credentials live behind `Hub` and its gate, held by `engine/crates/taji-trading/tests/dependency_audit.rs` ([0005](../decisions/0005-no-key-reaches-a-client.md)) |

A read-through ask (`trades`, `quotes`, `depth`) is never stored by the read. It joins an identical ask already in flight unless it says `refresh`, and a landed answer is not reused (`joined` in `hub/products.rs`). No read of `trades`, `quotes`, `depth`, `economic`, `filing_sections`, full-text `filings` or symbol and directory `holdings` writes to `taji.duckdb`; the recorder's tape is the one writer of the first three, and no last-value quote cell exists. A plugin product writes there only when its manifest says `store = true`: the kernel then records the rows its process pushes and answers ([Manifest](../plugins/manifest.md)).

## Which refusals can a read answer?

| Code | Status | When |
|---|---|---|
| `bad_ask` | 400 | A malformed item or word |
| `lookahead` | 400 | `to` past `at + 1` |
| `fetch_first` | 409 | A gap only a metered provider can fill |
| `seam` | 409 | A join past 0.2% after one refetch |
| `vault_locked` | 409 | A pinned provider's key is in a locked vault |
| `not_linked` | 422 | A pinned provider is not linked, or its data is off |
| `rate_limited` | 429 | The provider is rate limited; `rest_after` says when to ask again |
| `not_served` | 501 | No linked provider serves the ask, or not on its basis |

Every code and its status is `schema Code` in `schema/wire.json` ([Wire](../reference/wire.md)).

## What is not built yet?

- Trade corrections and retractions are not typed on `trades` rows.
- Store writes land asynchronously. A reader beside a queued write sees only landed rows and may fetch the span again (`identical_gets_beside_a_queued_write_fetch_twice` in `hub/tests.rs`), except a `Series` reader, whose `Landed` overlay tracks its queued bars.
- Stream backfill (`StreamAsk::since_utc`) is refused as `bad_ask`: read the span, then stream.

## See also

- [Wire](../reference/wire.md): every route, its words and its refusals.
- [Read bars over the wire with curl](../cookbook/wire-read-bars.md): the first call above, from your own shell.
- [Add a data source](../plugins/source.md): a provider of your own behind the hub.
- [Write a compiled-in provider](../plugins/provider.md): a data source or brokerage built into the kernel.
- [Coverage](../reference/coverage/README.md): which provider serves which product.
- [Architecture](overview.md): processes, clients, boundaries.
