# 0008. A live order waits for your approval in the window.

Accepted 2026-11-16.

## Context

Your agent places orders through the `order` tool, and an order on a live account moves real money. Taji trusts you; it does not trust the agent ([the trust model](../architecture/security.md)).

## Decision

- Each account has an `approvals` setting: on for a live account, off for paper and sim until you set it.
- While it is on, every send but one made by hand in Taji's window answers 202 with an approval and parks until the window approves it or either side declines.
- Your click in the window is the consent. Approving, and turning approvals off, are by hand alone; the agent can withdraw a waiting order, and never approve one or change the setting.
- An order is previewed before it parks, so a refused order parks nothing.
- The agent's cancel, cancel-all or plan disarm waits too where it withdraws a protective exit: a plan's leg, or an order whose fill would reduce the position (an entry carrying exits once any of it filled). Its card names each exit and the shares it leaves bare. Any other cancel, and every cancel by any other hand, is sent at once.

## Alternatives

- Let the agent approve its own orders: the agent is not trusted.
- Hold your own orders in the window too: your click there is already the consent.
- Never hold a cancel: an agent steered by text it read could strip every stop on a live account with no card.
- Hold every agent cancel: the agent would lose the emergency pull of an entry it should take back.

## Consequences

- An agent's live order needs you at the window.
- Turning approvals off on an account is your call, made by hand.

## Held by

`every_trading_row_is_gated_unless_named` and `the_agent_reaches_no_human_verb` in `engine/crates/taji/src/wire/routes.rs`; `only_a_by_hand_token_approves` and `an_agents_withdrawal_of_a_protective_exit_waits_for_approval` in `engine/crates/taji/src/wire/tests.rs`. The order path: [orders](../architecture/orders.md).
