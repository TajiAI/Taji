# Licensing

Taji is Apache-2.0: `LICENSE-APACHE`. The name Taji and its icon are not licensed: `TRADEMARK.md`.

## Third-party files

A third party's mark or data below is not covered by the Apache-2.0 grant; its owner's terms apply.

Under a licence stated in the tree (each is also in a binary's `THIRD_PARTY_NOTICES`: `IN_TREE` in `engine/crates/taji/scripts/notices.py`):

- `packages/kit/liquikit/`: MIT, `LICENSE` beside it.
- `ui/src/components/assistant-ui/` and `ui/src/hooks/use-copy-to-clipboard.ts`: assistant-ui's registry, MIT, `LICENSE` in `ui/src/components/assistant-ui/`.
- `ui/src/components/ui/`: shadcn/ui, MIT, `LICENSE` beside it.
- `ui/src/first/eb-garamond-italic.woff2`: SIL OFL 1.1, `OFL.txt` beside it.
- `engine/crates/taji-trading/assets/listings.parquet`: MIT, `listings.LICENSE` beside it.
- `packages/kit/ui/flags/*.svg` (71): circle-flags 2.8.3, MIT, `THIRD-PARTY.md` beside them.
- `substrate/taji-python/licenses/`: the licence texts and source offers of the libraries inside the Python runtime's wheels, and CPython's incorporated-software notices, each under its own licence; `python.sh` copies them to a release's `python/licenses/`.
- `plugins/whatsapp/sidecar/main.ts`: in part from OpenClaw's `extensions/whatsapp`, MIT, its notice in the file's header.
- `plugins/imessage/src/lib.rs`: in part ported from Anthropic's `claude-plugins-official` (`external_plugins/imessage/server.ts`), Apache-2.0, its notice in the file's header.

A built `taji-whatsapp` (`make whatsapp`) bundles Baileys' `libsignal`, GPL-3.0, so that binary is distributed as a separate program under GPL-3.0, its source `plugins/whatsapp/sidecar` at the same commit; the kernel only speaks to it over a pipe.

`ui/src/first/eb-garamond-italic.woff2`: EB Garamond, SIL OFL 1.1, its licence `ui/src/first/OFL.txt`.

The project's own, binary:

- `packages/kit/trade/sounds/*.wav` (9): rendered by `render.ts` beside them.
- `ui/src/agent/voices/` (57 `.mp3`): voice clips generated 2026-12-02 on the owner's own API keys by OpenAI's `gpt-realtime-2.1-mini` (`openai/`, 30) and Google's `gemini-4-live` (`gemini/`, 27); OpenAI's Services Agreement assigns API Output to the customer and Google claims no ownership of generated content, and each clip's voice is AI-generated, which the picker discloses.
- `window/Taji.icns`, `window/Taji.ico`, `window/tray/*.png` (3), `ui/public/icon-*.png` (3), `.github/readme/logo.svg`: Taji's icon.
- `plugins/imessage/ui/mark.svg`: a generic speech bubble drawn for Taji; the service is named in words only.
- `plugins/tailscale/ui/mark.svg`: a generic phone drawn for Taji; the service is named in words only.
- `plugins/fred/ui/mark.svg`: a generic line chart drawn for Taji; the service is named in words only.

`plugins/webhook/ui/mark.svg` is Lucide's `webhook` icon, ISC:

> Copyright (c) 2026 Lucide Icons and Contributors
>
> Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.
>
> THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

### Third-party trademarks

The vendor and tool marks below belong to their owners, are used only to identify the service or tool, imply no affiliation or endorsement, and are not covered by the project's licence.

- `plugins/*/ui/mark.*` (14: `alpaca`, `cboe-daily`, `databento`, `discord`, `ibkr`, `massive`, `robinhood-agentic`, `robinhood-web`, `schwab`, `slack`, `tradestation`, `tradovate`, `whatsapp`, `yahoo`): each service's mark.
- `ui/src/art/logos/*.svg` (6): the marks of the agent tools they name.
- `.github/readme/codex.svg`, `.github/readme/grok.svg`: light-mode copies of the Codex and Grok marks; `.github/readme/cboe.png`: a dark-theme copy of Cboe's.

Symbol logos are fetched at runtime from Taji's logo service (sourced from [AllInvestView](https://www.allinvestview.com/), cached unmodified under its terms); none are in the tree, and each mark belongs to its owner.

