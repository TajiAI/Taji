# substrate

The crates under `substrate/` are their own cargo workspace
(`substrate/Cargo.toml`); the root workspace path-depends on them, so an edit
here reaches it on the next build. Venue adapters are not here: each lives in
`plugins/<provider>/`.

| Crate | Role |
|---|---|
| `taji-types` | Bars, quotes, timeframes, the exchange calendar and ids, with exact decimal prices. A leaf with no workspace dependency. |
| `taji-brokerage` | The vendor-neutral order, read and capability vocabulary, and the traits an adapter implements. Depends on `taji-types`. |
| `stadium` | The event-sourced execution core: the order gate, the journal and reconciliation. Depends on `taji-brokerage`. |
| `taji-live` | The harness for a provider's live suite. Depends on `taji-brokerage`. |
| `taji-ta` | The streaming `ta` primitives, serde-free and `no_std` on `alloc`, `libm` its one dependency: the built-ins' and, for wasm32, a written indicator's. No workspace dependency. |
| `taji-strategy-abi` | A strategy module's ABI, `no_std` on `alloc`: the batch the kernel hands it and the turn it answers, as JSON. The kernel's and, through the SDK's `taji::strategy`, a written module's. No workspace dependency. |
| `taji-indicators` | Indicator math, shared by the chart and the script runtime. Depends on `taji-ta`. |
| `taji-python` | The seam to a Python worker process. No workspace dependency. |

`taji-sdk` (package `taji-indicator-sdk`), the SDK a written indicator compiles
against, is not a member: the script crate's build compiles it for `wasm32`
with a nested cargo into the rlibs the installer ships.

Each crate's role is also the `//!` atop its `lib.rs`.

## Build

```
cargo build --workspace
cargo test --workspace
```
