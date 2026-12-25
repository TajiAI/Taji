# Quickstart: your first session

You will have a daily chart of `equity:SPY`, a simulated order filled on it, your agent reading that order back, and a sealed vault ready for a provider's key. It needs no account and no key.

You need a Mac, a Windows PC or a Linux machine with the network, and, for step 4, Claude Code or Codex signed in.

## 1. Install and open Taji

Install the app ([Install Taji](app.md)), or build it from source ([Build from source](install.md)) and run `make dev` at the repository root. Open Taji.

The window opens on the welcome. Click **Get started**.

- Taji's kernel, `taji`, is now running on your machine. It owns your desks, accounts, orders and market data; the window is one of its clients.
- It made `taji_sim`, a simulated broker for equities, futures and crypto with no key, and for options once a brokerage is linked.

## 2. Open the chart

Past the welcome, Taji walks four steps, listed at the top of the window: **Agents** connects your AI apps, **Vault** seals the vault that will hold your keys, **Accounts** links brokerages and data vendors, and **Plugins** shows the four that come built in. Click **Not now** on Agents, seal the vault and save the backup password it shows once, click **Skip for now** on Accounts, since free public data is already on, then **Open my desk**. You can connect your agent later ([Connect your agent](agent.md)).

The desk opens on a daily chart of `equity:SPY` from Yahoo Finance. The picture below was captured on a made-up series, so its prices and source tag differ from yours:

![A daily candlestick chart of a made-up SPY series with volume, labelled CSV source](examples/first-chart/shot.png)

The chart draws bars the kernel serves, here its newest five from `GET /get/bars?symbols=equity:SPY&timeframe=D&limit=5`, which answers [Arrow](../reference/wire.md#arrow-answers), decoded below.

<details>
<summary>What the kernel answered</summary>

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

</details>

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY: your chart shows the market on your date.*

- With no key, the kernel reads these data sources:

  | Source | Serves | Reaches |
  |---|---|---|
  | Yahoo Finance | Bars, delayed quotes, option chains, fundamentals, earnings, movers, economic calendar | `HOSTS` in `plugins/yahoo/src/lib.rs` |
  | Cboe | Daily history of SPX, VIX, VIX1D and VVIX (`index_daily`) | `cdn-api.cboe.com` |
  | SEC EDGAR | Filings, financial statements, insider trades, fund holdings | `data.sec.gov`, `www.sec.gov`, `efts.sec.gov` |
  | SSGA | What an SPDR fund holds, the S&P 500's members, and their weights (`constituents`) | `www.ssga.com` |
  | Coinbase | A coin's live order book and trades, and its trade history | `advanced-trade-ws.coinbase.com`, `api.exchange.coinbase.com` |
  | Kraken | A coin's live order book, to 1,000 levels, and trades, and its trade history | `ws.kraken.com`, `api.kraken.com` |
  | Bitstamp | A coin's live orders one by one, and trades | `ws.bitstamp.net`, `www.bitstamp.net` |
  | Robinhood Legend window | Futures' quotes, trades, book and bars, a crypto pair's book and bars, equity prints and books, a live option chain, statistics and news, once you switch on the Robinhood plugin's `window` option in Connections | Robinhood Legend in Taji's own Chrome window (`LEGEND` in `plugins/robinhood-agentic/src/window/mod.rs`) |

- Yahoo Finance is contacted at boot; the others only when a read or a live stream asks. Symbol logos come from `logos.taji.is` (`TAJI_LOGO_URL=` turns them off).
- To turn a source off, set `{"data.<id>": false}` in `<state dir>/settings.json` ([Configuration](../reference/configuration.md), [Security](../architecture/security.md)).

## 3. Place a simulated order

Press `⇧T` anywhere outside a text field. The ticket opens on the chart's symbol, on a market buy, and the book chip in the top bar names the account it goes to, `taji_sim`. Set **Shares** to 1 and press **Buy**.

**Positions and orders** shows the order **Filled**.

<details>
<summary>What the kernel answered</summary>

The ticket stages the order as the account's draft, then places that draft by its revision:

```json file="examples/first-session/stage.json" title="stage.json"
{
  "node": "trading/taji_sim/draft",
  "rev": "01a241ad-34c0-7053-986f-9c8e00000001"
}
```

```json file="examples/first-session/place.json" title="place.json"
{
  "node": "trading/taji_sim/draft",
  "intent_id": "01a241ad-34c0-7053-986f-9c8e00000002"
}
```

The order is the newest row of `GET /read/trading/taji_sim/orders?limit=1`:

```json file="examples/first-session/order.json" title="order.json"
{
  "rows": [
    {
      "account": "taji_sim",
      "acked_utc": 1796398200,
      "adopted": false,
      "answer": "PLACED BUY MKT 142.62",
      "at_utc": 1796398200,
      "avg_fill_price": "141.29",
      "chase": null,
      "draft_rev": "01a241ad-34c0-7053-986f-9c8e00000001",
      "ended": null,
      "ended_utc": 1796398200,
      "exits": null,
      "fees": null,
      "filled_qty": "1",
      "held": null,
      "intent": {
        "account": "taji_sim",
        "intent_id": "01a241ad-34c0-7053-986f-9c8e00000002",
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
        "ref_price": "141.11",
        "ref_price_asof": "2026-12-04T00:00:00Z",
        "source": "Human"
      },
      "intent_id": "01a241ad-34c0-7053-986f-9c8e00000002",
      "item": "equity:SPY",
      "limit_now": null,
      "line_state": null,
      "live": false,
      "price_now": null,
      "replaced_utc": [],
      "resting_qty": null,
      "route_why": null,
      "state": "Filled",
      "stop_now": null,
      "successor": null,
      "why": "filled at samplefeed's ask of 2026-12-04T15:30:00Z"
    }
  ],
  "rows_total": 1
}
```

</details>

*Captured 2026-12-04 on a headless kernel.*

- A market buy fills at the ask standing when it arrives, else at the first print after it ([Orders](../architecture/orders.md)).
- Placed while the market is closed, it stays **Working** and fills on the first price of the next session.
- No money moves: `taji_sim` is a simulator ([Trade](trading.md)).

## 4. Ask your agent

Press `⌘K` and type:

> Buy 1 share of SPY on `taji_sim` at market, then tell me its state and, once it fills, the price and why.

Your agent places the order on the same account, stating every term itself, so your ticket stays as it was. The window shows its work as it goes.

- The order is not held for your approval, because **Agent approvals** is off on `taji_sim` ([Trade](trading.md)).
- The same prompt works from your own agent app once it is connected ([Connect your agent](agent.md)).

## 5. Your vault

You sealed it in the first run's **Vault** step: **Seal with Touch ID** on a Mac that has it, **Seal with Windows Hello** on Windows 11 24H2 or later that has it, else **Seal vault**. Taji showed the backup password once, which it cannot recover, and sealed the vault under it when you clicked **I saved it**. To change the backup password later, open **Settings**, click **Manage** on the **Vault** row, then **New backup password**.

The vault holds the keys you link. It lives in `<state dir>`: `~/Library/Application Support/Taji` on macOS, `%LOCALAPPDATA%\Taji` on Windows, `~/.local/share/taji` on Linux.

- It locks at each restart and, unless you turn that off, 12 hours after an unlock. Your agent cannot unlock it. While it is locked, the chart and `taji_sim` still work.
- To link a provider, click **Link** on its row in **Connections** and follow its steps. Taji checks a key with its provider before storing it, and a refused key is not stored.

## If something goes wrong

- **The chart stays empty.** The kernel reads Yahoo Finance over the network. Check your connection, and that `data.yahoo` is not `false` in `<state dir>/settings.json`.
- **The order stays Working.** The market is closed, or no price has reached `taji_sim` since you placed it. It fills on the first price that arrives.
- **`touchid: unbound on this build …` or `hello: unbound on this build …` in `<state dir>/taji.log`.** This build's Touch ID or Windows Hello slot is not bound to Taji's signature. Sealing with either still works, and the Vault step says what it guards against: someone else using this device or a copied disk, not other software running as you. Your backup password always opens the vault.

## Next

- Lay out panes and charts in [Desks and panes](desks.md).
- Place, change and cancel orders in [Trade](trading.md).
- Connect Claude Code or Codex in [Connect your agent](agent.md).
- Write an indicator in [Your first indicator](../indicators/first-indicator.md).
