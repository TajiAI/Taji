# Docs benchmarks

This page scores Taji's docs against the sites the owner named as benchmarks: [OpenMarket wrun](https://openmarket.xyz/wrun), [OpenMarket Docs](https://openmarket.xyz/docs), [OpenCode Docs](https://opencode.ai/docs) and TradingView's AI-friendly docs. Read it before you change the docs' structure or a page. The scores are of the pages as they stood on 2026-12-13, and [Gaps](#gaps) lists what to fix.

## What is scored?

| Item | A section meets it when |
|---|---|
| Short path | A reader gets something working from one page, with no setup the job does not need. |
| Annotated examples | Code on the page runs as it stands, is explained line by line or step by step, and shows its real output. |
| Output pictures | Where the result can be seen, the page shows it. |
| Diagrams | A flow or a model is drawn, not only described. |
| Claim, code, output | What the page claims Taji does is followed by the code that does it and what it answered. |
| Cookbook Advanced group | The cookbook has one, with `gex-profile` and `orderflow-heatmap`. |
| Nine themes | Extensibility, open, AI-native, performance, security and privacy, data access, customizability, indicators and strategy are each covered. |
| Navbar order | Get started, Plugins, Indicators, Cookbook, Build with AI, Understand, Reference. |
| Dark only | One dark theme and no toggle. |
| `llms.txt` and Markdown | An index for agents, and every page as `.md`. |

## What do the benchmarks do?

Each cell is what the pages listed under [Sources](#sources) showed. "None seen" covers those pages only, not the whole site.

| Item | OpenMarket wrun | OpenMarket Docs | OpenCode | TradingView |
|---|---|---|---|---|
| Short path | A first indicator in six steps in the browser editor, after sign-in | One `curl`, with an API key; a quickstart "in 5 minutes" | A one-line install on the first docs page | A first indicator in the browser's Pine Editor |
| Annotated examples | Whole files, each with "How it works" and "Customize it" | `curl`, Python and JavaScript tabs, response fields and a response | Config and shell snippets, no captured output seen | Not scored: the manual's examples were not read |
| Output pictures | On the first indicator and on some recipes | None seen | None seen | On the first indicator page |
| Diagrams | SVG diagrams, such as the AI loop and the cookbook map | None seen | None seen | Not scored |
| Claim, code, output | "wrun vs Pine" sets code and pictures side by side | Quick examples pair each request with its answer's shape | None seen | Not scored |
| Cookbook | 85 recipes in six groups, easy to advanced inside each; no group named Advanced | None seen | None seen | None seen |
| Theme | Has a light theme | Has a light theme | Follows the system | Dark, light and auto |
| `llms.txt` and Markdown | `llms.txt`, `llms-full.txt` and `.md` pages | `llms.txt` and `.md` pages | `llms.txt` and `.md` pages | For its widget and charting library docs: `llms.txt`, `.md` pages, a map of every page's headings; the library also ships an agent skill. No `llms.txt` found for Pine Script |

## How does each section score?

A section is a tab of the [docs index](../README.md). **Yes** meets the item, **Part** meets it on some pages, **No** meets it on none, and a dash means the item does not apply.

| Section | Short path | Annotated examples | Output pictures | Diagrams | Claim, code, output |
|---|---|---|---|---|---|
| Get started | Yes | Part | Part | Yes | Yes |
| Plugins | Part | Yes | Yes | Yes | Yes |
| Indicators | Part | Part | Yes | Yes | Part |
| Cookbook | Part | Yes | Yes | Yes | Yes |
| Build with AI | Yes | Part | Part | Part | Part |
| API | Yes | Part | - | Yes | Yes |
| Understand | - | Yes | - | Yes | Part |
| Reference | - | - | - | - | - |
| Contribute | - | - | - | Yes | - |

The items that belong to the whole site:

| Item | Taji | Evidence |
|---|---|---|
| Cookbook Advanced group | Yes | [Cookbook](../cookbook/README.md#advanced) has four, `gex-profile` and `orderflow-heatmap` among them. |
| Nine themes | Yes | [What is Taji](../guide/what-is-taji.md#what-can-taji-do) has a heading for each, and the site's home is built from them. |
| Navbar order | Yes | The seven are in order. An API tab, which the ruling does not list, sits between Build with AI and Understand. |
| Dark only | Yes | `docs-site/docusaurus.config.ts` sets the dark mode and disables the switch. |
| `llms.txt` and Markdown | Yes | [Give your agent the docs](../ai/docs-for-agents.md): `llms.txt`, `llms-full.txt` and a `.md` per page. |

## Sources

Every page was fetched on 2026-12-13.

| Site | Pages |
|---|---|
| OpenMarket wrun | [Home](https://openmarket.xyz/wrun), [index](https://openmarket.xyz/wrun/llms.txt), [first indicator](https://openmarket.xyz/wrun/getting-started/primer-first-indicator.md), [write it with AI](https://openmarket.xyz/wrun/getting-started/write-with-ai.md), [wrun vs Pine](https://openmarket.xyz/wrun/getting-started/wrun-vs-pine.md), [execution model](https://openmarket.xyz/wrun/core-concepts/execution-model.md), [cookbook](https://openmarket.xyz/wrun/cookbook/overview.md), [volume spike](https://openmarket.xyz/wrun/cookbook/volume-spike.md), [absorption](https://openmarket.xyz/wrun/cookbook/absorption.md) |
| OpenMarket Docs | [Home](https://openmarket.xyz/docs), [index](https://openmarket.xyz/docs/llms.txt), [quickstart](https://openmarket.xyz/docs/quickstart.md), [quick examples](https://openmarket.xyz/docs/quick-examples.md), [candles](https://openmarket.xyz/docs/rest/candles.md) |
| OpenCode | [Intro](https://opencode.ai/docs/), [index](https://opencode.ai/docs/llms.txt), [plugins](https://opencode.ai/docs/plugins.md), [skills](https://opencode.ai/docs/skills.md) |
| TradingView | [Widgets: build with AI](https://www.tradingview.com/widget-docs/build-with-ai/), [widgets index](https://www.tradingview.com/widget-docs/llms.txt), [library index](https://www.tradingview.com/charting-library-docs/llms.txt), [AI-friendly documentation](https://www.tradingview.com/charting-library-docs/latest/ai/ai-friendly-docs.md), [agent skills](https://www.tradingview.com/charting-library-docs/latest/ai/agent-skills.md), [Pine first indicator](https://www.tradingview.com/pine-script-docs/primer/first-indicator/) |

## See also

- [Writing Taji docs](docs.md): the page types, templates and rules.
- [Testing](testing.md): which checks a change needs.

## Gaps

- Get started, `docs/guide/plugins.md` (annotated examples): the `plugins/disable` call shows no answer; capture it.
- Get started, `docs/guide/app.md` and `docs/guide/install.md` (output pictures): each ends with Taji's window open and shows no picture of it. The capture photographs only a pane, not the whole window.
- Indicators, `docs/indicators/first-indicator.md` (short path): it needs a source build: no package ships the Python `rows` decodes with.
- Indicators, `docs/indicators/pine.md` (annotated examples; claim, code, output): its eight Taji versions of Pine scripts are checked by the `pine` example; its four order-flow and GEX snippets quote those plugins' files (`plugins/taji-orderflow`, `plugins/taji-gex`) and stay uncaptured, as an indicator example has no book or chain to read.
- Build with AI, `docs/ai/docs-for-agents.md` (annotated examples): it shows none of what `llms.txt` or a page's `.md` holds; show their heads as `make docs` builds them.
- Build with AI, `docs/ai/voice.md` and `docs/ai/phone.md` (output pictures): add a picture of the call bar and of a phone conversation. Neither can be captured on a keyless kernel: the call bar shows only during a call on a linked voice provider's key, a phone conversation lives in a third-party chat app, and the capture photographs only a pane of Taji's window.
- Build with AI, `docs/ai/voice.md` and `docs/ai/phone.md` (diagrams): a call's path (microphone, voice model, the desk's agent, the spoken answer) and a channel's and Remote Control's paths are described, not drawn.
- Build with AI, `docs/ai/voice.md` and `docs/ai/phone.md` (claim, code, output): what a call or a channel does shows no wire call or answer. The voices a build holds are captured on [Connect your agent](../guide/agent.md#talk-to-it) (`GET /read/voice`), not on these pages; a call and a channel need a key or a chat account a capture lacks.
- API, `docs/reference/compatibility.md` (annotated examples): `GET /read/routes | jq -r .api` shows no answer; capture it.
- Understand, `docs/architecture/security.md` (claim, code, output): what each token is refused is claimed with no captured refusal; link each to one, as the API page links its `not_served` refusal to a capture.
