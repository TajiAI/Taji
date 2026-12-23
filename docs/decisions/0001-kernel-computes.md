# 0001. The kernel computes every figure with trading meaning; clients draw it.

Accepted 2026-11-16.

## Context

Two clients read the same state over one wire: Taji's window and your own agent over MCP. The kernel also runs headless, with no window at all. A figure one client computes for itself is a figure the other reads differently, or not at all.

## Decision

A figure with trading meaning (a price, P&L, a greek, a rank, a filter's result) is computed in the kernel and served as a read field or a pushed view (`engine/crates/taji/src/views/mod.rs`), so the window and the agent read the same number. The window keeps only layout, scaling and formatting.

## Alternatives

- Compute in each client: the window and the agent can show two numbers for one figure.
- Compute in the window and hand it to the agent: a headless kernel has no window, so the agent reads nothing.

## Consequences

- A new figure is kernel work, tested in the kernel.
- A sum one view, pane or read wants of served figures is its read's `calc` word, worked out in the kernel with its units checked, never arithmetic in the client.
- A domain formula in `ui/src` is a defect, whatever it draws.

## Held by

Review: a domain formula in `ui/src` is sent back.
