# Place and cancel orders

You pick the account your orders go to, place an order from the ticket, the chart or the ladder, cancel it, and decide whether your agent's orders wait for you. You need a running window ([install](app.md) or [build](install.md)); `taji_sim`, Taji's simulated account, needs no key, and the [quickstart](first-session.md) places a first order on it.

## Pick an account

1. Open Accounts (Account › Accounts in the left bar). It lists every linked account of the stage, with one book across them.
2. Read each account's handle: `taji_sim`, `<venue>_paper_<last four>` or `<venue>_live_<last four>`, the last four being the venue's own account number's. A handle always spells its side of the paper and live line.
3. Pick where orders go in the top bar's book chip. Its popover lists Paper, then Live, each with its accounts and, with more than one, Intelligent routing (each order to the account the router picks). Picking an account in the other stage switches the window's stage to it.

Every launch starts on the paper stage. The paper stage holds every account that is not live, `taji_sim` included.

`taji_sim` is a simulated broker inside Taji, made the first time Taji starts, for equities, options, futures and crypto. It keeps its book and journal across restarts, and no order it takes leaves your machine. It refuses a market order on one option contract, a futures market order outside the contract's Globex session, and a resting equity order on a symbol with no quote stream; with no brokerage linked it refuses every option order, since Yahoo streams no option bars and dates no option quote. Once one is linked, a limit order on one contract fills only where that contract has bars. [Orders](../architecture/orders.md#how-does-taji_sim-fill-an-order) holds its fill rules.

## Place an order

1. Open the ticket: it floats over the chart. Shift+T, pressed anywhere outside a text field, opens it on the focused chart (else the last one focused) on a market buy, and places nothing.
2. Pick buy or sell with the bid and ask halves, the type with the tabs (Market, Limit, Stop, and any other the account offers), and the size. Exits adds a take profit and a stop loss. The line under the halves names the account and stage the order goes to.
3. Press the button.

Staging reaches no venue; only the place does. A place passes the kernel's checks and is written to the account's journal before it goes to the account's venue, which for `taji_sim` is the simulator inside Taji ([Orders](../architecture/orders.md#where-does-an-order-go-before-it-reaches-a-broker)).

Other ways to stage one:

- A staged order draws on the chart; its Buy or Sell chip places it, behind a confirm unless One-click trading is on (Chart settings › Trading; off by default).
- ⇧B and ⇧S stage a market order at the quoted side, ask or bid; with no quote on that side they send nothing and say so. A ladder click stages a limit. With One-click trading on, each places at once.
- Click the chart's price-axis + or right-click the plot to stage a limit or stop there.

Dragging a working order's line to a new price asks to confirm unless One-click trading is on. Orders are tested on paper, sim and demo accounts only, apart from one Robinhood option spread.

## Let the limit price follow the quote

A limit's price, or an option spread's net, can follow the live Bid, Mid or Ask until you send it, so the order goes out at the market's price of that moment, not the one the ticket opened on.

1. Pick Limit on the ticket, or open an option spread's ticket from the chain.
2. Pick Bid, Mid or Ask in the Track row, or press ⌥Q to turn tracking on at your last pick, or off. The price field's border turns teal and the price moves with the quote, at most four times a second.
3. Press the button. Taji sends the price it holds at the click; no confirm or approval freezes an earlier one.

Typing a price, a step of the options ticket's price arrows and a drag of the staged line each stop tracking; the Track row then reads Off. A ticket you open at a price you named (a ladder click, the price axis's +) starts Off; any other starts at your last pick, Mid the first time. Tracking ends at the send: a working order stays where it was sent, unless you gave it a chase.

The price lands on the instrument's tick, its venue's own ladder where the venue states one, else the exchange's: an SPX option moves by 0.05 under $3.00 and 0.10 from there, and an SPX box or roll's net by 0.01. Between two ticks it rounds to the passive one, the side that pays you more: a buy down, a sell up, a spread's net to the smaller debit or the larger credit.

When the price cannot follow, it stays where it is, the border turns amber and the Track row says why:

- **No quote to track.** The symbol has no live quote stream yet.
- **A live order does not track a delayed quote.** On a live account, a delayed feed (Alpaca's indicative option feed among them) prices nothing.
- **The net straddles zero: Bid and Ask hold.** A spread whose bid is a credit and whose ask a debit has no side to rest on; Mid still follows.
- **A plan is written over this entry.** A plan's own prices win.

Ask your agent to put an order in your ticket and it sets the same thing with `track`; an order it places itself states its price. The capture below stages a 10-share SPY buy limit tracking Mid, reads the ticket once it follows, then types a price:

```json file="examples/trading-track/calls.json" title="calls.json"
[
  {"name": "bars", "method": "GET", "route": "/get/bars?symbols=equity:SPY&timeframe=D&limit=1"},
  {"name": "stage", "method": "POST", "route": "/verb/trading/taji_sim/draft/stage", "body": {"symbol": "equity:SPY", "side": "buy", "qty": 10, "order_type": "limit", "price": "{bars.[-1].close}", "spot": "{bars.[-1].close}", "track": "mid"}},
  {"name": "ticket", "method": "GET", "route": "/read/trading/taji_sim/ticket", "until": ".track.held == null and .quote != null"},
  {"name": "typed", "method": "POST", "route": "/verb/trading/taji_sim/draft/edit", "body": {"rev": "{stage.rev}", "price": 140}},
  {"name": "after", "method": "GET", "route": "/read/trading/taji_sim/ticket"}
]
```

1. **`bars`** reads SPY's last daily bar, whose close is the draft's starting price and `spot`.
2. **`stage`** stages the limit at that close with `track: "mid"`: the kernel moves it to the quote's mid.
3. **`ticket`** reads the ticket until its `track` follows: `quote` is the live bid and ask, 141.27 and 141.29; `prices.entry`, the limit, moved from the last close, 142.62, to their mid, 141.28; `ticks` is SPY's ladder, 0.01 from $1; `track` is `{anchor: "mid", held: null}`, and `controls.track` shows the three chips, Mid `on`.
4. **`typed`** edits the price to 140, as typing does: tracking stops.
5. **`after`** reads the ticket again ([`after.json`](examples/trading-track/after.json)): `track` is `null`, every chip is off, and `prices.entry` stays 140 while the quote's mid is 141.28.

The ticket while it follows:

```json file="examples/trading-track/ticket.json"
{
  "account": "routed: taji_sim",
  "actor": null,
  "can_send": true,
  "class": "Equity",
  "controls": {
    "budget": "",
    "budgets": [
      {
        "label": "$200",
        "on": false,
        "value": "200"
      },
      {
        "label": "$450",
        "on": false,
        "value": "450"
      },
      {
        "label": "$900",
        "on": false,
        "value": "900"
      }
    ],
    "exits": {
      "disabled": false
    },
    "outside_rth": "extended",
    "session": [
      {
        "disabled": false,
        "label": "REGULAR",
        "on": true,
        "value": "regular"
      },
      {
        "disabled": false,
        "label": "EXTENDED",
        "on": false,
        "value": "extended"
      },
      {
        "disabled": false,
        "label": "24H",
        "on": false,
        "value": "24h"
      }
    ],
    "tif": [
      {
        "disabled": false,
        "label": "DAY",
        "on": true,
        "value": "DAY"
      },
      {
        "disabled": false,
        "label": "GTC",
        "on": false,
        "value": "GTC"
      },
      {
        "disabled": true,
        "label": "IOC",
        "on": false,
        "value": "IOC"
      }
    ],
    "track": [
      {
        "disabled": false,
        "label": "Bid",
        "on": false,
        "value": "bid"
      },
      {
        "disabled": false,
        "label": "Mid",
        "on": true,
        "value": "mid"
      },
      {
        "disabled": false,
        "label": "Ask",
        "on": false,
        "value": "ask"
      }
    ]
  },
  "discard": "Discard",
  "disposition": {
    "chip": "ADVISORY · CLEAR",
    "note": "10 shares, nothing refuses it",
    "tone": "ok"
  },
  "drops": null,
  "gate": [
    [
      "symbol",
      "SPY",
      ""
    ],
    [
      "side",
      "BUY",
      ""
    ],
    [
      "quantity",
      "10 shares",
      ""
    ],
    [
      "type",
      "LIMIT",
      ""
    ],
    [
      "price",
      "141.28",
      ""
    ],
    [
      "stops",
      "none",
      ""
    ],
    [
      "time in force",
      "DAY",
      ""
    ],
    [
      "session",
      "regular",
      "trade.ticket.session.face"
    ],
    [
      "account",
      "taji_sim",
      ""
    ],
    [
      "notional",
      "$1,412.80",
      ""
    ],
    [
      "source",
      "Human",
      ""
    ]
  ],
  "header": "SPY · BUY · LIMIT 141.28",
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
  "kind": {
    "Order": {
      "entry": {
        "Limit": "141.28"
      },
      "instrument": {
        "Equity": {
          "symbol": "SPY"
        }
      },
      "qty": "10",
      "side": "Buy",
      "tif": "Day"
    }
  },
  "legs": "none — naked entry",
  "limit_against": null,
  "notice": null,
  "order_type": "limit",
  "price_against": "Ask − 1",
  "prices": {
    "defaults": {
      "stop": "141.03",
      "stop_by": {
        "balance_pct": null,
        "pct": "0.18",
        "ticks": "25",
        "usd": "2.50"
      },
      "take": "142.03",
      "take_by": {
        "balance_pct": null,
        "pct": "0.53",
        "ticks": "75",
        "usd": "7.50"
      }
    },
    "entry": "141.28",
    "funds_pct": null,
    "next_pair_qty": "10",
    "pairs": []
  },
  "quote": {
    "ask": "141.29",
    "bid": "141.27",
    "mid": "141.28",
    "ts": "2026-12-04T15:30:00Z"
  },
  "rev": "01a241ad-34c0-7053-986f-9c8e00000001",
  "route": {
    "account": "taji_sim",
    "alias": "sim",
    "fee": "0",
    "live": false,
    "rows": [
      {
        "account": "taji_sim",
        "alias": "sim",
        "cost": {
          "all_in": "0.00",
          "basis": "fees $0.00; no stop, no exit slippage",
          "fees": "0.00",
          "fill_rate": null,
          "fills": 0,
          "limits": 0,
          "paper": true,
          "slippage": null
        },
        "fee": "0",
        "reason": null,
        "verdict": "chosen"
      }
    ],
    "rule": "named",
    "why": "account named: taji_sim"
  },
  "send": "Send — 10 shares SPY LIMIT",
  "spread": "0.02",
  "staged": true,
  "stats": [
    {
      "basis": "the clip, 100 shares — set a risk budget and a stop to size by risk",
      "label": "Quantity",
      "value": "10"
    },
    {
      "basis": "10 shares × 141.28 × $1 per point",
      "label": "Cost",
      "value": "$1,412.80"
    },
    {
      "basis": "$0.01 = 0.01 pt × $1",
      "label": "Tick",
      "value": "$0.01"
    },
    {
      "basis": "10 × 141.28",
      "label": "Notional",
      "value": "$1,412.80"
    }
  ],
  "ticks": [
    {
      "from": "0",
      "increment": "0.0001"
    },
    {
      "from": "1",
      "increment": "0.01"
    }
  ],
  "track": {
    "anchor": "mid",
    "held": null
  },
  "trail": null
}
```

*Captured 2026-12-04 on a headless kernel reading a made-up quote for SPY.*

## Place an order on a live account

1. Pick a live account in the book chip: the window's stage turns Live.
2. Place as above. The ticket sends the order with `live: true`, and the kernel refuses an order whose `live` does not match its account's side of the line.

## Where your stops rest

A stop you send rests at the venue. Taji holds a stop itself, only while Taji runs, in two cases:

- A spread's stop and take, and a bracket's pair the venue does not rest on the entry. The ticket asks before it sends them (`held: true`).
- A plan leg the venue does not rest, which needs `held: true` to arm; the chart tags it "Taji holds".

## Cancel an order

- Chart: the order line's ✕ or its Cancel order cancels at once.
- Book pane: the order's row, Cancel order, which asks to confirm.
- Ladder: an order's ✕, or Cancel all; both ask unless One-click trading is on.

## Read how an order ended

An ended order's Status is the venue's word: Filled, Cancelled, Expired or Rejected, and the Filled column says how much executed. An order the venue ended with part filled by neither word reads Partially filled. A filled order whose fills the venue busts (cancels after the fact) is filled no longer: with part left it reads Partially filled, with none Cancelled, and the notice says it was busted.

## Resume trading after a halt

Taji halts trading when it can no longer be sure of your orders: the disk is full, its own record of them does not answer, or a part of Taji that trades has stopped. Until you resume, on every account and after a restart too, it sends no order of yours, your agent's or a strategy's, and no exit it holds itself. You can still cancel, and a stop that rests at the venue still works there.

1. Read why on the account's card or in the ticket: `Trading is halted:` and the reason. Fix the cause, such as a full disk.
2. Check your positions and open orders at your brokerage.
3. Click **Resume trading…**, then **Resume trading**. Taji first tests that it can record an order again. If it cannot, trading stays halted and the dialog says why; where a part of Taji has stopped, quit Taji, open it again and resume.

Only you can resume, in Taji's window; your agent cannot.

## Decide what your agent's orders do

Your own click in Taji's window is never held. An order sent by your agent, or by a script with the wire token, waits for your approval while its account's Agent approvals is on (by default on a live account, off on paper accounts and `taji_sim`), and always when it names no account. So, while approvals are on, does your agent's cancel or disarm that strips an exit over shares you hold. Your agent's reprice or cancel of an order Taji did not place always waits.

1. Open Connections, then click the venue's row. Its accounts table has an Agent approvals switch per account and, on a live account, an Auto-route switch (off by default: an order with no account never routes to that account).
2. Turn Agent approvals off, and confirm, to send its orders at once. Only Taji's own window turns them off. While the vault is locked, every venue account reads on.

```mermaid
sequenceDiagram
  participant A as Your agent
  participant K as Kernel
  participant W as You, in the window
  participant B as Brokerage
  A->>K: place an order, every term stated
  K-->>A: 202, held for approval
  K->>W: the approval card
  W->>K: Place order
  K->>B: that order, after the kernel's checks
  B-->>K: accepted, then fills
```

Read it from the top. Your agent's order states every term itself, so several agents and you can order on one account at once. The kernel parks it while the account's approvals are on and shows you the card; Place order sends that order to the account's venue with the agent as its sender, and Decline sends nothing. With approvals off, it goes on to the venue at once.

The ticket stays yours. Your agent puts an order there only when you ask it to, for you to change and send, and it cannot replace, clear or send one you staged.

`taji_sim` has no page in Connections, so the window has no switch for it yet: you turn its approvals on with your own token over the wire, as [Have your agent place a `taji_sim` order](../cookbook/agent-sim-order.md) does, and they then stay on.

The capture below turns `taji_sim`'s approvals on, stages an order of your own in the ticket, then places another with the wire token, as your agent would. `calls.json` lists the wire requests in order; `{bars.[-1].close}` stands for a value from an earlier answer:

```json file="examples/trading/calls.json" title="calls.json"
[
  {"name": "accounts", "method": "GET", "route": "/read/link/accounts"},
  {"name": "approvals_on", "method": "POST", "route": "/verb/link/accounts/taji_sim/approvals", "body": {"on": true}},
  {"name": "bars", "method": "GET", "route": "/get/bars?symbols=equity:SPY&timeframe=D&limit=1"},
  {"name": "stage", "method": "POST", "route": "/verb/trading/taji_sim/draft/stage", "body": {"symbol": "equity:SPY", "side": "buy", "qty": 5, "order_type": "limit", "price": 130, "spot": "{bars.[-1].close}"}},
  {"name": "place", "method": "POST", "route": "/verb/trading/taji_sim/draft/place", "body": {"draft": {"symbol": "equity:SPY", "side": "buy", "qty": 10, "order_type": "limit", "price": 140, "spot": "{bars.[-1].close}"}, "intent_id": "01a241ad-34c0-7000-8000-000000000001"}, "shot": true}
]
```

![Chart 1 of SPY with your staged buy limit at 130 and its Buy chip, the ticket open on it at the right, and over them the approval card for the agent's 10 shares at 140, with Decline and Place order; that order's own line reads Awaiting approval behind the card](examples/trading/shot.png)

1. **`accounts`** is `GET /read/link/accounts`, every account row on this device. On a fresh Taji, `taji_sim` is the one row: `live` false, `approvals` false.
2. **`approvals_on`** is `POST /verb/link/accounts/taji_sim/approvals` with `{on: true}`. Your agent's token is refused it (403 `scope`).
3. **`bars`** reads SPY's last daily bar, whose close is each order's `spot`.
4. **`stage`** puts your 5-share buy limit at 130 in the ticket; nothing is sent.
5. **`place`** states a 10-share buy limit at 140 as `draft`. With approvals on, the kernel sends nothing: it parks the order and answers 202, and the ticket still holds yours. `intent_id` is an id the sender makes, a UUIDv7: the same order sent again under it is still one card and one order.

The accounts read:

```json file="examples/trading/accounts.json"
[
  {
    "alias": "sim",
    "allocated_usd": "0",
    "approvals": false,
    "approved": true,
    "arm": "sim",
    "bound": true,
    "brokerage": "sim",
    "classes": [
      "equity",
      "option",
      "future",
      "crypto"
    ],
    "id": "taji_sim",
    "kind": "",
    "linked_at": "2026-12-04T15:30:00Z",
    "live": false,
    "reason": null,
    "record": "",
    "settling": false,
    "state": "bound",
    "strategies": [],
    "tail": ""
  }
]
```

The answer to the place, 202:

```json file="examples/trading/place.json"
{
  "approval": "01a241ad-34c0-7b9e-8ddf-2d0500000001",
  "expires_at": 1796401800,
  "window": false,
  "summary": "SPY · BUY · LIMIT 140.00 · 10 shares · DAY on taji_sim"
}
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

The held order is the card in the picture. It sits at the canvas's top centre, or under the conversation's head while the conversation shows. Its title is the act, here Place order, and under it one sentence of what is at stake: the order and its account, what it does to your position in shares, its cost, its share of the account's buying power, its stop and the risk to it, or `no stop`, and unlimited risk where calls are sold past what covers them. An order that follows the quote says so, and its cost and risk are as they stood. Then come a live account's name and brokerage, a row for each of those figures and for each term a plain day limit does not have, Taji's estimate of the fill when it parked the order, your agent's reason where it gave one, why it waits, a line for each Desk custom the agent read before asking with its study badge and for each plugin written on this machine whose product it read with its version and the hosts it reaches, and the minutes left.

The card's button says its act: Place order sends the order the card shows, as your agent's; Decline sends nothing; **Edit in ticket** (⌘E) puts the order in your ticket, where it is yours to change and send, and the agent is told it was declined. It is off while the ticket holds a draft. An order declined, expired or refused says so in a notice, which offers **Open in ticket** where the ticket could take it. A live account's card carries Live. An act that keeps trading with real money on its own, such as arming a strategy on a live account, carries LIVE and takes a second press. With several acts waiting, one card is open and each other is a single line; press a line to open its card. While an order waits, its chart draws it faded at its prices, each pill reading Awaiting approval, with nothing to drag or cancel. A card waits an hour, or until its order's session ends where that is sooner; then it sends nothing, and a restart drops it. The order is judged again as it goes: if it no longer reduces your position as the card said, sells a call nothing covers now where the card did not say so, or the market has passed its stop or a market entry's take, nothing is sent and a notice says why. An account holds 20 waiting; the next is refused.

[Orders](../architecture/orders.md#when-does-an-order-wait-for-your-approval) says why the path is built this way; [Connect your agent](agent.md#bound-your-agent), what else your agent waits for.

## See your positions as groups

A group is 2 to 4 held equity or option legs of one underlying held together, such as a short iron condor. Its preset names it (`short_iron_condor`); it has its own figures. Your agent reads your groups and edits them (create, update, split, merge); an edit places no order. The window has no groups view yet.

TradeStation keeps its groups, so an edit shows in TradeStation's own platform too. On every other venue Taji keeps them on your machine.

## If it fails

- **409 `live_intent` or `not_live`.** The order and the account disagree about live. Pick the account in the matching stage.
- **409 `not_by_hand`, "Quit Taji and open it again".** The order came from a page other than Taji's own window, and such a page cannot send what its account holds for approval. Quit Taji, open it again and send it from the window.
- **"… nothing was sent", after you press Place order, or Allow in the chat.** The market is past a price the order waits at or exits at, or what a close or a reverse acts on is no longer what its card showed. Press **Open in ticket** on the notice to change it and send it yourself, or ask your agent for a new one.
- **"The ticket holds a draft; send or clear it first", on Edit in ticket.** Your ticket holds one order. Send or clear the draft, then press it again.
- **429 `approvals_full`.** Twenty of the agent's acts already wait on that account. Approve or decline one to make room.
- **400 `bad_ask`, "track is a limit's or a spread's".** `track` came beside a stop, a market or another type, which has no price to follow. Stage a limit.
- **"Not sent: no ask" (or bid).** ⇧B and ⇧S need a quote on their side. Open the ticket with ⇧T and send a limit instead.

## Next

- [Have your agent place a `taji_sim` order](../cookbook/agent-sim-order.md): an agent's order, parked for your approval.
- [Connect your agent](agent.md): what your agent may do without you, and what waits.
- [Orders](../architecture/orders.md): how the kernel sends, journals and fills an order.
