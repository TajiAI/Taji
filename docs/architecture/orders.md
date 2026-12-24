# Orders

Every order takes one path to a broker: the wire, the trading root, the account's stadium actor, the venue adapter. Your order, your agent's and an exit Taji holds differ only in the source stamped on the intent; each passes the same checks, is journaled before it leaves, and is reconciled against the venue by the same pass. This page explains that path and why it is built that way. To place and cancel orders, see [Trade](../guide/trading.md); every route named here is a row of the `//!` header of `engine/crates/taji/src/wire/mod.rs`.

## Where does an order go before it reaches a broker?

```mermaid
sequenceDiagram
  participant C as Window or agent
  participant W as Wire
  participant P as Approvals
  participant X as Exits
  participant R as Trading root
  participant G as Stadium actor
  participant J as Journal
  participant A as Venue adapter
  participant V as Venue
  C->>W: draft/place or orders/class/place
  opt approvals on, not sent by hand
    W->>P: park the order as built, answer 202
    P-->>W: that order, approved in the window
  end
  W->>R: place as Human or Agent
  R->>R: judge its own terms again
  X->>R: place as Exit, a held level reached
  R->>G: submit
  G->>G: halt check, replay guard, risk gate
  G->>J: IntentReceived
  G->>G: halt check again
  G->>A: place_order, holding the login's write slot
  A->>V: the venue's API
  V-->>A: answer
  G->>J: OrderAcked, or the rejection
  R->>A: refresh pass: list orders and positions
  R->>J: fills booked
```

Read it from the top. A client sends a place over the wire. A `draft/place` names your ticket's draft by its `rev`, or states an order of its own as `draft`; either way the kernel builds the order once. If the account's approvals are on and the call was not made by hand in Taji's window, that order parks until you approve it. The trading root judges the order once more against the position and the market, then hands the intent to the account's stadium actor, which checks it, writes it to the journal, checks for a halt once more, and only then calls the venue. Fills are not read from that answer: a later refresh pass lists the venue's orders and positions and books what it finds. A level Taji holds itself enters at the trading root, as an exit, and from there takes the same path.

## Who can send an order, and as whom?

Each wire request carries a token, and the token decides both whether a trading verb is admitted and what source the order is stamped with (`ORDER` in `engine/crates/taji/src/wire/routes.rs`):

| Token | Held by | Trading verbs | Stamped as |
|---|---|---|---|
| `local` | Taji's main process, `taji link`, your scripts | admitted | `Human` |
| `page` | the window's page, and Taji's own window by hand | admitted | `Human` |
| `agent` | the MCP bridge your agent runs | admitted, but for the two raw places (`trading/orders/<class>/place`, `trading/<acct>/account/market`), refused `scope` | `Agent` |
| `sheet` | the key sheet | refused `scope` | none |

A pane a plugin draws holds no token, and its frame refuses every order verb with `scope` before the wire hears it (`packages/plugin/frame/host.test.ts`), but for the four draft verbs under `[ui] trades` (`trading/<acct>/draft/{stage,edit,clear,place}`), whose place always waits for your approval. A process plugin cannot be a venue: venues are compiled in.

An account has one staged draft, its ticket, and the ticket is yours. Your agent's order is its own and says all of itself: `draft/place` with every term as `draft`, for which the kernel neither reads nor writes the ticket, so several agents and you can order on one account at once. A term left to Taji's choice (no `order_type`, a size as a percent, an exit as a distance) and one the order's type does not take are each refused `400 bad_ask` by name, before anything parks. Only `tif` and `session` may be left out: the class's default, and regular hours whatever the clock says. Your agent stages in the ticket only when you ask it to, and its `stage` or `clear` over a draft you or a pane staged, or its place of one, is refused `409 draft_occupied`. It may edit such a draft, short of flipping its side; the draft stays yours, and a press on the terms you saw before the edit is `409 stale_draft`.

An agent's draft and order carry the `taji-agent` source (`AgentOrder` in `engine/crates/taji-trading/src/commands.rs`). They pass the same checks as yours, and the journal row says the agent sent them. The manual order and the approved proposal are exercised end to end on the sim in `engine/crates/taji-open/tests/trading_vs_code.rs`.

## When does an order wait for your approval?

While an account's approvals are on, a call that can send an order and was not made by hand in Taji's window parks and answers 202 with an approval id. It is sent only when you press the card's act (**Place order**) in the window; you or the agent can decline it, and either sends nothing ([0008](../decisions/0008-live-orders-wait-for-approval.md)). Your click is the consent, so approving is by hand alone: no script, page token or agent can approve.

You can also take the order as your own: **Edit in ticket**, by hand alone too, seats what the card shows in your ticket, which must be empty, and ends the approval as a decline would. An order declined, expired or refused can be taken the same way (`Approvals::edit` in `engine/crates/taji/src/wire/approvals.rs`, `editable` on its row); the order is in the ticket or on its card, never both.

Approvals default on for a live account and off for paper and sim accounts. Your setting replaces the default (`approvals_on` in `engine/crates/taji-trading/src/accounts.rs`). Your agent cannot change it, and only a hand in the window can turn approvals off. A venue row reads approvals on, whatever you set, while its record cannot be verified: the vault is locked, or the file was edited and its MAC does not match. The sim row, which moves no money, reads as written.

What parks, while approvals are on:

| Call | Parks for |
|---|---|
| Every trading verb that can send an order (`draft/place`, `orders/<class>/place`, `plans/arm`, `account/market`, a close, a reprice, …) | any token but the by-hand one |
| `draft/{stage,edit,clear}`, `plans/draft`, `orders/<class>/{route,preview}` | nobody: they send nothing |
| A cancel, cancel-all or plan disarm that withdraws a protective exit | the agent alone |
| Any other cancel, cancel-all or disarm | nobody |

Two calls park whatever the account's setting. Approving a live account for routing (`link/accounts/<handle>/approve`) parks for any token but the by-hand one. An agent's reprice or cancel of an order Taji did not place, or a cancel-all, close or reverse that would cancel one, parks for the agent alone.

Nothing parks that approval could not make succeed. A body that does not parse, an order id nobody holds, a plan that does not exist, or a `draft/place` whose `rev` names no staged draft, whose own terms do not hold or that says `live: true` on an account that is not is refused at once. An `orders/<class>/place` is routed and previewed first, so a refused order parks nothing. Where a call would park from a plain page or the sheet, which cannot approve, it is refused `409 not_by_hand` instead.

What is approved is what is sent. The approval of an order of its own terms holds that order as it was built, and approving sends it, whatever the ticket holds by then. The approval of a staged draft holds the draft's `rev`: change the ticket and approving is `409 stale_draft`. A draft that follows the quote keeps following it, and its card says so. A card (`of_order` in `engine/crates/taji/src/trading/stakes.rs`) says every term the order has beyond a plain day limit's, the account and its side of the line, what the order does to the position with what is already working on its side, and calls sold past what covers them. The approval names who asks: the chat, the pane, or an outside agent by what it calls itself.

An approval lives in memory (`engine/crates/taji/src/wire/approvals.rs`) for an hour, or until the session its order is for ends where that is sooner: regular or extended hours, the auction it joins, a future's 17:00 ET. An order good past the day that waits for its price, or for a rule, has the hour. A close or a reverse ends as the market order it sends does. An unanswered one then expires, says what ended and sends nothing, and a restart drops every pending one. With approvals off, a chat in a mode that asks shows a card of its own, which ends at the same moment. Allowing it sends nothing where the card said the order reduces a position and it no longer does, showed no unlimited loss on a call sold that nothing covers now, or showed a close or a reverse of another net. A close whose position cannot be read in time goes all the same: it closes what is there. An account holds at most 20 pending; the next is refused `429 approvals_full`.

An order asked for again, by its `intent_id` or its staged draft's `rev`, is that one approval as it stands: the card still waiting, or the order it sent. An entry with exits that the venue refused stays in the ticket, so asking for its `rev` under a new `intent_id` asks again. The same `intent_id` with other terms is `422 intent_id_reused`, at every door that takes one. Once an order is declined, expired or refused, its `intent_id` is `409 state`, so a retry neither asks twice nor undoes a no, and a new one asks again. Turning approvals off changes none of this.

Approved, the held call is sent under the token that parked it, and its own checks run then: a draft's `rev`, a plan's `plan_rev`, `live`, funds. An approved order is also held to what its card said. It is refused where:

- Its card said it reduces the position and it would not now, or what the account holds is not known: `409 moved`. Taji's other orders still working on its side count. A stop does not, for it goes with the position, and one approved counts nothing beside it. Neither does an order placed outside Taji: a venue does not say of each whether it is a stop.
- Its card showed a call sold covered, and what the account holds no longer covers it, counting Taji's calls already working to be sold, or is not known: `409 moved`.

No card was shown of an order you send from your ticket, or an agent sends at once with approvals off, so neither is held to one. Whoever sends it and however, an order is refused where:

- The symbol's live stream is past the stop it waits at: `409 through_market`.
- It is a `draft/place` of its own terms and the market is past an exit's stop (only once bid and ask both are) or a market entry's take, off that stream, or a spread's net is past its exit's: `409 through_market`. A delayed quote, one undated or one over a minute old judges nothing, and neither does an order that waits for the open: the venue does.

A refusal is the approval's `result`, the caller's answer and one notice, all in the same words, and nothing is sent. Where the order was to replace one already cancelled by then, the words say that too.

## Which account does an order go to?

An order that names an account goes there, if that row trades the class. One that names none is routed by a stated rule (`engine/crates/taji-trading/src/route.rs`):

1. The live-intent rule: a live order goes only to a live row, a paper order only to a paper or sim row.
2. The `account` the order names, even a live row you have not approved for routing.
3. An order touching an existing order or position goes to the row that holds it.
4. Your preference for the class (`link.prefer.orders`).
5. Of the rows that can take the order, the lowest measured fee. A live row you have not approved for routing, or whose known buying power is under what the order spends, cannot take it. `taji_sim` is chosen only when nothing else can.
6. Otherwise the order is refused `no_route`, with one line per row saying why.

Under explicit routing (`link.prefer.routing: explicit`), a choice rules 4 and 5 would make is refused `account_required` instead, and you name the row. On the named row and the holder, the route also refuses what the venue would certainly refuse, read from the facts it serves: a price not above zero, a time in force it does not take, a quantity off its step, a price off its tick, a fraction where it trades whole shares.

The route is one pure function over what the client already reads, so the answer you get before you send is the answer the order takes. `POST /verb/trading/orders/<class>/route` asks it and sends nothing. On a keyless kernel, with only `taji_sim` bound, this asks where a one-share SPY limit buy would go:

```json file="examples/orders/calls.json" title="calls.json"
[
  {"name": "route", "method": "POST", "route": "/verb/trading/orders/equity/route", "body": {"kind": {"Order": {"instrument": {"Equity": {"symbol": "SPY"}}, "side": "Buy", "qty": "1", "entry": {"Limit": "500"}, "tif": "Day"}}}}
]
```

```json file="examples/orders/route.json"
{
  "account": "taji_sim",
  "alias": "sim",
  "live": false,
  "rule": "auto",
  "why": "taji_sim: the sim charges no fee",
  "fee": "0",
  "rows": [
    {
      "account": "taji_sim",
      "alias": "sim",
      "verdict": "chosen",
      "reason": null,
      "fee": "0",
      "cost": {
        "fees": "0.00",
        "slippage": null,
        "fills": 0,
        "fill_rate": null,
        "limits": 0,
        "all_in": "0.00",
        "paper": true,
        "basis": "fees $0.00; no stop, no exit slippage"
      }
    }
  ]
}
```

*Captured 2026-12-04 on a keyless headless kernel.*

- `rule` names the rule that decided: `named`, `owner`, `prefer`, `auto` (the fee rule) or `explicit`.
- `rows` holds every bound row in link order, each `chosen`, `passed` (it qualified and lost, `reason` says to what) or `skipped` (it cannot take the order, `reason` says why). With a brokerage linked, a live row you have not approved for routing reads `skipped`, `not approved`.
- `fee` is `"0"`: the sim charges nothing; it still ranks after every live row.

> [!IMPORTANT]
> Every verb that sends a new order takes `live`, default false, and it must match the account's side of the line. A live account refuses an order that did not say `live: true` with `409 live_intent`, and a paper or sim account refuses one that did with `409 not_live`. The check sits inside each operation (`live_intent` in `engine/crates/taji-trading/src/model.rs`), so no client routes around it.

## What checks an order before it leaves?

`substrate/stadium` is the execution core. One actor per account owns its whole money path and runs one command at a time (`substrate/stadium/src/actor.rs`); its acceptance tests are `substrate/stadium/tests/actor_e2e.rs`.

A strategy ([Strategies](../plugins/strategies.md)) reaches it through one door, `TradingRoot::door` in `engine/crates/taji-trading/src/strategy.rs`, over the row its caller armed. Before the actor hears of a send, the door refuses a place on an account whose side is not the row's (`side`), one that no decision of the row's journaled first names (`undecided`), and one whose class or order kind the row did not declare (`undeclared`); a reprice from a row armed without one (`undeclared`); a held row's cancel and reprice (`held`), since the actor checks no hold on a cancel; and a cancel of the source's own protected entry that filled (`protective`), whose exits stand at the venue. The door also holds and releases its row as the row's own source, and that release lifts no other holder's hold. A decision is journaled as a `SeatDecision` naming its intents, and the same id again answers its first stamp. `cancel_as` and `replace_as` refuse a seat, and a hold's cancels go through the seat's own. The door also serves the row's reads: its facts and owner feed, the venue's positions on the underlyings its row lists (from a pass begun within 10 s, else one pass every waiting sight shares), and bars where the row declares them, off the store and the live stream, never bought. Only a lane reaches the door (`engine/crates/taji/src/strategies/lane.rs`): a plugin's own process for its `process` rows, an armed child for its row, each keyed by the lane; no route does.

Before any venue call, in order:

1. **Halt.** A halt is global or on one source, and a global halt blocks every source (`substrate/stadium/src/halt.rs`). It is checked at admission and again just before dispatch, so a halt latched meanwhile withdraws every submit not yet sent. An id the account's journal already holds goes to the replay guard first, so a halted resubmit of an order that may be live answers that order and writes no refusal under its id. A halt never flattens anything. Every halt in force is written to `halt/HALTED` in the state dir, and a rebuilt root or a restarted Taji starts under every halt that file holds. The reconcile pass lifts a break's halt once it no longer sees the break. A halt that stops your own orders, global or on you as a source, you lift by hand in Taji's window (`POST /verb/trading/resume`, `HaltController::resume`), which sends back the reason you read, the account node's `halt_reason`. It lifts nothing where that reason is no longer the one in force, where the journal does not take a write and answer a read, or where a task that trading needs has stopped, since only a restart of Taji starts it again. You discharge any other halt by removing its record from `HALTED` while Taji is stopped, since a running Taji rewrites the file from the halts it holds. A write to `HALTED` that fails leaves it empty, and Taji starts under a global halt over a file it cannot read, its bytes moved aside.

   A hold is apart from those halts and stops one strategy (an `OrderSource::Seat`), never your order, your agent's or a flatten. A person, your agent, the source itself or the kernel holds it, and each lifts only its own hold by its release (`TradingRoot::hold_as_person`, `hold_as_agent`, `hold_as_kernel` and their `release_as_*` in `engine/crates/taji-trading/src/root.rs`; a source's own is that crate's). `POST /verb/strategies/<desk>/<id>/<name>/{halt,disarm}` hold a strategy as you or as your agent, and your `resume` releases both, never the source's own. A held source's new orders are refused at admission and again before dispatch, and its unfilled entries are cancelled, but the exits Taji holds for it still fire, as do an entry's exits once it filled; a halt on the source refuses those exits too. Holds are written to `halt/holds.json`, beside `HALTED`, and a rebuilt root or a restarted Taji starts under every hold that file holds. A hold lifted by none of its holders is discharged as a halt is, by removing it from `holds.json` while Taji is stopped. A `holds.json` Taji cannot read holds every source row in force as the kernel's, its bytes kept beside it. A hold that file held on a source with no row in force then is lost at the next hold or release, which rewrites the file from the holds Taji holds; its bytes stay only in `holds.json.unreadable.*`.
2. **Replay guard.** An intent id already in the journal places no second order. A client may mint the id itself (`intent_id`, a UUIDv7), so a retried place answers the first one's order. An id another account's journal holds, whether that account bound or not, is refused on this one before anything is written for it. A resubmit of an order this account journaled is answered here even under a halt or a hold, and writes no row, so an order that may be resting at the venue is answered as the order it is, never closed by a refusal.
3. **Risk gate.** `RiskGate::evaluate` in `substrate/stadium/src/gate.rs` prices only from the intent's own `ref_price`. Your order, your agent's and an exit are checked for shape and left to the venue: Taji puts no size or loss limit on them beyond their shape and the venue's own. The allow-list, rate, staleness, notional, position and expiry rules bind only an `OrderSource::Seat` intent, which the wire never sends.

   That source's `ref_price` is the kernel's, read from its account's own venue: `place_seat` (`engine/crates/taji-trading/src/commands.rs`) takes no price. A trailing entry is refused, since no price of now bounds where it triggers. It stamps a buy at the larger of the ask and the last and a sell at the larger of the bid and the last, raised to every price the order states and its chase's cap, dated by the book's own instant, else its last print's, floored to the second. On `taji_sim` the book is the hub's quotes the sim fills on; an open option spread is stamped at its maximum loss and a closing one at its own net. A book that is one-sided, crossed, halted, delayed, undated or from another provider prices nothing, nor does a venue that serves Taji no quotes, and an order nothing prices is refused before the actor sees it. A resubmit keeps the stamp its intent was journaled with.

   Each source's row lists the underlyings it trades on its own account, as position limits, and may carry an expiry at most 30 days out; a row on a live account also needs positive caps, hours and an expiry (`SeatGate::bounds` in `engine/crates/taji-trading/src/config.rs`), and for now is refused whatever it binds: a source trades paper and sim accounts alone (`gate_rows`). A source's own reprice of its entry or net is held to the price its order was stamped at, and one that widens what it risks to its row as a new order is: a killed, expired or rowless source widens nothing. Rows change on a running root (`TradingRoot::set_rows`), each actor swapping its gate after the commands queued before it and each source keeping its rate window; no file beside the root keeps them, and each build takes its rows from the kernel's strategies registry (`engine/crates/taji/src/strategies/`), whose rows the vault signs. A source whose row is removed, killed or expired, or that is held, has its unfilled entries cancelled there.
4. **Journal.** The intent is written as `IntentReceived` before the venue hears of it.
5. **Write slot.** Every place, cancel, replace and exercise holds its venue login's write slot for exactly one adapter call (`substrate/taji-brokerage/src/queue.rs`). Two accounts on one login share a slot; writes go in arrival order, and reads pass. The venue's ten seconds (`VENUE_CALL_WAIT`) count from a write's turn, and a write whose turn has not come in ten is refused as not sent.
6. **Rate budget.** The request is charged against its login's budgets (`admit`, same file). Nothing waits: a read over budget is refused, naming when it frees, and a write is charged into debt and refused only during a hold the venue imposed. Your agent's token has budgets of its own, 600 reads and 120 other requests a minute, charged by the same `admit` (`engine/crates/taji/src/wire/agents.rs`).

The journal is the book. Money events are an exhaustive set of rows (`EventKind` in `substrate/stadium/src/event.rs`), one JSON-lines file per account at `<state dir>/journal/<account>.jsonl`, written before the in-memory append commits and replayed at boot (`engine/crates/taji-trading/src/journal.rs`). A rejection is journaled with its reason. A torn last line, from a crash mid-write, is dropped. A bad line inside the file unbinds that account alone, since half a ledger is a wrong book. An intent two accounts' files both hold unbinds both, and every account sharing an intent with either, whether or not the other account's venue bound: an older build wrote a refused copy to the second account, and no line says which copy is the order. A refused write whose lines cannot be truncated away leaves that account taking no further row until a restart. A journal that will not answer latches a global halt before the command replies.

## What happens when the venue answers, or does not?

The actor replies on the venue's answer to its one request: `OrderAcked`, or the rejection, journaled. A refused place is never sent again. A submit that left and came back with neither, such as a timeout or a 5xx, reads `UNCONFIRMED` and is never placed again by Taji. The next refresh pass adopts it if the venue lists it; past 60 s with no venue row it ends `Rejected` on a venue whose listing carries every placed order (Alpaca, the sim), and `Unknown` on any other. Until then a new opening order on that instrument is refused, and a reduce-only close passes.

One cancel-and-place never places twice. Where a venue cannot replace an order in place, Taji cancels and places anew, and a cancel that lands with more filled than the place was sized from places nothing (`fallback_cancel` in `engine/crates/taji-trading/src/model.rs`).

## How does Taji know an order filled?

A refresh pass reads the venue, never the place's answer. One pass per account runs when the venue pushes an order or position change, when a write's answer or an adoption asks for one, and on a cadence: every minute while a push stream is up, every second while an order works with no stream, else on the account's cadence (`engine/crates/taji-trading/src/root.rs`). A pass lists the account's orders once; clients read its record with its `as_of`. An order placed as one venue group per tranche reads as the one order its acknowledgement named, though a venue such as TradeStation lists each group on its own (`regrouped` in `substrate/stadium/src/reconcile.rs`). A rate-limited listing ends the pass, sets `paused_until`, and reads again only after the release.

The reconciler is the only reader of a venue's orders, positions and money. A pass compares the journal's fold with the venue's listing; a lifecycle the venue contradicts is irreconcilable and halts (`substrate/stadium/tests/reconcile_golden.rs`). A pass never adopts an order or position the journal did not make: a venue-held position or a break enters the book only when you adopt it (`breaks/<id>/adopt`) or close that position, which adopts it first.

A fill the venue lowers is booked, never halted on. Every pass reads the venue's whole order listing, so a filled order nothing else keeps open is still checked. Where a venue states each leg's cumulative filled quantity (`LegState::filled`), a pass books what the journal holds above it as `FillCorrected` rows that keep the booked price (`unlisted_busts` in `substrate/stadium/src/halt.rs`). A fill stated with no price yet is credited in flight, not booked, until a pass reads its price.

| Venue | States a leg's cumulative fill |
|---|---|
| Alpaca, TradeStation, Robinhood equities and crypto | yes |
| IBKR, Schwab and Robinhood options | one-leg orders yes, multi-leg no |
| Tradovate | no |

An order the venue no longer lists at all corrects nothing, because listings are windows: Alpaca reads at most 50 pages of 500 orders, Schwab a year, IBKR its open and completed orders with one to seven days of executions. A leg that states no cumulative reserves the pass when the venue stops listing a booked execution, and the next boot halts the account.

## Which exits does Taji hold itself?

Some exits no venue will hold, such as a stop on another symbol or a pair the account's venue does not seat. `Exits` works every one of them, for any account or owner, on one live stream per symbol, whether a chart is open or not (`engine/crates/taji-trading/src/exits.rs`). When a print or quote reaches a level, it sends the account's stadium a market exit as `Exit(owner)`, sized at the trip so it never closes more than the position Taji can see. From there the exit takes the order path above.

Holding is opt-in: a plan arm or a draft place that leaves legs for Taji is refused `409 held_exits` unless it says `held: true`, and one with no live feed to judge a leg is refused `409 no_feed`. Held levels survive a relaunch in `<state dir>/exits.json`, but they trip only while Taji runs on a live feed. A level crossed while Taji was closed is never fired: it is suspended, and the window says why. Quitting while exits are held is refused unless you confirm it, and your agent cannot confirm it.

An order whose `activate` price rule the venue does not take is held the same way, and is placed once its rule passes.

## What can trade beside a close?

Nothing that would leave an order behind it. From the moment a close, a reverse or a flatten starts on a symbol, nothing Taji holds there fires, and every other order passes one check before it reaches the venue (`engine/crates/taji-trading/src/clearance.rs`): `place_phased`, the one path to a venue, takes a `Clearance`, and none is given for an order the close would cross. That covers a new order on the closing side, and on either side whatever would stand in for an order the close withdraws: a reprice's replacement, a plan's orders, a bracket, the stop a rule places. Each is refused `a close of <symbol> is in flight; nothing sent`. The check runs before the old order is cancelled, so a refused reprice leaves it where it was.

It holds in the other direction too. A close first waits for every order on its symbol that was cleared before it, and refuses after 40 s with one still unanswered. Then it withdraws the working orders at the venue and the orders Taji holds for an `activate` rule, and sends the net that is left at market. If the close does not flatten the position, it puts back what it withdrew. One order stays suspended: a held order larger than the shares a partly filled close left, since it would open a position.

`expires_ms` on a close or a reverse is judged when it arrives and again after those waits. Past it, the close is refused `409 expired`, but only while it has cancelled and sent nothing: a close that has withdrawn a stop goes through, because half a close is worse than a late one.

## How does `taji_sim` fill an order?

`taji_sim` is the account every launch has, with nothing linked and no key: `SimBroker`, an `ExecutionOps` with an injected clock and prices from the hub's bars, quotes and prints. It takes the same path as any venue, so an order on it exercises the real gates and journal.

| Order | Fills |
|---|---|
| Equity or crypto market | at the side of a usable quote standing when it arrives, a buy at the ask and a sell at the bid, else the newest print after it |
| Futures market | at the intent's `ref_price`, never off a bar: the chart's price while it is at most 5 s old, else the quote read then, else a fill as fresh; refused outside the contract's Globex session, as its close is |
| Resting equity | whole, off its quote stream, delayed or not; refused where none streams |
| Resting option spread | once its legs' net mid reaches its net; refused where their quotes carry no time, as Yahoo's do not |
| Any other resting order | whole, off bars, a future's off the minute still forming as well |
| Single-leg option market | refused: the sim prices no option itself |

Resting orders fill by one rule, `taji_brokerage::fill::judge`, the backtest's. An option whose contract has no bars never fills. An equity fill's `why` names its price's source and instant, and a resting fill lands on the next refresh pass, which each live quote, print and bar wakes. Each class's rules are in the `//!` header of `substrate/stadium/src/sim.rs`.

## What does a venue plug in?

A venue is a compiled-in plugin: its crate registers a `VenueArm` with `Build::venue` (`engine/crates/taji-plugin/src/vendor/venue.rs`; `plugins/alpaca/src/lib.rs` is one). The arm binds an account row and its login to a `BoundArm`: an `ExecutionOps` (`substrate/taji-brokerage/src/traits/execution_ops.rs`), the venue's reads, and optionally a push channel whose events wake a refresh pass and carry nothing else. Its `VenueFacts` declare once, never probed, what it trades: classes, order shapes, protective orders, fees, and the record each environment's credential lives in. Clients see those facts as platform fields, never the venue's own shapes ([0004](../decisions/0004-capabilities-through-the-hub.md)).

Nothing above the trading root holds a broker handle or a credential: the kernel binds an arm only below it, and `engine/crates/taji-trading/tests/dependency_audit.rs` holds that ([0005](../decisions/0005-no-key-reaches-a-client.md)).

## What does a placed order not do?

- A staged draft with no session chosen goes in the session its card showed, or, sent by hand, in the clock's as you press: a limit shown regular-hours at 15:59 goes extended-hours at 16:00:01. A limit staged off-hours with exits goes in the regular session instead, its bracket waiting for the open.
- Held exits work only while Taji runs.
- No real venue runs in the default tests: each adapter's suite runs against a mock unless you run its live suite with your own key, on a paper, sim or demo account. No suite runs on a live-money account.
- No route sends a strategy's order: the wire sends no `OrderSource::Seat` intent. The routes under `/verb/strategies/<desk>/<id>/<name>/` arm, halt, resume and disarm a row. A lane reaches the strategy door for its own rows alone and holds or releases them only as their source; no lane sets rows. Those functions are exercised by the tests of `substrate/stadium`, `engine/crates/taji-trading` and `engine/crates/taji/src/strategies`, on `taji_sim`.

## See also

- [Trade](../guide/trading.md): placing, cancelling and setting Agent approvals.
- [Have your agent place a `taji_sim` order](../cookbook/agent-sim-order.md): an agent's place parked for your approval, call by call.
- [Security](security.md): the tokens and the trust model behind them.
- [0008. A live order waits for your approval](../decisions/0008-live-orders-wait-for-approval.md).
- [Wire](../reference/wire.md): the routes and their refusals.
- [Strategies](../plugins/strategies.md): what a plugin proposes, what you arm, and the door its sends take.
