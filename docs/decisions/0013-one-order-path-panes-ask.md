# 0013. Every order takes one path through the kernel, and a pane only asks.

Accepted 2026-12-15.

## Context

An order moves money. Taji has several callers that can ask for one (your hand in the window, your agent, a script, an exit Taji holds) and several kinds of code that must never send one on their own (a process plugin, an installed pane, a pane your agent writes). If each caller had its own way to a broker, each would need its own checks, its own journal and its own approval rule, and one missed copy would be an order nobody recorded.

A pane is also where a trading tool is built: an options scanner with one-click spreads, an order-flow scalper, a risk cockpit. Such a pane needs to put an order in front of you, and a grant read once at install cannot stand in for your approval of each order.

## Decision

- Every order enters at a wire verb under `trading/`, or at the trading root as an exit Taji holds, and from there reaches a venue only through the account's stadium actor: halt check, replay guard, risk gate, journal, venue adapter.
- The intent is journaled before the venue hears of it, and fills are booked only by the reconciler's read of the venue.
- Only `taji-trading` depends on the execution core, and no other crate holds a broker handle or a credential.
- A venue is a compiled-in plugin seated at boot. A process plugin cannot be one, is granted no account read, and its proxy refuses every compiled-in venue's host.
- A pane holds no token. Under `[ui] trades` in its manifest, shown at install and on its card, its frame may stage, edit, clear and place a draft in Taji's ticket, only while it has focus, and read every account; no other trading verb passes its floor.
- The window sends each frame verb with `x-taji-pane: <plugin id>`, taken from the grant and never from the frame. The kernel accepts the header on the window's token alone and for a seated plugin with a pane. A request that carries it is never by hand, so a pane cannot approve, cannot arm or resume a strategy, and cannot call any `strategies/` verb.
- A pane's place always parks for your approval, whatever the account's approvals setting and whether the account is paper, sim or live. One place per plugin waits at a time. The card and the agent's approval list name the pane, and the order is sent as yours only when you approve it in Taji's window.
- A pane's staged draft is drawn as your agent's proposal is, labelled with the pane, and you send it in Taji's own ticket.

## Alternatives

- Let a venue plugin take orders on a route of its own: its orders would skip approvals, the journal and the reconciler.
- Let a process plugin place through a granted verb: untrusted code would hold an order path, and a grant read once at install would stand in for your approval of each order.
- Let a pane place through `orders/<class>/place`: its order would have no draft in the ticket for you to see and edit, and nothing to bind your approval to what was shown.
- Park a pane's place only where approvals are on: a paper account's setting would let a pane send without you, and a pane's order is never one you asked for by hand.
- Let a pane approve its own order, or arm a strategy: a pane is code from a package or from your agent, and your click is the only consent that code cannot forge.
- Let a pane cancel the orders it placed: the order does not say which pane placed it, and a kernel map of that would be forgotten at a restart.
- Journal after the venue answers: a crash between the two leaves an order at the broker that Taji never recorded.

## Consequences

- A new way to trade is a new caller of the same verbs, never a new path, so approvals ([0008](0008-live-orders-wait-for-approval.md)), the journal and reconciliation cover it without new code.
- A pane's order needs you at the window, even on a paper account. You cancel and flatten in Taji's book and ladder, not from a pane.
- An approved pane order lifts no approvals hold on the account's strategy rows. A plugin that trades on its own takes the strategy door and its explicit opt-in.
- A pane can draw any order form, which can only stage or ask.
- A process plugin that signs in to a broker Taji does not know can still send that broker an order with your key, by a `[sign_in] posts` prefix or a relayed websocket; the consent line says so, and [Security](../architecture/security.md#what-does-taji-not-protect-yet) lists it as open.
- A plugin under `TAJI_PLUGINS` may reach a loopback listener through its proxy, outside this path; an IB Gateway's ports are refused to it.

## Held by

`taji_trading_is_the_only_crate_on_the_execution_core` and `no_other_taji_crate_holds_a_broker_handle` in `engine/crates/taji-trading/tests/dependency_audit.rs`; `every_trading_row_is_gated_unless_named` in `engine/crates/taji/src/wire/routes.rs`; `happy_path_commits_intent_before_wire_and_fills` and `resubmitting_same_intent_id_does_not_place_a_second_order` in `substrate/stadium/tests/actor_e2e.rs`; `a_venue_arm_is_still_refused_by_seat` and `a_process_plugin_is_granted_only_data_products` in `engine/crates/taji/src/plugin.rs`; `a_venue_host_in_sign_in_or_net_hosts_is_claim` in `engine/crates/taji/src/install.rs`; `the_pane_header_on_the_agent_token_is_403_scope`, `a_pane_header_on_approve_is_403_hand`, `a_pane_header_on_a_trading_verb_but_the_draft_four_is_403_scope`, `a_pane_without_trades_is_403_scope`, `a_pane_header_on_an_strategy_verb_is_403_scope`, `a_panes_place_parks_with_approvals_on`, `a_panes_place_parks_with_approvals_off`, `a_panes_second_place_while_one_waits_is_429`, `a_panes_place_from_a_plain_page_is_409_not_by_hand` and `an_approved_panes_place_is_sent_as_human` in `engine/crates/taji/src/wire/tests.rs`; `packages/plugin/frame/host.test.ts` and `packages/plugin/frame/floor.test.ts`, where the four draft verbs pass only with `trades` and focus, every forwarded verb carries the grant's id, and cancel, close, reverse, `orders/<class>/place`, `approvals/` and `strategies/` are refused. The order path: [orders](../architecture/orders.md).
