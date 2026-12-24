# 0007. A read answers on one basis, with data as the vendor gives it.

Accepted 2026-11-16.

## Context

Providers serve an equity's bars on different bases (`raw`, `split`, `split-spinoff`, `split-dividend-spinoff`), and the hub composes one read from several providers. A wrong basis reads exactly like a right one, so a mistake shows only as a wrong price.

## Decision

- An equity's bars in one answer share one basis, chosen before routing: the one asked; else the pin's own; else split-spinoff where any provider ranked for the read states it; else the first ranked one's.
- The basis an answer carries is the one its source states, never guessed; where the source states none, it is `None`.
- A provider on another basis joins a composed read only while the symbol's held corporate actions show no ex-date since the read's start.
- Values stay the vendor's: a field only one vendor has and no column names is not served, and a quote's session is the vendor's, never the clock's.

## Alternatives

- Join providers at their own bases: across an ex-date, one bar has two prices at the join.
- Guess a basis where the source states none: a wrong guess is indistinguishable from a right one.

## Consequences

- An asked basis no provider serves is refused.
- An answer from a provider that states no basis carries none.

## Held by

`a_scroll_back_that_composes_holds_the_series_basis` and `a_24h_read_widens_a_held_extended_day_and_restates_it_where_split_since` in `engine/crates/taji-trading/src/hub/compose.rs`. The read model: [data](../architecture/data.md).
