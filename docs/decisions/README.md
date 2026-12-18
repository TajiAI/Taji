# Decisions

An architecture decision record (ADR) states one rule Taji keeps and why. An ADR that exists is in force: it has no status field. Read the ADR before you change the rule; a changed rule is a new ADR. [Constraints](../architecture/constraints.md) lists the architectural rules in one place, each with its mechanism and test, and links back here.

## Add, prune, compact

- **Add.** Copy the template into `docs/decisions/NNNN-<slug>.md`, with the next unused number, and link it from the list on this page. Write one only when you can state its reason in the ADR itself, citing only tracked, public paths.
- **Prune.** An ADR whose rule no longer holds is deleted in the commit that makes it false, with its link here.
- **Compact.** When several ADRs cover one subject, write one new ADR that states the current rule and delete the old files in the same commit.
- Numbers only grow and are never reused; gaps are expected. Never edit an ADR's Decision to change its rule.

The ADR template is in [Writing Taji docs](../contribute/docs.md).

## Decisions

- [0001. The kernel computes every figure with trading meaning; clients draw it.](0001-kernel-computes.md)
- [0002. Taji embeds no model; your own agent drives it.](0002-taji-embeds-no-model.md)
- [0003. A plugin depends on `taji-plugin` alone.](0003-plugin-on-sdk-alone.md)
- [0004. A provider's capability reaches clients only through hub products and the brokerage interface.](0004-capabilities-through-the-hub.md)
- [0005. No key reaches a client or a process plugin.](0005-no-key-reaches-a-client.md)
- [0006. Every route is a row of one catalog.](0006-one-route-catalog.md)
- [0007. A read answers on one basis, with data as the vendor gives it.](0007-vendor-basis-as-given.md)
- [0008. A live order waits for your approval in the window.](0008-live-orders-wait-for-approval.md)
- [0009. Robinhood's Legend window ships in 0.1, disclosed as unofficial.](0009-robinhood-window-ships-unofficial.md)
- [0010. The thread stays on assistant-ui, exact-pinned.](0010-assistant-ui-kept-and-pinned.md)
- [0011. A pull request tests what it can break; the merge queue, main and the nightly test the rest; a release reruns nothing they proved.](0011-ci-tests-what-a-change-can-break.md)
- [0013. Every order takes one path through the kernel, and a pane only asks.](0013-one-order-path-panes-ask.md)
