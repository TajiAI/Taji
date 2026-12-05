# 0003. A plugin depends on `taji-plugin` alone.

Accepted 2026-11-16.

## Context

Every data source, brokerage and pane is a plugin. The kernel has one seam, so it has one route table, one dispatch point and one listing (`plugin::Registry`, `Registry::dispatch`, `GET /read/plugins`). A plugin that reaches past the seam into the kernel, or into another plugin, opens a second seam that no plugin outside this tree can use.

## Decision

A compiled-in plugin is a crate under `plugins/` that depends on `taji-plugin` alone; a Rust process plugin (`[process]` in `taji-plugin.toml`) depends on `taji-sdk` alone, and never on the kernel, `taji-plugin`, or another plugin. Vendor code lives in its plugin, not in the kernel. A compiled-in plugin reaches the substrate through `taji_plugin::vendor::{brokerage, types, python}`, which re-export by name only the items a plugin names. A binary adds a compiled-in plugin by its constructor: `taji::Kernel::new().add(P::default).run()`. Code two plugins share is a library under `plugins/` with no `taji-plugin.toml` (`taji-robinhood-reads`).

## Alternatives

- Let a plugin call kernel internals: the internals become the plugin contract, and a plugin built outside this tree cannot reach them.
- Keep vendor code in the kernel: a binary cannot choose which vendors it carries.
- Let a plugin depend on another: a change to one plugin breaks the other.

## Consequences

- A process plugin is one more row of the same registry.
- A plugin built outside this tree against `schema/taji.json` alone is driven through the kernel like Taji's own.
- A kernel change that breaks a compiled-in plugin is a compile error.

## Held by

`plugin_crates_depend_on_the_sdk_and_never_the_kernel_or_another_plugin` and `a_library_is_a_plugins_package_with_no_plugin_manifest` in `engine/crates/taji-plugin/tests/boundaries.rs`; `engine/crates/taji/scripts/outsider_gate.sh`.
