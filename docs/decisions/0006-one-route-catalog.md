# 0006. Every route is a row of one catalog.

Accepted 2026-11-16.

## Context

Your agent reaches Taji through eight generic tools, not one tool per route. It learns what it can call from `describe`, which reads the kernel's catalog. Plugins add verbs and products while Taji runs.

## Decision

Every wire route is a row of the `//!` header of `engine/crates/taji/src/wire/mod.rs`; the core `POST` rows are `CORE` in `engine/crates/taji/src/wire/routes.rs`. `GET /read/routes` serves the core rows, then each enabled plugin's verbs and products. The kernel has one route table and one dispatch point.

## Alternatives

- One MCP tool per route: the bridge changes with every route, and a plugin's verb is unreachable until it does.
- A route list written beside the code: a second copy that drifts from the routes it describes.

## Consequences

- A changed route changes the header and its row in the same commit.
- An installed plugin's verbs reach the agent once the plugin is enabled, with no bridge change.

## Held by

`every_header_verb_has_one_row` and `the_catalog_is_core_and_every_header_get` in `engine/crates/taji/src/wire/routes.rs`.
