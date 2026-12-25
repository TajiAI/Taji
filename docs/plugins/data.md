# History and purchases in a plugin

**A process plugin reads what Taji's store holds: `scan` reads history across many symbols as of an instant, `held` lists what the store holds, and a `get` of bars or chains reads one span. None of them buys. A plugin buys data, a `dry_run` quote included, only with `buy`, inside one of its verb calls still open on a desk, under a budget you set for it by hand, which starts at $0.** So every dollar a plugin spends is tied to an act you or your agent started on a desk, and to a ceiling only you raise.

A plugin that computes from history, as [GEX](../../plugins/taji-gex/README.md) computes its levels from the option chains Taji holds, reads the store freely and as often as it likes. Filling a gap is a purchase, even a free one: it reaches a vendor and spends its rate and your quota.

```mermaid
flowchart LR
  process["Plugin process"] -->|"get, scan, held"| store["Store"]
  process -->|"buy, inside an open call"| kernel["Kernel"]
  you["You, in Taji's window"] -->|"sets"| budget["Plugin budget"]
  kernel -->|"checks"| budget
  kernel -->|"checks"| device["Data budget"]
  kernel -->|"fetch"| source["Source"]
  source -->|"rows"| store
```

Read it from the left. A plugin's `get`, `scan` and `held` go to the store alone. A `buy` goes to the kernel, which checks that the verb call it names is still open, then reserves its cost against the plugin's own budget and the device's [data budget](../reference/glossary.md#data-budget) in one step, and only then fetches from the source, whose rows land in the store for the next read.

## What can a plugin read without buying?

Each of these reads a product the manifest's [`[grants] reads`](manifest.md#grants) names, and fetches no vendor's data:

| Ask | Reads | A span the store lacks |
|---|---|---|
| `get` of `bars` or `chains` | one span, as `GET /get/<product>` with `store_only=1` | `409 fetch_first` |
| `scan` | `bars`, `chains`, `series` or `news` across many symbols as of an instant | named in the scan's `missing` |
| `held` | what the store holds of `bars`, `chains` or `series`, without rows | not listed |
| `stream` of `chains` where no source streams them | today's stored chain, read again at each `every`, with `store_only=1` | `409 fetch_first`, which ends the feed, on a day the market is shut too |

The kernel adds `store_only=1` to a process's `get` of bars or chains and refuses any other `store_only` `403 not_granted`, so a plugin computes on what Taji already holds; a span it lacks is filled when you, your agent or a chart reads it, or when the plugin buys it. While Taji is reading one of the plugin's figures (a read of its node or product still open, or a live subscription to its product held), the same `get` or `stream` reads as the wire's does, so a span a free source holds is filled; a priced span stays `409 fetch_first`, and a `buy`.

## How does `scan` read history?

As of an instant: `{"scan": {"product", "symbols", "at", "from"?, "credit", …}}` reads each symbol's rows that were knowable by `at`, from `from` (at most `at`) on, page by page. It names no `to`: a `to`, or a `from` past `at`, is `400 lookahead`, so a backtest can never read a row from after the moment it replays. Because it fetches nothing, `provider` may pin any provider's word, granted or not.

The kernel streams it in frames, each at most 512 KiB (a row larger than that goes alone), with `credit` the frames it may send before the plugin asks for more with `more`, 16 outstanding at most. So the plugin, not the kernel, decides how much it holds in memory, and a scan it stops reading waits. A scan holds none of the eight ask places, so a long one never starves a `get`; 4 may be open, and the process's exit ends them all.

The scan ends with `end`, `null` once every symbol is read or the plugin sent `stop`, else the refusal that ended it, and `missing`, an entry for each symbol the store does not hold over the span. A scan of a span the store lacks answers no rows for it and fetches nothing: buying it is `buy`'s. Frames, refusals and an exchange are in [the protocol](protocol.md#asks).

## How does a plugin see what the store holds?

With `held`: `{"held": {"product", "symbols"?}}` answers one row per series the store holds, `GET /held`'s entry beside its `dataset`, the store's id for it, with each span it covers and its row count; a chain's spans are New York days, and a `series` registration's symbol is `series:<name>@<N>`. GEX asks it which chain days it holds before it reads levels or quotes a backfill. Like `scan`, it fetches nothing and lists every provider's series.

## When may a plugin buy?

`{"buy": {"call", "product", "query", "dry_run"?}}` runs `POST /fetch`'s path for the process, only while `call`, the `id` of one of its `verb` calls, is still open and bound to a desk. That desk is the fetch's `desk_id`, and the pull it logs names the plugin and the desk. `dry_run: true` asks the price alone and reserves nothing; it needs an open call too, since a metered vendor prices on your key.

| Refusal | When |
|---|---|
| `409 call_settled` | the call was answered, timed out, passed its 30 minutes, lost its desk, or was never sent |
| `403 page` | the call came from Taji's page, your own pane's `verb` among its callers (the call's `by` is `page`) |
| `403 no_desk` | the call is bound to no desk |
| `404 desk` | the call's desk has no directory: Taji runs stateless or from a snapshot, or the desk was made with none |
| `402 budget` | the buy passes the plugin's budget or the device's; `reason` names which, as `the data budget of <id> refuses $q, $s spent of $c; raise it in Taji's window: Plugins` |
| `403 not_granted` | a product `[grants] reads` does not name, or a provider other than the plugin's own source |

A buy is answered `{"fetched": …}` once every store write it made has landed, so a `scan` right after it reads what it bought. A buy already running when its call settles finishes, and its rows land; only a new one is refused. After a buy that is no quote, Taji frames `changed plugins`, so the Plugins sheet shows the new spend. A chain is bought as of now: `/fetch` drops a chain's `from`, `to` and `at`, so no source sells a past chain day through `buy` yet, and GEX's backfill stops `502 not_landed` at its first buy with none bought.

GEX's backfill of SPY from four days back, with Taji holding one chain day of it, sent its first `buy` inside its open call: priced $0, a free source's, it passed GEX's $0 budget and was answered, but a chain is bought as of now, so Taji still held no chain of 2026-11-30 and the backfill stopped. The desk's `taji-gex/levels` read afterwards carries its outcome:

```json file="examples/desks/backfilled.json"
{
  "backfill": {
    "at": 1796446798,
    "bought": [],
    "days": [
      {
        "date": "2026-12-04",
        "flip": "131.619428125",
        "net": 21096685.866838455,
        "spot": "141.28",
        "ts_utc": 1796398200
      }
    ],
    "from": 1796052600,
    "held": [
      "2026-12-04"
    ],
    "missing": [],
    "quote_usd": "0",
    "refused": {
      "error": "not_landed",
      "reason": "a buy of equity:SPY's chain of 2026-11-30 was answered, but Taji holds no chain of that day after it",
      "status": 502
    },
    "symbol": "equity:SPY"
  },
  "symbols": [
    {
      "levels": {
        "above_spot": 40487453.86010844,
        "below_spot": -19390767.993270136,
        "call_wall": "143",
        "calls": 382920254.10353917,
        "delay_s": null,
        "delayed": null,
        "flip": "131.619428125",
        "magnet": "143",
        "max_pain": "141",
        "move": null,
        "move_high": null,
        "move_low": null,
        "move_used": null,
        "net": 21096685.866838455,
        "oi_date": null,
        "put_wall": "141",
        "puts": -361823568.2367007,
        "same_day": 0.0,
        "spot": "141.28",
        "ts_utc": 1796398200
      },
      "missing": null,
      "symbol": "equity:SPY"
    }
  ]
}
```

*Captured 2026-12-04 on a keyless headless kernel, with GEX staged in `TAJI_PLUGINS` and samplefeed the only chain source; the backfill is [A plugin on each desk](desks.md#what-does-gex-answer-on-a-desk)'s.*

## How long does a call stay open?

A `direct` verb's call is open until the process answers it or `call_timeout_s` passes (30 s by default). It settles as its answer line is read, so a `buy` sent after the answer is already `409 call_settled`: buy before you answer. A call Taji's page made, your own pane's `verb` among them, opens no buying window: a `buy` inside it is `403 page`, a quote too, so a purchase follows only a call you made by hand in a sheet, your agent made or the local token made. The call's `by` says which.

An `answers = "changes"` verb is for work that outlasts that. The kernel answers it `202` at once and keeps the call open, with no `call_timeout_s`, until the first of:

- the process answers it;
- the process exits;
- its desk is deleted (the `desk` call's `deleted` settles it first);
- 30 minutes pass. Taji then logs it, and drops the process's late answer.

A plugin holds at most 8 such calls; a ninth is `429 busy` before it reaches the process, and one settling frees a place. Each shows in Quit's list as `<id>: <route>` while it is open ([A plugin on each desk](desks.md#how-does-a-plugin-add-to-desk-search-and-quits-list)). The ceiling bounds how long a purchase window lasts: without it, a plugin that never answered would hold one for its whole life. Work longer than 30 minutes is split into calls by its plugin, as GEX caps a backfill at 20 days.

## Who sets a plugin's budget?

You do, by hand, in Taji's window: a process plugin with verbs shows `Data budget $<budget> · $<spent> spent` on its page in the Plugins sheet, and **Set budget** opens its budget page ([Use plugins](../guide/plugins.md#a-plugins-data-budget)). The page posts `POST /verb/plugins/budget` `{id, data_budget}` with the window's [by-hand token](../reference/glossary.md#by-hand-token). Every other token is refused `403 hand`, `wire-token` included, and so is the phone's door, so neither the plugin, your agent nor a script running as you can raise it.

- **It starts at $0.** A plugin you never budgeted is refused every paid buy, `402 budget`. A buy that costs $0, a free source's fill, still passes a $0 budget.
- **The device's budget holds every buy too.** A plugin's buy is reserved at its quote against both ceilings in one step, so two buys at once never pass either together on their quotes. Its pull is logged at the source's own quote, which for a product other than bars is asked again just before the vendor call, and raised to the vendor's bill where that comes in higher; neither is checked against the ceilings again, so either can take the spend past them.
- **Its spend is every pull naming its id.** `GET /read/plugins` gives each row `data_budget` and `spent_usd`, decimal strings. A per-desk spend is not read anywhere yet.
- **It is kept by id**, in `<state dir>/plugins/<id>/data_budget.json`, outside the folders the plugin may write. An install of an id no record names, or from another publisher, starts it at $0 again; nothing else clears it, so a `TAJI_PLUGINS` or bundled plugin reads a budget left under its id.

## What does a plugin your agent writes get?

`scan`, `held` and a store-only `get`, each under its `[grants] reads`. It cannot buy: a [written plugin](written.md) declares no verbs, so it never holds an open call.

## What is not built yet?

- **Dataset versions.** A scan frame and a `held` row name no dataset version.
- **Past chain days.** No source sells a past day's chain through `buy` ([above](#when-may-a-plugin-buy)).
- **A quote outside a call.** A store-only `get` of a span the store lacks, or a polled `chains` stream's first read of one, still prices the gap, which on a metered source asks the vendor's cost endpoint on your key, outside any call. A `get` of `quotes`, `trades` or `news` reads the vendor as the window's read does, and so does a `stream` of `depth`, `trades` or a chain a source streams live.
- **More scans.** `scan` does not read search listings, ranged products (news by range, earnings) or past its `limit` with a cursor.

## See also

- [A plugin on each desk](desks.md): desk verbs, the `answers = "changes"` call, and what a plugin shows on a desk.
- [The process protocol](protocol.md#asks): `scan`, `held` and `buy`, their frames and refusals.
- [Data: how the hub reads market data](../architecture/data.md): the store, `fetch` and the device's data budget.
- [Use plugins](../guide/plugins.md): a plugin's budget in the window.
