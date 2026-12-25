# Licensing

Taji is Apache-2.0: `LICENSE-APACHE`. The name Taji and its icon are not licensed: `TRADEMARK.md`.

## Third-party files

A third party's mark or data below is not covered by the Apache-2.0 grant; its owner's terms apply.

Under a licence stated in the tree (each is also in a binary's `THIRD_PARTY_NOTICES`: `IN_TREE` in `engine/crates/taji/scripts/notices.py`):

- `packages/kit/liquikit/`: MIT, `LICENSE` beside it.
- `ui/src/components/assistant-ui/` and `ui/src/hooks/use-copy-to-clipboard.ts`: assistant-ui's registry, MIT, `LICENSE` in `ui/src/components/assistant-ui/`.
- `ui/src/components/ui/`: shadcn/ui, MIT, `LICENSE` beside it.
- `engine/crates/taji-trading/assets/listings.parquet`: FinanceDatabase's compilation, MIT, `listings.LICENSE` beside it; the data it collected (company summaries, CUSIPs and the other fields) belongs to its owners and is not covered by that licence.
- `packages/kit/ui/flags/*.svg` (71): circle-flags 2.8.3, MIT, `THIRD-PARTY.md` beside them.
- `substrate/taji-python/licenses/`: the licence texts and source offers of the libraries inside the Python runtime's wheels, and CPython's incorporated-software notices, each under its own licence; `python.sh` copies them to a release's `python/licenses/`.
- `plugins/imessage/src/lib.rs`: in part ported from Anthropic's `claude-plugins-official` (`external_plugins/imessage/server.ts`), Apache-2.0, its notice in the file's header.

A Linux release's `bin/taji-rustc/`, the compiler a written indicator is built with, holds files of the Rust toolchain `rust-toolchain.toml` pins, unmodified: `rustc` and `librustc_driver` (Apache-2.0 OR MIT), LLVM's `libLLVM` and `rust-lld` (Apache-2.0 WITH LLVM-exception, with LLVM's legacy NCSA licence), and the wasm32 `core` and `alloc` (Apache-2.0 OR MIT) and `compiler_builtins` (MIT AND Apache-2.0 WITH LLVM-exception); beside them, Taji's SDK rlibs built with `libm` (MIT), `dlmalloc` and `cfg-if` (MIT OR Apache-2.0). The code of `core`, `alloc`, `compiler_builtins`, `libm` and `dlmalloc` is compiled into every indicator module. Their texts are in `THIRD_PARTY_NOTICES` (`notices.py`, from `notices/rust/` and `notices/crates/`), and the Rust project's own notices for that release, naming every crate its toolchain is built from, ship beside them in `bin/taji-rustc/share/doc/rust/`.

The project's own, binary:

- `packages/kit/trade/sounds/*.wav` (9): rendered by `render.ts` beside them.
- `ui/src/agent/voices/` (57 `.mp3`): voice clips generated 2026-12-02 on the owner's own API keys by OpenAI's `gpt-realtime-2.1-mini` (`openai/`, 30) and Google's `gemini-4-live` (`gemini/`, 27); OpenAI's Services Agreement assigns API Output to the customer and Google claims no ownership of generated content, and each clip's voice is AI-generated, which the picker discloses.
- `window/Taji.icns`, `window/Taji.ico`, `window/tray/*.png` (3), `ui/public/icon-*.png` (4), `docs-site/static/img/taji.png`, `.github/readme/logo.svg`: Taji's icon.
- `plugins/imessage/ui/mark.svg`: a generic speech bubble drawn for Taji; the service is named in words only.
- `plugins/fred/ui/mark.svg`: a generic line chart drawn for Taji; the service is named in words only.
- `plugins/edgar/ui/mark.svg`: a generic document drawn for Taji; the service is named in words only.
- `plugins/fmp/ui/mark.svg`: a generic bar chart drawn for Taji; the service is named in words only.
- `plugins/gemini/ui/mark.svg`: a generic sound wave drawn for Taji; the service is named in words only.
- `plugins/taji-gex/ui/mark.svg`, `plugins/taji-orderflow/ui/mark.svg`, `plugins/taji-darkpool/ui/mark.svg`, `plugins/taji-sectors/ui/mark.svg`: drawn for Taji.

`plugins/webhook/ui/mark.svg` is Lucide's `webhook` icon, ISC:

> Copyright (c) 2026 Lucide Icons and Contributors
>
> Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.
>
> THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

### Third-party trademarks

The vendor and tool marks below belong to their owners, are used only to identify the service or tool, imply no affiliation or endorsement, and are not covered by the project's licence.

- `plugins/*/ui/mark.*` (19: `alpaca`, `bitstamp`, `cboe-daily`, `coinbase`, `databento`, `discord`, `ibkr`, `kraken`, `massive`, `openai`, `robinhood-agentic`, `schwab`, `slack`, `ssga`, `tailscale`, `tradestation`, `tradovate`, `unusual-whales`, `yahoo`): each service's mark.
- `ui/src/art/logos/*.svg` (6): the marks of the agent tools they name.
- `.github/readme/codex.svg`, `.github/readme/grok.svg`: light-mode copies of the Codex and Grok marks; `.github/readme/cboe.png`: a dark-theme copy of Cboe's.
- Rust and LLVM, named by `bin/taji-rustc/` and its notices: the Rust Foundation's and the LLVM Foundation's marks.

Symbol logos are fetched at runtime from Taji's logo service (sourced from [AllInvestView](https://www.allinvestview.com/), cached unmodified under its terms); none are in the tree, and each mark belongs to its owner.

