# Quickstart: your first session

You will have a daily chart of `equity:SPY`, a simulated order filled on it, your agent reading that order back, and a sealed vault ready for a provider's key. It needs no account and no key.

You need a Mac, a Windows PC or a Linux machine with the network, and, for step 4, Claude Code or Codex signed in.

## 1. Install and open Taji

Install the app ([Install the app](app.md)), or build it from source ([Build from source](install.md)) and run `make dev` at the repository root. Open Taji.

The window opens on the welcome. Click **Get started**.

- The kernel, `taji`, has started on your machine: one process that owns your desks, accounts, orders and market data. The window is one of its clients.
- On first boot it made `taji_sim`, a simulated broker inside the kernel for equities, options, futures and crypto, with no key and no vendor.

## 2. Open the chart

**Link your first provider** lists what you can link. Its foot reads `SEC EDGAR and Yahoo Finance on, no key needed.`, then Yahoo's terms: they do not permit automated access, which is how Taji reads Yahoo Finance. Click **Continue to Taji**.

The desk opens on a daily chart of `equity:SPY` from Yahoo Finance. The picture below was captured on a made-up series, so its prices and its source tag differ from yours:

![A daily candlestick chart of a made-up SPY series with volume, labelled CSV source](examples/first-chart/shot.png)

The chart draws bars the kernel serves. Its newest five, as the kernel answers `GET /get/bars?symbols=equity:SPY&timeframe=D&limit=5`:

```json file="examples/first-chart/bars.json" title="bars.json"
[
  {
    "symbol": "SPY",
    "provider": "csv-source",
    "start_dt": "2026-11-27T00:00:00+00:00",
    "knowable": "2026-11-27T18:00:00+00:00",
    "open": 139.47,
    "high": 139.58,
    "low": 139.38,
    "close": 139.51,
    "volume": 2400000,
    "vwap": null,
    "trade_count": null,
    "up_volume": null,
    "down_volume": null
  },
  {
    "symbol": "SPY",
    "provider": "csv-source",
    "start_dt": "2026-11-30T00:00:00+00:00",
    "knowable": "2026-11-30T21:00:00+00:00",
    "open": 139.56,
    "high": 140.04,
    "low": 138.89,
    "close": 139.93,
    "volume": 4000000,
    "vwap": null,
    "trade_count": null,
    "up_volume": null,
    "down_volume": null
  },
  {
    "symbol": "SPY",
    "provider": "csv-source",
    "start_dt": "2026-12-01T00:00:00+00:00",
    "knowable": "2026-12-01T21:00:00+00:00",
    "open": 139.8,
    "high": 140.71,
    "low": 139.01,
    "close": 140.42,
    "volume": 4400000,
    "vwap": null,
    "trade_count": null,
    "up_volume": null,
    "down_volume": null
  },
  {
    "symbol": "SPY",
    "provider": "csv-source",
    "start_dt": "2026-12-02T00:00:00+00:00",
    "knowable": "2026-12-02T21:00:00+00:00",
    "open": 140.84,
    "high": 141.21,
    "low": 140.78,
    "close": 141.19,
    "volume": 4500000,
    "vwap": null,
    "trade_count": null,
    "up_volume": null,
    "down_volume": null
  },
  {
    "symbol": "SPY",
    "provider": "csv-source",
    "start_dt": "2026-12-03T00:00:00+00:00",
    "knowable": "2026-12-03T21:00:00+00:00",
    "open": 141.45,
    "high": 143.43,
    "low": 141.23,
    "close": 142.62,
    "volume": 5000000,
    "vwap": null,
    "trade_count": null,
    "up_volume": null,
    "down_volume": null
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY: your chart shows the market on your date.*

- With no key, the kernel reads three data sources:

  | Source | Serves | Reaches |
  |---|---|---|
  | Yahoo Finance | Bars, delayed quotes, option chains, fundamentals, earnings, movers, economic calendar | `HOSTS` in `plugins/yahoo/src/lib.rs` |
  | Cboe | Daily history of SPX, VIX, VIX1D and VVIX (`index_daily`) | `cdn-api.cboe.com` |
  | SEC EDGAR | Filings, financial statements, insider trades, fund holdings | `data.sec.gov`, `www.sec.gov`, `efts.sec.gov` |

- Yahoo Finance is contacted at boot; SEC EDGAR and Cboe only when a read asks. Uncached symbol logos come from `logos.taji.is` (`TAJI_LOGO_URL=` turns them off). To turn a source off, set `{"data.<id>": false}` in `<state dir>/settings.json` ([Configuration](../reference/configuration.md), [Security](../architecture/security.md)).

## 3. Place a simulated order

Press `⇧T` anywhere outside a text field. The ticket opens on the chart's symbol, on a market buy, and the book chip in the top bar names the account it goes to, `taji_sim`. Set **Shares** to 1 and press **Buy**.

The ticket stages the order as the account's draft, then places that draft by its revision. The kernel's answers:

```json file="examples/first-session/stage.json" title="stage.json"
{
  "node": "trading/taji_sim/draft",
  "rev": "01a24252-797d-7263-8cb3-f5bb48bce12a"
}
```

```json file="examples/first-session/place.json" title="place.json"
{
  "node": "trading/taji_sim/draft",
  "intent_id": "01a24252-7a6c-7261-a3a1-f945557b1f3a"
}
```

**Positions and orders** shows the order. It is the newest row of `GET /read/trading/taji_sim/orders?limit=1`:

```json file="examples/first-session/order.json" title="order.json"
{
  "rows": [
    {
      "account": "taji_sim",
      "acked_utc": 1796409031,
      "adopted": false,
      "answer": "PLACED BUY MKT 142.62",
      "at_utc": 1796409031,
      "avg_fill_price": null,
      "chase": null,
      "ended": null,
      "ended_utc": null,
      "exits": null,
      "fees": null,
      "filled_qty": "0",
      "held": null,
      "intent": {
        "account": "taji_sim",
        "intent_id": "01a24252-7a6c-7261-a3a1-f945557b1f3a",
        "kind": {
          "Order": {
            "entry": "Market",
            "instrument": {
              "Equity": {
                "symbol": "SPY"
              }
            },
            "qty": "1",
            "side": "Buy",
            "tif": "Day"
          }
        },
        "ref_price": "142.62",
        "ref_price_asof": "2026-12-04T00:00:00Z",
        "source": "Human"
      },
      "intent_id": "01a24252-7a6c-7261-a3a1-f945557b1f3a",
      "item": "equity:SPY",
      "limit_now": null,
      "line_state": "WORKING",
      "live": false,
      "price_now": null,
      "replaced_utc": [],
      "resting_qty": "1",
      "route_why": null,
      "state": "Acked",
      "stop_now": null,
      "successor": null,
      "why": null
    }
  ],
  "rows_total": 1
}
```

*Captured 2026-12-04 on a headless kernel.*

- A market buy fills at the ask standing when it arrives, else at the first print after it ([Orders](../architecture/orders.md)).
- The capture read the order the instant after the place, before it filled: `state` `Acked`, `line_state` `WORKING`, `filled_qty` `0`. **Positions and orders** turns it **Filled** when it fills.
- Placed while the market is closed, it stays **Working** and fills on the first price of the next session.
- No money moves: `taji_sim` is a simulator ([Trade](trading.md)).

## 4. Ask your agent

Press `⌘K` and type:

> Buy 1 share of SPY on `taji_sim` at market, then tell me its state and, once it fills, the price and why.

Your agent stages and places the order over MCP on the same account draft the ticket uses, and the window shows its work as it goes.

- The order is not held for your approval, because **Agent approvals** is off on `taji_sim` ([Trade](trading.md)).
- The same prompt works from your own agent app once it is connected ([Connect your agent](agent.md)).

## 5. Seal your vault

Open **Connections**, click the **Vault** row, and click **Seal your vault** (**Seal your vault with Touch ID** on a Mac that has it). Copy the backup password, which Taji shows once and cannot recover, and click **I saved it**.

The vault holds the keys you link. It lives in `<state dir>`: `~/Library/Application Support/Taji` on macOS, `%LOCALAPPDATA%\Taji` on Windows, `~/.local/share/taji` on Linux.

- It locks at each restart and, unless you turn that off, 12 hours after an unlock. Your agent cannot unlock it. While it is locked, the chart and `taji_sim` still work.
- To link a provider, click **Link** on its card in Connections and follow its steps. Taji checks a key with its provider before storing it, and a refused key is not stored.

## If something goes wrong

- **The chart stays empty.** The kernel reads Yahoo Finance over the network. Check your connection, and that `data.yahoo` is not `false` in `<state dir>/settings.json`.
- **The order stays Working.** The market is closed, or no price has reached `taji_sim` since you placed it. It fills on the first price that arrives.
- **`touch id: unbound on this build (docs/guide/first-session.md)` in `<state dir>/taji.log`.** This build's Touch ID slot is not bound to Taji's signature. Sealing with Touch ID still works, and the sheet says what it guards against: someone else using this device or a copied disk, not other software running as you. Your backup password always opens the vault.

## Next

- Lay out panes and charts in [Desks and panes](desks.md).
- Place, change and cancel orders in [Trade](trading.md).
- Connect Claude Code or Codex in [Connect your agent](agent.md).
- Write an indicator in [Your first indicator](../indicators/first-indicator.md).
