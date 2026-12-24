//! The state tree over TCP — the app's own localhost listener, opt-in by
//! `TAJI_WIRE=<port>`. A second client reads the active Desk's nodes and the
//! trading node, acts on them and hears them change, over the seams a surface
//! already draws from:
//! [`Tree::read`]/[`Tree::describe`], [`TradingNode`] and
//! [`taji_trading::TradingModel`]'s verbs.
//! The wire is the tree's transport and no new noun.
//!
//! Every refusal, on every route and verb, is `{"error": <code>, "reason": <prose>}`
//! plus the fields a row names: `error` a code in `^[a-z_]+$`, one per condition;
//! `reason` the words for a person. A bad word or a malformed body is 400
//! `bad_ask`; a chart command's rejection adds `command_kind` and `violations`
//! (`[{code, message, pointer}]`). 404 is something not found (`no_node` a path
//! nothing answers); 409 a well-formed ask the held state refuses (`declined`
//! the trading model's or a pane apply's refusal); 500 `io` a file the kernel
//! could not read or write. A read the data plane refuses keeps `ReadError`'s
//! codes and statuses (`not_linked`, `no_replay` and `too_many_rows` are 422, as
//! is the trading and venue passthrough's `not_linked`; `vault_locked` is 409,
//! `<provider>: vault locked: unlock in Taji's window`, where the credential is
//! sealed in a vault this session has not opened). 429 `rate_limited` is a
//! spent budget, naming `rest_after` (UTC seconds). Any route may also answer
//! 404 `no_verb` (a node with no such verb) or `no_product` (a `get/` word
//! that is no product), 431 `head_too_large` (a request head over 64 KiB), 500
//! `internal`, `panicked` or `store` (the kernel's own fault, or a store that
//! would not read), and 503 `app_gone`, `no_answer` or `not_ready` (the kernel
//! stopping, its work answering nothing, or the wire not answering yet); a
//! plugin's verb 400 `bad_args` and 403 `plugin_disabled`, and a plugin's verb
//! or node bound to a `{desk}` the kernel's Desk list does not hold 404
//! `no_node`. The codes are a closed set, each with one status: `schema
//! RefusalCode` lists them. A row below names only the codes it adds.
//!
//! | Route | Answer |
//! |---|---|
//! | `GET /` | 200 `Root`. The `agent` token's read marks each Desk custom bound on the active Desk, as `GET /get/indicators` does |
//! | `GET /read/desks` | 200 `Desks`, one `DeskRow` per Desk (times UTC seconds, `notes` the count) |
//! | `GET /read/ui` | 200 `WindowState`, the display zone + stage (`paper` or `live`, `paper` at every launch) and `floor`, the Windows update this machine lacks, else `null` |
//! | `GET /read/ui/cursor`, `GET /read/ui/point`, `GET /read/ui/takeaway`, `GET /read/ui/sources` | 200 `Crosshair`, the user's cursor: the pane the window's pointer last rested on, the bar's `t` and the price under it (both `null` off every plot); `Pointer`, the agent's point: the mark the window draws at that bar and price for 30 s after `at_utc`; `Takeaway`, the agent's newest takeaway across Desks (by `at_utc`, a tie the greater Desk id): a headline and facts pointing at its panes or chart levels; `ToolSources`, the tools an agent read for a Desk, each by its picture in the posting chat's last question. Every field `null` (a takeaway's or sources' lists `[]`) until one is posted, once cleared or once its Desk is deleted (a takeaway: while no Desk holds one), always headless; never recorded; `/describe` gives each a line |
//! | `GET /read/desks?q=<words>` | 200 the rows that share a word with `q`, best five first: words are lowercase runs of `[a-z0-9]`, `score` is 3 per query word in the name plus 1 per query word in `DESK.md`, in the document names, in the desk notes and in each text a plugin searches on the Desk; a row scoring 0 is left out, ties go to the most recently active. Each `DeskRow` adds `score` and `first_line` (`DESK.md`'s first non-empty line, 200 chars at most). An empty `q` is the whole list |
//! | `GET /read/desk/<id>` | 200 `DeskSummary`, the capped summary, plus whatever keys this build's plugins add to a Desk |
//! | `GET /read/desk/<id>/instructions` | 200 `Instructions`; 404 for a Desk with no directory |
//! | `GET /read/desk/<id>/documents[/<name>]` | 200 `Documents`, a `DocumentRow` by name for every file under the directory's `documents/` including ones added by hand; one is a `Document`, 415 `not_text` when its bytes are not UTF-8, 404 for no such file or no directory. `<name>` may be `%`-escaped |
//! | `GET /read/link` | 200 `Link` — `vault` is `Vault`, `prefer` `Prefer`, `venues` `Venues`, `accounts` `Accounts`, `data` `Sources`, `linking` `LinkInFlight` and `last` `LastLink`, each also its own read below. An account row's `state` is `connecting` while a boot brings it up (an unlock, a link or a seat change starts one and answers before it lands, and every row it binds that the root it replaces did not reads `connecting` until then), and `failed` is probed alone 30 s, 1, 2 and 5 min after, then every 10 min, reading `connecting` while a probe runs, and only a probe that answers boots the root again; a row the venue rate limited waits out the venue's wait. `approved` and `approvals` are kept under the vault's key, so a venue row whose MAC the open vault does not verify, its file edited or the vault `locked`, reads `approvals` true and `approved` false (a paper row stays approved), while the sim row, which moves no money, and with the vault `unsealed` a paper row, read as written. An account row's `strategies` lists its strategies as `GET /read/strategies` does, and its `allocated_usd` sums the `capital_usd` of those `armed`. A client asks this rather than reading the log. A `prefer` file written before the list reads its `data` as `[]`. `prefer.products` holds each data product's own list, absent while there is none |
//! | `GET /read/link/forms` | 200 `Forms`, every link form the sheet draws: each enabled plugin manifest's `[[link]]` (`taji_plugin::LinkDecl`), their plugins in the order a device's link lists them (`Ties.listed`), unnamed ones after in declared order. A form's words, `fields` and `sources` are the declaration's; `post` is `null` where no seat links the form in this build |
//! | `GET /read/flows?flow=<id>` | 200 `Flows` — every form `link/forms` serves as a guided flow, by its id, derived on each read; `?flow=<id>` answers that flow alone as `{<id>: {…}}` (404 `flow` when unknown, 400 `bad_ask` for any other query). Framed `changed flows` whenever `channels`, `remote`, `link` or `agent` changes, a field is carried or taken, a mark is written, or a hand-off is set, its `state` moves or it clears. After every form, the kernel's own `vault`, `agent` and `first` flows (`plugin` `null`, no `brief.fields`, `prompt` `null` but `first`'s): `vault`, one `yours` step `seal` ("Seal your vault") while `link.vault.state` is `unsealed`, else `unlock`, `done` once it is `unlocked`, `at` its step until then; `agent`, steps `connect` ("Connect your agent app") then `restart` ("Start a new session"), none `yours`, `done` once `GET /read/agent`'s `first_at` is set, `at` on `connect` while no `platforms` row is `current` (with `word` `move_first` and its sentence while this binary runs where it cannot stay, as `agent/connect` refuses it), else on `restart`; `first` ("Link your first provider"), no steps, `at` `null`, `done` once any form's flow but a channel's is `done`, `hand` as any flow's, and until `done` a `prompt` that asks the agent to choose a form with the user. An agent walks one so: read it with `flow`; start at `at.step`, else the first step not `done`; the sheet is open when the user's prompt came from it, else `ui_open {form}`. A step with `yours: true` is the user's own: `flow/open {flow, step}` when it has `open`, say the one click its `say` names, never do it. Any other step you may do yourself, in your own browser or shell, as its `say` reads. When a step you are doing needs the user's own hand (a password, a 2FA code, a captcha), say what you need in chat, then either end your turn, or `flow/need {flow, need: true}` and keep watching for them to finish, then `need: false`: either way the sheet says it is their turn. A secret you made in the flow (a key you generated, a token you reset) goes to `flow/secret {flow, field, value}` for a `brief.fields` name that is `secret`, before you mark the step that made it, never into chat; one your browser hides from you is the user's to type in the sheet: mark the step and say so; never carry a password, a code or a secret the user gave you: they type those in the sheet. Only the user's press of `brief.act` in the sheet seals the link; no agent posts it. After each `do` step you finish, `flow/mark {flow, step}`, so the sheet moves on with you; then `wait {path: "flows"}` until `at` moves, `done` is true or `at.word` is set, then read `at.say` back. Handed `first`, ask the user one question, which provider and, where it has both, paper or live (paper first, live only on their yes), then `flow/pass {flow: "first", to: <form>}` moves the hand-off onto that form's flow; `ui_open {form}` and walk it. |
//! | `POST /verb/flow/open` | `Opening`: opens the step's place (`https://` in a browser, or a macOS table target), or with `step: "after"` the flow's `after_open`; 200 `FlowOpened`, 400 `bad_ask` unless both are non-empty strings, 404 `step` for an unknown flow or step or one with no `open` (no `after_open`), 422 `not_macos` for a table target off macOS |
//! | `POST /verb/flow/mark` | `Mark`: the `do` step the flow last passed, or `null` for none; kept at `<state dir>/flows.json` `{<flow>: {step, at_utc}}`, `at_utc` UTC seconds, mode 0600, and survives a relaunch: a position, not a fact, any scope writes it and it unlocks nothing; 200 `FlowMarked`, 400 `bad_ask` unless `flow` is a non-empty string and `step` a non-empty string or `null`, 404 `step` for an unknown flow or a step the flow's manifest lacks (a mark whose step a later manifest lacks is not read), 500 `io`. Framed `changed flows` |
//! | `POST /verb/flow/need` | `Need`: whether the step the agent is doing waits on the user's own hand, kept in memory on the flow's hand-off and served as `hand.state` `needs_you`; cleared by `need: false`, the flow's next `flow/mark`, the chat's next prompt or its turn ending; 200 `FlowNeeded`, `needs` `false` with no hand-off on the flow; 400 `bad_ask`, 404 `flow`. Framed `changed flows` when it changes |
//! | `POST /verb/flow/pass` | `Passing`: moves the hand-off on `flow` onto `to`, its `flow/need` cleared, so `hand` is served on `to` and `null` on `flow`; the chat it follows is the same, and its close ends it on `to`. `first`'s chat passes so once the user picks a form; 200 `FlowPassed`, `passed` `false` with no hand-off on `flow`; 400 `bad_ask` unless both are strings, 404 `flow` when either is unknown. A status, not a grant. Framed `changed flows` when it moves |
//! | `POST /verb/flow/hand` | `Handoff`: starts a new chat on the active Desk of `agent` when given, else the last Desk's installed agent (else the first installed in the Agent panel's order), holding Claude in Chrome when that agent is Claude Code, and asks it the flow's `prompt`: 200 `FlowHanded`, the flow read then serves it as `hand`, `Agent::hand`'s refusal otherwise (400 `bad_agent` with no agent installed or `agent` not one installed, 409 `busy` while another agent's Agent answers), 409 `no_desk` with no Desk; 404 `flow` for an unknown flow or one whose `prompt` is `null`. By hand alone (the agent token is 403 `scope`); 409 `no_agent` while no desk has started a chat |
//! | `POST /verb/flow/take` | `Taking`: the user takes the flow back: its hand-off dropped and that chat's running turn cancelled as `agent/cancel` cancels it; the chat stays open and the flow's mark stays. 200 `FlowTaken`, `taken` `false` with no hand-off on `flow`; 404 `flow` when unknown. Framed `changed flows` and `changed agent`. Never held; the agent token is 403 `scope`; asking again is `flow/hand` |
//! | `POST /verb/flow/secret` | `Carried`: carries a secret field for the flow's next post in memory, or drops it when `value` is `null`; 200 `FlowCarried`, 400 `bad_ask` unless `flow` and `field` are non-empty strings and `value` a string or `null`, 400 `value` for an empty string, 404 `step` for an unknown flow, 404 `field` for a non-secret field, a `held` one (a password the user types) or a form with no post |
//! | `GET /read/link/{vault,venues,accounts,data,linking,last}` | 200 that half of `GET /read/link` alone, for a client that watches one rather than the whole node: `Vault`, `Venues`, `Accounts`, `Sources`, `LinkInFlight` and `LastLink`; a half with nothing in it (nothing linking, no link yet) is an object with every field `null`; `forms` is the row above, and any other word 404 |
//! | `GET /read/link/rate_limits` | 200 `RateLimits` — one row per login holding a rate scope this run, by provider then login (a keyless source's `limits: []`, a futures venue's subnet, the metered source's and the filings source's `process` scope, each while the hub links it). Scopes start empty at boot, and a key unlinked this run stays listed until a restart |
//! | `GET /read/data` | 200 `Data` — what `get/bars` can answer from, the words it takes, the reads under the node and the open upstreams (`data/hub`). `/describe/data` gives the line |
//! | `GET /get/bars?symbols=&timeframe=&from=&to=&limit=&at=&session=&style=&…` | OHLCV bars of each item at a `timeframe`, over a span or a tail. `bars` (`symbols, timeframe, from, to, limit`, no `from` with a `limit` a tail: the newest `limit` bars before `to`, 400 on a `series:` name (a registered table is read as `get/series`); `timeframe` `1s 1m 5m 15m 30m 1h 4h D W M Y`, case-sensitive, or a multiple in the same spelling (`Ns` to 59, `Nm` to 1440, `Nh` to 24, `ND` to 365, `NW` to 52, `NM` to 12), no alias (`1d`, `5`, `5S`), folded from the store's tier (1s, 1m, 5m, 30m, 1h, 4h or D; a CME bitcoin future's 1m at every intraday size from the minute), an intraday bar from its session's open (an equity's 09:30 ET, 04:00 under `session=extended`; an option's 07:30 ET under `session=extended`, an index option's 09:30; a future's Globex open, 09:30 ET under `session=regular`; crypto's UTC midnight) and `ND` by weekdays): rows of any range at any depth (a `spread:` item, `spread:buy:1:<OCC>,sell:1:<OCC>`, is class `option` and its own part, the net of its legs' bars, each leg asked alike and any leg's `missing` entry its: `o = h = l = c` = Σ ±ratio × close, buy +, sell −, only at a `start_dt` every leg has, `volume` 0), `knowable` each bar's instant a seat may read it (its close, a daily equity bar's its session's close off the calendar, a spread's its latest leg's), ascending, on that one basis, `dataset_id` the held series a store part read. `bars_schema` `symbol, provider?, start_dt, knowable, open, high, low, close, volume, vwap?, trade_count?, up_volume?, down_volume?`; its metadata adds `timeframe` (the word asked, `D`), `adjustment` (always: the basis served, `raw` on a page with no equity) `dataset_id` (a one-symbol page's held series, absent when none) and `segments` (a JSON object keyed by the item's echo, a composed part's `[{provider, from_utc, to_utc}]` in time order, absent when none) and `gaps` (a JSON object keyed by the item's echo, of an equity's `regular` or an index's intraday read of whole hours, each in-session span its provider holds no bar of, `[{from_utc, to_utc}]`, absent when none). A bar that began before `from` is left out, so each row is its whole period's. A `bars` span (a `from`) is `Hub::get`'s: `at` (an instant) reads as of it, a row only once knowable by it (a bar at its end, or its session's close where that is sooner), a `to` past its second (`at + 1`) 400 `lookahead`, no `to` through its second, `at + 1`, a tail with it 400; without `at` nothing is cut, the forming bar included; `store_only` (`0`\|`1`) fetches nothing; an answer's equities are on one basis, the `adjustment` asked, else a pinned provider's own, else split-spinoff (a symbol held only on another is a gap), and a provider answers only the bases it states, else `not_served` naming them; a span the store lacks and the read does not fetch (a metered provider, or `store_only`) is 409 `{error: "fetch_first", provider, from, to, reason, gaps, quote_usd}`, each gap `{product, provider, symbol, timeframe, from, to}` and `quote_usd` what a dry run prices them all at, else `null`; an unpinned `bars` read with two or more members (every linked provider whose bars row lists its class and serves its interval, an equity's on its basis or one no held corporate action tells from it) is composed (`hub::compose`): each instant from the best-ranked member holding it (`link.prefer` first), a gap fetched off the members in rank, newest first, each from its depth, an unlinked or refused member's held rows answering too, a page's `cursor` crossing the joins, and a join whose two sides' bars beside it differ past a median 0.2% in price (volume is each vendor's own) refetched once on the side fetched earlier, then 409 `{error: "seam", providers, at, reason}` (`at` the join; ask again from it). A `bars` read pages forward through its `cursor`, a tail back with `to` its first `start_dt`. `session` (intraday equity; default `regular`): `extended` is the bars opening 04:00 ET to four hours past the close (20:00, 17:00 on a half day), `24h` every bar of the 24/5 day, the 20:00-04:00 ET night's included; a future's intraday bars take `regular` (RTH 09:30–16:15 ET, grains 14:20, cut from its Globex tape, from 09:30, the last bar short) or `extended` (Globex, the default), `24h`, `pre` and `post` refused, and its daily bars none; an option's intraday bars take `regular` or `extended` (07:30 to 16:15 ET, 13:15 on a half day: Cboe's pre-market open to its post-market's end; an index option's 09:30 to its Curb's end, 17:00), `24h`, `pre` and `post` refused; a provider whose tape does not cover the whole span is not asked, and none left is 501 `not_served`. A `bars` read with `style` (`heikin`, `renko`, `range`, `line_break`, `kagi`, `point_figure`) answers that chart type off the bars read, each symbol alone, seeded at its first bar (a different `from`, different rows): `box` (a decimal above 0; required by `renko`, `range`, `kagi` (its reversal amount) and `point_figure`), `reversal` (`point_figure`'s boxes, default 3), `lines` (`line_break`, default 3), `one_step_back` (`true`, `point_figure`); a word the style does not take, a missing or non-positive `box`, or an unknown style is 400 naming the word, over 50,000 rows (Point & figure counting figures) 422 `too_many_rows` (`reason` `box too small for this span: over 50000 rows`), and a span past `limit` 422 `too_many_rows` (`too many bars to style; narrow from/to`) (a styled read never pages, never a `cursor`). `heikin` is `bars_schema`, a row a bar; every other style `symbol, n UInt64, start_dt, open, high, low, close, volume, closed Boolean, up Boolean, back?` with the bars' metadata (`n` the row's index from the series' first, `start_dt` the start of the bar that last changed it, never decreasing, `back` Point & figure's one-step-back level); a row a forming bar touched, Range's open bar, and Kagi's and Point & figure's last column are `closed: false`. The key-and-secret venue serves `bars` of `option` and `crypto` too (`plugins/<id>/README.md`; an option is its OCC symbol, `AAPL260925C00120000`, a crypto pair `BTC/USD` with the slash unencoded) |
//! | `GET /get/trades?symbols=&from=&to=&limit=&session=&at=&quotes=&tape=` | each item's prints over a span of an hour at most, or live with `hold`. A tick span, never stored by a read: a read asks the vendor the whole span (a metered one only as `fetch`'s buy, which answers every tick it bought, unpaged), takes the same words as a range, `limit` per symbol, and answers its ticks ascending, a `trades_schema` row per print (`symbol, ts_event?, ts_init, price, size?, exchange?, conditions, delayed?, delay_s?, aggressor?, side?, side_by?, off_exchange?`, `conditions` a `List<Utf8>`, the vendor's codes, `aggressor` `buy` or `sell` where the source states who initiated the print, `off_exchange` true where it was reported to a FINRA facility, each of those null where the source does not say, never estimated; `side` 1 buyer- or -1 seller-initiated and `side_by` how, the kernel's for every source: `stated` (the venue's `aggressor`), `quote` (nearer the bid or the ask standing at the print, the item's newest live quote from any provider no newer than the print and of its `delayed`, which a live read holds beside its prints; a span's with `quotes=1` the last at or before the print (`ts_event`, else `ts_init`) of the same span's `quotes`, read through the hub off any linked provider, the trades' pin first, never bought, a page those quotes clamped cut after their last whole second and `clamped`, a quotes read refused leaving the span stated-else-tick, its part's `summary` `warnings` saying why; `quotes` with `hold` 400), `tick` (the last price change on the read's tape), each null where nothing decides), `ts_init` the vendor's receive instant where it states one (a metered source's `ts_recv`), else `ts_event`, a row with neither dropped, the page ending on a second boundary of `ts_init` (a first second wider than `limit` the page whole, over it), a fetch the vendor clamped likewise ending on a whole second (one second holding the whole of it 400), a clamped page its `cursor`; `at` keeps a print received by it (`ts_init`), and a span's `to` is at most `at`. `session` (intraday equity; default `regular`) as `get/bars` takes it. The key-and-secret venue's (`equity`, `option`, `crypto`): ticks at the vendor's `t`, `conditions` an equity's SIP codes or an option's `c`, an hour at most; a Basic key is refused the last 15 minutes of SIP and OPRA. The metered source's (`equity`: `fetch {product}` buys the span) are ticks off its `tbbo` records on `EQUS.MINI`, `ts_event` the record's, `ts_init` its `ts_recv`, each print sided first by the bid and ask in its own record (`quote`); `future` reads `GLBX.MDP3`'s `trades`, `option` `OPRA.PILLAR`'s `tcbbo` as an equity's `tbbo`. With `tape=1s` (needs `from` and `to`) it reads the recorder's tape (`GET /read/recorder`) off the store alone, never a vendor, priced or pulled: a `trades_tape_schema` row per recorded second in `[from, to)` (`symbol, ts_init, open?, high?, low?, close?, volume, buy_volume, sell_volume, trades`, `ts_init` ns the second's end, each print received in the second before it, the volumes sided by the kernel as `side` is; a second with no print `trades` 0 and no prices), a second unrecorded absent, off the `provider` pin, else, of the holders with a row in the span, the one whose rows reach latest, `source` `store`, nothing held a zero-row part naming no provider; `limit` pages on a whole second as a span's. With `tape=ticks` (needs `from` and `to`) it reads each print the recorder sealed into its flow store (`<store root>/flow.db`) received in `[from, to)`, as `tape=1s` reads (off the store alone, `source` `store`, `limit` paging on a whole second), a `trades_schema` row per print, ascending, `exchange`, `conditions`, `delayed`, `aggressor` and `off_exchange` null, `side` the tick rule over the page (`side_by` `tick`), `provider` the pin, else the latest run's; the page's `summary` metadata names under the item `spans` `[{from_utc, to_utc, origin, provider}]`, each run read (`origin` `recorded` or `bought`, `provider` its) cut to the whole seconds of `[from, to)` it touches, `[]` where nothing is held. `tape` takes `1s` or `ticks`, and beside either `hold`, `session`, `quotes`, `fields`, `indicative`, `ticks`, `levels` and `by_order` are 400 `bad_ask` |
//! | `GET /get/option_flow?symbols=&from=&to=&limit=&at=` | an underlying's option prints over a span of an hour at most, or live with `hold`, each with the consolidated quote standing at it. `symbols` an `equity:` or `index:` underlying (a `future:`, `option:` or `spread:` item 400 `bad_ask`), `from` required, a span over an hour 400 "an hour at most"; class `option`, one row per print naming its contract. Read as `trades` is: a tick span, never stored, `limit` per symbol, ascending, the page ending on a whole `ts_init` second, a clamped page its `cursor`, `at` keeping a print received by it; a metered source answers 409 `fetch_first` and `fetch` does not buy it. Rows on the `taji_brokerage::reference` `option_flow` schema: `symbol, contract, ts_event, ts_init, ts_utc, call, expiry, strike, price, size?, bid?, ask?, side?, side_by?, multiplier?, premium?, exchange?, conditions?, delayed?`; `contract` is `option:<OCC-21>`, `bid` and `ask` the consolidated quote standing at the print as the source states it, `side` 1 (bought) or -1 (sold) and `side_by` `quote` (nearer the ask or the bid of that quote) or `tick` (the last price change among the contract's prints in the answer, on a live read among those the hold handed out, anew after a lag; the exact mid, a locked or crossed quote or a missing side go to it), each null where neither decides or an OPRA-letter condition marks a cancel, a late or out-of-sequence print or a multi-leg print (such a print does not move its contract's tape; a source stating its own condition ids has its prints classed), `premium` price x size x `multiplier`, null unless both are stated (100 is never assumed), `ts_utc` the `ts_init` second. The key-and-secret venue's (`equity` or `index` underlying; unmetered): the underlying's contracts as of the span's New York date, live and expired, each contract's trades read in parallel and its quotes for each that printed, a print joined to the last quote at or before its `sip_timestamp`; `multiplier` is `shares_per_contract`, `conditions` the vendor's ids; a key without option quotes states no `bid` or `ask`, so every side is its contract's tick rule. The metered source's: `OPRA.PILLAR` `tcbbo` of the underlying's parents, each contract and multiplier off that day's `definition`, no conditions stated; metered, so a read answers `fetch_first` |
//! | `GET /get/quotes?symbols=&from=&to=&limit=&fields=&indicative=&at=&tape=` | each item's quote now, over a span, or live with `hold`. `quotes_schema` `symbol, ts, ts_init, provider?, delayed?, delay_s?, halted?, session?, bid?, ask?, last?, bid_size?, ask_size?, book_ts?, last_ts?, facts?, volume?, prev_close?, change?, change_pct?, session_close?, session_change?, session_change_pct?, market_session?, next_session?, next_at?, computed` (`ts_init` `Int64` ns, when the kernel received its ticks, the later of quote and trade; `delayed` `Boolean`, null where the answer does not say, never read as live; `delay_s` `Int32`, how many seconds late a `delayed` row runs as its provider's grant or declared access states (a stream's `status` `delay_s`), null where none states it; `halted` `Boolean`, the source's halt flag, and `session` the session the source says the quote is of (`pre`, `regular`, `post`, `24h`), each null where the source does not say, never off the clock (no source states a `session` yet); `facts` the ticks' vendor fields as JSON, `{"quote": {…}, "trade": {exchange?, conditions?, …}}`, an option's its `Facts`; the day figures an equity's, index's, option's, future's or coin's, a live read's and the `/ws/market` `quotes` stream's over the row's `last`, `market_session` the calendar's word for the instant asked (`pre`, `regular`, `post`, `overnight`, `closed`), `next_at` an instant; `computed` the names of the day figures Taji worked out in that row, as a chain row's, empty where its provider states them all). A row a symbol (`ts` its book's `ts_event`, else when it was taken, the trade's where it has no bid or ask; `book_ts` the book's `ts_event`, an option's its chain row's where the vendor dates it, null where the vendor dates none (the refresh-token venue, a gateway snapshot): a book of unknown age, which no seat's order is priced fresh off (a spread is dated at its legs' oldest book, an order with no real-time quote is refused `no real-time quote for <symbol>`); `last` its trade's, `last_ts` that trade's `ts_event`, null where the vendor dates none; `volume` the day's volume so far as the vendor tallies it, null where it states none, never a minute-bar sum) off at most one `QuoteTick` `{symbol, class, provider, bid_price, ask_price, bid_size, ask_size, ts_event, ts_init, delayed, halted, session, volume, day}` (`day` `{prev_close, change, change_pct}` as its provider states them for the regular session, null where it states none) and one `TradeTick` `{symbol, class, provider, price, size, exchange, conditions, ts_event, ts_init, delayed, last_eligible}`, as every provider answers: each figure the vendor's exactly as decimal text, a field the vendor omits `null`, `ts_event` the vendor's instant in ns at its precision (`null` with none), `ts_init` Taji's when it took the tick, `exchange` `null` (no source states a MIC), `conditions` the vendor's codes as text, the key-and-secret venue's `delayed` off its `feed`: `sip`, else `delayed_sip` on a Basic key (equity, `delayed` true), `opra`, else `indicative` (option, `delayed` true), `us` (crypto). With a `from` it is a tick span as `get/trades` reads one, a `quotes_schema` row per quote (`ts` its `ts_event`, else its `ts_init`), `at` keeping a quote received by it (`ts_init`): the key-and-secret venue's at the vendor's `t`, an hour at most; the metered source's (`equity`, its `mbp-1` top level; `future` `GLBX.MDP3`'s `mbp-1`; `option` `OPRA.PILLAR`'s consolidated `cmbp-1`) off its records, `ts_event` the record's, `ts_init` its `ts_recv`, a side the record lacks `null`. With a `limit` and no `from` it is a tail, the newest `limit` quotes at or before `to`, oldest first, the limit carried to the vendor; where the recorder's tape holds a row at the second `to` (the pin's, else each holder's newest first) it is answered off the store, unbilled, `source` `cache`: the quotes standing at each of the `limit` seconds up to `to`, a repeat once (real quotes, not necessarily the `limit` before the newest). With `tape=1s` and a `from` and `to` it reads the tape as `get/trades` does, a `quotes_schema` row per recorded second, the quote standing at it (its `ts_init` repeating while it stands). `quotes` of one `spread:` item (`symbols=spread:<buy|sell>:<ratio>:<contract>,…`, no other item or word) answers the leg set's net on `legs_schema`, a row per leg in leg order: on every row `provider` who quoted them, `feed` which of the provider's feeds quoted them, the key-and-secret venue's `opra` or `indicative` (a delayed, sampled feed, not the market), `null` for a provider with one feed, and the net `net_bid`, `net_ask`, `net_mid` (negative a credit) and `net_ts` (the oldest leg's, null where a leg's quote carries no time, as Yahoo's); then the leg as asked, `instrument` (its JSON, as `kind.Spread.legs` takes it), `side` (`Buy`\|`Sell`) and `ratio`, beside its row, `underlying` and a `ChainRow`'s fields (`facts` stated and `computed` filled as a chain row's, none leaving it unmodelled), `spot` the price the rows were modelled at, the underlying's live last trade or, for an index's option quoted since the index shut, the one parity implies as on `get/chains` (`null` with none): each leg's own quote, no chain read, off the first of the user's list for option quotes (`link/prefer`) where it is linked, else the first linked provider that quotes option contracts, a gateway venue last; 400 a malformed `legs`, 501 `not_served` naming a leg nothing quotes both sides of; with `hold=<ms>` its quotes row instead, as `/ws/market` streams it. The key-and-secret venue quotes `equity`, `option` and `crypto`. The agentic venue: the two ticks (as the key-and-secret venue's): option (an OCC symbol or instrument UUID) a quote alone, index `value` a trade alone, crypto (`BTC-USD`) a quote. The refresh-token venue (`<id>`; `equity`, `index`, `future`, `option`, `crypto` `BTC/USD` asked as `BTCUSD`, `future_option` spelled as the venue does, `NQZ26 C30750`; the latest only, a `from` is another provider's) the two ticks (as the key-and-secret venue's, no `feed`), the vendor's decimal text exactly, one that does not parse `null`, a bid or ask of `0` (a crypto pair's empty book) `null`, `delayed` its `MarketFlags.IsDelayed`, `halted` its `MarketFlags.IsHalted`. The OAuth venue (`<id>`, `plugins/<id>/README.md`; an option is its OCC symbol, a future `ESZ26`, a future option `NQZ26 C30750`, an index `$SPX`; `equity`, `option`, `future`, `future_option`, `index`; the latest only) the two ticks (as the key-and-secret venue's), a side of `0` or `-999` `null`, `delayed` off the vendor's `realtime`, `halted` off its `securityStatus` (`Halted` true, `Normal` false, any other word `null`) |
//! | `GET /get/depth?symbols=&from=&to=&limit=&at=&tape=` | each item's order book, its levels by side, on the `taji_brokerage::reference` `depth` schema, read through (never stored by a read). With `tape=<width>` and a `from` and `to` it reads the recorder's books off its flow store as `get/trades`' `tape=ticks` reads its prints, `spans` and all: `<width>` is `<n>` then `ms`, `s`, `m`, `h` or `d`, a multiple of 100 ms from `100ms` to `1d` (another 400 `bad_ask`), a frame per bucket of that width closing in `[from, to)` inside a recorded run, none in a gap, each a row per side and level of its best `levels` (1 to 1000, default 10) at the bucket's close, level 0 the best, `peak` the largest size the level stood at in the bucket, then each level emptied in the bucket inside the kept rows' price range at `size` 0 with its `peak` (`ts_event` and `ts_init` the close, `confirmed` and `feed` null); `limit` pages its frames on a whole second, more than 10,000 frames is 400 `bad_ask`, a `to` past `at` 400 `lookahead`, and `hold`, `by_order`, `session` or `fields` beside it 400 `bad_ask`; with `ticks` (1 to 1000, else 400 `bad_ask`) each frame is folded as a live `ticks` frame is: rows of `ticks` ticks on the item's grid, `step` the row's width, each row's `peak` kept, the pulled rows priced among the best `levels` rows a side, cut after the fold. The key-and-secret venue's (`crypto`) only with `hold=<ms>` (and on `/ws/market`): the `orderbooks` frames folded into the whole book (`r` resets it, a zero size drops a level), level 0 the best, `count` `null`; without `hold` it serves none. The agentic venue's (equity, the current book, read through, whatever the window, now-only) a row per side and level of `bids` and `asks`, `ts_event` the venue's `updated_at`, `ts_init` when it was read. The metered source's is a range off `XNAS.ITCH`'s `mbp-10` (metered the same as its ticks), a row per priced side of each of a record's ten levels, `level` 0 the top, `count` the level's order count; `future` reads `GLBX.MDP3`'s `mbp-10`; `option` none. Off the tape, `depth` also takes `ticks` and `levels` (each 1 to 1000, else 400 `bad_ask` naming the word and its raw value): with `ticks` each symbol's book is summed by price onto rows of `ticks` ticks (`step` the row's width, `peak` null), `levels` keeping that many best rows a side; `levels` alone keeps the first `levels` rows a side as sent; a `hold=` read folds each frame. A live `depth` also takes `by_order` (`0` or `1`, else 400 `bad_ask`; on a read without `hold` 400 `bad_ask`): `1` routes to the first provider whose book the kernel builds order by order, passing over each other as `builds no <class> book by order`, and none left is the read's refusal. Such a book, unfolded, carries after each side's live rows the levels emptied since its last frame, `size` 0 and `count` 0, every row's `peak` its largest size since that frame. Each row's `confirmed` (ns, the newest instant the source stood behind the level) and `feed` (`behind`, `stale` or `lost`; null where live) are the kernel's, null on stored and polled reads. `extended` (`0` or `1`) is a plugin's sliced depth stream's word, with `every` and `ticks`: a level that left a full side's window (its provider's `levels`) frames on after its side's live rows at its last size and `confirmed`, until restated, crossed, 10 minutes old, a lost book or a `shut`; a read naming it is 400 `bad_ask` A live crypto `depth` also takes `composite` (`0` or `1`, else 400 `bad_ask`; on a read without `hold`, on another class, or beside `provider`, `by_order=1`, `extended=1` or `from` 400 `bad_ask`): `1` sums the live book of every provider the hub routes the item's `depth` to, each pinned and never delayed (one that does not list it, is off or refuses passed over; none joined the first one's refusal), into one frame at most each 100 ms, answered as provider `composite` with no `scope`: rows on the same side and price summed (`size`, `count` where every row states one, `refilled` add; `largest` max, `oldest` min, `confirmed` and the instants newest, `feed` worst, `suspect` if any), `peak` and `step` null, no price converted, a crossed pair kept crossed; a provider's book is in the frame until `lost` (a `stale` one stays, its rows `stale`), and while none is in it every held book frames on `lost`; every provider's book ended lapses the read. Each composite row's `venues` names the summed providers and `missing` the joined ones not in the frame (null where none), comma-separated ids in routing order; both null on one provider's book. |
//! | `GET /get/chains?symbols=&expiry=&dte=&strikes=&right=&at=&store_only=&…` | an underlying's option chain: each contract's quote and figures in the window its words pick. `chains` (`option`, every provider, an `equity:` or `index:` underlying read as its options; `future_option` below): a row per contract under its `underlying` (`chains_schema` `underlying, provider?, snapshot_dt` (when its source answered the snapshot, or the past instant the source dates it: what `at` cuts on and `from`/`to` select, each row's `ts` staying the vendor's quote time), a `ChainRow`'s fields, then the eleven figures below), with the metadata's `expiries`, `spot` (the underlying, absent where the provider states none) and `feed` (which of the provider's feeds quoted them, the key-and-secret venue's `opra` or `indicative`, a delayed, sampled feed, not the market, Yahoo's `delayed`, OPRA 15 minutes late; absent for a provider with one real-time feed or a held snapshot), `delay_s` (a delayed feed's seconds late, its provider's declared delay, Yahoo's 900; absent where none is stated), JSON objects keyed by the item's echo (`{"equity:SPY":[{expiry, root, dte, …}]}`, `{"equity:SPY":"501.25"}`, `{"equity:SPY":"indicative"}`), a key absent where unknown: each contract's columns (`taji_brokerage::read::chain_fields`) `contract, root, expiry, strike, right, listed, tradable, ts, last_ts, facts, multiplier, bid, ask, mid, last, spot, volume, open_interest, bid_size, ask_size, last_size, iv, bid_iv, ask_iv, delta, gamma, theta, vega, rho, theo, std_dev, breakeven, p_itm, p_otm, p_be, p_itm_iv, p_otm_iv, p_be_iv, p_be_short_iv, computed` (`listed` false for a row outside the ask's strikes, read only to price a held leg; `spot` the underlying at the snapshot, a column as well as the metadata; `bid_iv` and `ask_iv` σ solved from the bid and from the ask, always Taji's and named in `computed`; `theo` and `std_dev` the refresh-token venue's `TheoreticalValue` and `StandardDeviation`, `std_dev` σ√t, the underlying's one-standard-deviation move to expiry as a fraction of its price, `breakeven` the underlying's price at expiry where a position opened at the mid breaks even (the vendor's where it states one, else strike ± `mid` and named in `computed`), `p_itm`, `p_otm`, `p_be` and the same three `_iv` its `Probability*` per contract (`_iv` off implied volatility, the rest historical), `p_be_short_iv` the chance a short position profits, `1 - p_be_iv`; that venue's own figures ride its streams (the ticket's legs), while its REST chain rows (`quotes/{symbols}` sends no greeks) are modelled and name every figure in `computed`; a figure is the vendor's unless named in `computed`: Black-76 for an option on a future (`spot` the future's price), Black-Scholes-Merton for any other, at the row's IV (or IV solved from the mid, then `theo` is the mid), rate 4.34% (the 3-month Treasury bill on 2026-11-25), no dividends, no early-exercise premium but an American option's `theo` (an equity option's unless the vendor says otherwise) never below intrinsic, to 16:00 ET on expiry (09:30 on an `am` settlement), at `spot`, its `p_*` the `_iv` three and `p_be_short_iv` alone, and nothing where there is no spot or σ, nor on a VIX row, which is not modelled; an index's option quoted since the index shut (16:10 ET, 13:00 on an early close; every row with no `ts` read then, but not a series settled at the next open, which no longer trades) is priced instead at the underlying put-call parity implies, the median over the five strikes nearest the money of the nearest expiry quoting a call and a put at one, which `spot` then states, the vendor's IV and the figures off it dropped, and with no such strike, or on a streamed line, it has none; `computed` a list of names, empty when none, never held), `contract` the OCC-21 id (`SPXW261016P05700000`), `root` its series, `facts` the contract's JSON (`taji_brokerage::facts::Facts` but `multiplier`, its own column: `{ticks, spread_ticks, expiry, last_trade_at, first_notice, settlement, style, expiry_type, qty_step, min_qty}`, a ladder `[{from, increment}]`), Taji's table under what the vendor states, decimals as text, a figure neither states null (an adjusted root's `multiplier`), Yahoo's `bid` or `ask` of 0 null (no book), `ts` null on a listing with no quote and on every Yahoo row (Yahoo states no quote time), and `last_ts` the last print's vendor time where the vendor dates only that (Yahoo's `lastTradeDate`), null where it states none; `expiries` each `(expiry, root)` the rows list (on `strikes=0`, the provider's listing) `{expiry, root, settlement, expiry_type, dte, atm_strike}`, derived, `atm_strike` the strike nearest `spot` (the lower on a tie; absent with no spot). A row's figures are Taji's, nullable decimals computed from the row and the snapshot's `spot` (null where an input is; percents ×100) and never held: `intrinsic`, `time_value` (`mid` − `intrinsic`, at least 0), `to_breakeven_pct` (of `breakeven`), `distance` and `distance_pct` (from `spot`), `spread_pct` (of the mid), `bid_yield_pct` and `ask_yield_pct` (of `spot`) with `bid_yield_ann_pct` and `ask_yield_ann_pct` (× 365 / `dte`, null at 0), `iv_spread` (`ask_iv` − `bid_iv`). Its words: `expiry`, `expiry_from`, `expiry_to` (`YYYY-MM-DD`) or `dte`, `dte_from`, `dte_to` (whole days from today in New York, `dte=0` today's expiry), the two kinds 400 together, neither the next 60 days; `period` (`this_week`, `this_month`, `next_30_days`, `next_45_days`, `next_90_days`, `next_month`, `next_quarter`: the finder's words) for either, 400 beside one; `root` (`SPXW`; absent every root of the underlying, `SPX` both `SPX` and `SPXW`); `strikes` a count (default 20, centred on `spot`; with no spot the first of each expiry; `0` the listing: no rows, `expiries` every `(expiry, root)` the provider lists in the window (`atm_strike` absent, `settlement` and `expiry_type` where the listing states them), `spot` where it states one) or `all`; `right` `call`\|`put`; `strike_min` and `strike_max` (prices) and `strike_pct` (within that percent of `spot`, or `<below>:<above>` percents; unapplied with no spot) keep the strikes inside them, which `strikes` then counts nearest `spot`; `strike_sd` (a positive number, `strikes` then defaulting to `all`) keeps each `(expiry, root)`'s strikes within that many × `spot` × the at-the-money `std_dev` (the call's, else the put's) of `spot`, the group whole with no spot or `std_dev`; `spread_pct` (`<lo>:<hi>`, percent of the mid, inclusive, either end empty, `!` first keeping the outside) drops every row outside it and every row with no spread, all three applied after the read; `dte_from=0` alone is every listed expiry. `chains` with `at` is the held snapshots of `at`'s New York day up to it, with `store_only` alone today's through now, a part per snapshot, a page 5,000 rows in whole snapshots, a session day no file holds a 409 gap as `get/bars`' `fetch_first`, and so is today where `store_only` reads through now over shut days alone and holds none; `from` (unix seconds, with either) starts there instead of the day's start, a clamped page's next at its last part's `through_utc`, one past the day an empty answer; without either the chain now, and `from` 400. The refresh-token venue and the metered source ask once per root (`chain::roots_of`; the venue under its index symbol, `$SPX.X`, `$SPXW.X`, the metered source its parent, `SPXW.OPT`); the venue quotes the rows where at most 500. The other venues ask each expiry concurrently, strikes cut before quoting; an expiry the vendor refused is a `warnings` line, the read refused only when every expiry is. A chain the vendor served with rows is held as served, appended to its New York day under `chains:<provider>:<UNDERLYING>` stamped at its read, what a backtest's `chains` reads as of an instant. The refresh-token venue's `future_option` chain (`symbols` a dated future, `future:NQZ26`) is a part whose `rows` hold one `{rows, count}` off the v2 symbol search `C=FO&R=<symbol>`, each row `{symbol, root, underlying, right, strike, expiry_utc, expiration_type, facts, min_move}` (`symbol` the contract as the venue spells it, `facts.multiplier` its `PointValue`, `min_move` the vendor's), `count` what the vendor answered, never claimed whole. The metered source's (`option`) is the `Chain`'s listings off `OPRA.PILLAR` `definition` on the newest complete session this key is licensed for |
//! | `GET /get/corporate_actions?symbols=&from=&to=&limit=&at=` | splits, dividends and other corporate actions, by symbol or the market's. The key-and-secret venue's (`equity`; five years at most, 31 days without `symbols`): only the vendor's `complete` rows, cash and stock dividends `DVCA` and `DVSE`, splits `SPLF` or `SPLR`, spin-offs `SOFF` (`symbol` the parent, `new_symbol` the child), mergers `MRGR` (`symbol` the acquiree, `new_symbol` the acquirer, `amount` cash per share, `ratio_from`/`ratio_to` acquiree and acquirer shares, an id per merger kind), renames `CHAN` (`symbol` the old, `new_symbol` the new; a rename both asked symbols find is one row) and worthless removals `WRTH`, `knowable_utc` the end of the `ex_date`, else `effective_date`, else process date, or the fetch, the earlier, the vendor stating no declaration. An unpinned read is the union of every linked provider's rows on (symbol, `caev`, `ex_date`) exactly, a key the walk's first stating it, each row naming its `provider` (two vendors a day apart show twice), a symbol the walk refused or left pending asked of every one, the first answering it its part; a now-only provider joins only a span reaching now; `name` and `primary` off `listings` (the embedded FinanceDatabase table of US-listed equities and ETFs): a listed symbol's name and `true`, else both null; none at a past `at`. Its providers are asked in rank |
//! | `GET /get/news?symbols=&from=&to=&limit=&at=` | news stories, by symbol or the market's. `news` asks the linked providers in rank, an unpinned read the union of every linked one's stories, one row per story (one canonical `url`, or one headline folded to lower-case words on one UTC date of `published_utc`, the walk's first keeping its row whole), each naming its `provider` (`source` the publisher), newest first, cut to `limit` after the union (a clamped page takes only stories inside its span and keeps its oldest), `news` without `symbols` the market's feed (two providers' alone). The key-and-secret venue's (`equity`): a row per story, `knowable_utc` its `updated_at` |
//! | `GET /get/screener?class=&scan=&list=&limit=&where=&sort_by=&…` | the movers and scans of a class: one row per symbol a list ranks (`limit` a top-N, never `clamped`). `screener` also takes the kernel's own `where` (tests `<figure>.gt.<n>` or `<figure>.lt.<n>`, comma-joined, a figure one of `last`, `change`, `change_pct`, `volume`, `trade_count`; a row without the figure fails) and `sort_by` (`symbol` or a figure, then `.asc`, the default, or `.desc`; empty values last, ties in the served order), run over the rows served after `limit` and asked of no provider. `scan` is a few providers' alone and `filter` a gateway venue's. The key-and-secret venue's (`equity`, `crypto`; `limit` the top n, 50 at most, 100 for `most_actives`): a row per mover, `rank` from 1 within its list, `list` the list (`gainers`, `losers`, and on `equity` `most_actives`, by volume or, with `sort=TRADES`, by trades); its `scan` (`gainers`, `losers`, `most_actives`; absent, all three) picks one list and its `sort` (`VOLUME`, `TRADES`, beside `most_actives` alone) ranks the most actives, which `list=share_volume_leaders` and `list=trade_count_leaders` ask by name. `list=<provider>:<slug>` asks a list that provider names among its own, passed over by every other provider and refused naming its slugs where it names no such slug; it takes no `market`. The agentic venue's the `scan` named, else every saved scan, a row per match, `rank` from 1 within its scan, the scan's columns. The OAuth venue's (`equity`; `scan` an index, `$SPX`, `$DJI`, `$COMPX`, `NYSE`, `NASDAQ`, `OTCBB`, `INDEX_ALL`, `EQUITY_ALL` (default), `OPTION_ALL`, `OPTION_PUT`, `OPTION_CALL`; `sort` `VOLUME`, `TRADES`, `PERCENT_CHANGE_UP`, `PERCENT_CHANGE_DOWN` and `frequency` 0, 1, 5, 10, 30, 60 minutes, its alone) a row per mover, `rank` from 0 as sent, the vendor's percent `change` in `change_pct` |
//! | `GET /get/fundamentals?symbols=&kind=&at=` | a company's fundamentals: one `kind` of table. `kind` is required, one of `income`, `balance`, `cash_flow`, `ratios`, `analyst`, `short_interest`, `short_volume`, `float` (absent or another word 400 `bad_ask`), and routes to the providers whose `data/coverage` `kinds` name it. `fundamentals` rows carry the kernel's figures, computed over the rows left after the `at` cut, each only where no provider asked states it and each row the kernel makes naming `taji` its `provider`: `growth_pct` on every `income`, `balance` and `cash_flow` row but a `ttm` row and `net_margin` (the change on the same line one year back by period end, `annual` or `quarterly`, percent to four places, null where there is none or it is zero), a cost line, an outflow (`purchase_of_property_plant_and_equipment`, `purchase_of_business`, `repurchase_of_stock`, `dividends_paid`, `common_dividends_paid`) and `treasury_stock` negative whichever source states them, a `ttm` row per `income` and `cash_flow` line (the sum of its four newest discrete quarters where their fiscal quarters are consecutive, none over a gap, the newest quarter's end, `fiscal_year` and `fiscal_quarter`, `knowable_utc` the latest of the four; a line the join fills, below, summed over its joined quarters; a provider's own trailing-twelve-month row is served as stated, over filled quarters too), the lines a period leaves out (`gross_profit`, `total_liabilities`, `total_debt`, `net_debt`, `free_cash_flow`, each `knowable_utc` the latest of its inputs), an `income` line `net_margin` (`unit` `percent`, net income over revenue where both are held, `knowable_utc` the later of the two) and an `analyst` line `target_upside` (`unit` `percent`, a held `target_price` against the latest quote `last`, the pinned provider's on a pinned read; none at a past `at` or where that quote read refuses or answers none). `kind=ratios` is the answering provider's own ratios as stated and, for each line it states none of, the kernel's off its statements: `ttm` rows off the newest `ttm` income and cash-flow periods and the newest quarter's balance, `gross_margin`, `operating_margin`, `net_margin`, `return_on_equity` and `return_on_assets` in percent, `current_ratio` and `debt_to_equity`; and, where the filings source states the cover page's `shares_outstanding` (a `snapshot` row per cover date) and a daily-bars read answers, `snapshot` rows ending at the close's day: `market_cap` (the shares at the cover date's raw close, carried to the cut by split-adjusted closes), `pe` and `price_to_free_cash_flow` (none over a non-positive figure), `price_to_sales`, `pb` and `enterprise_value`, closes read at the cut so a past `at` sees none after it; each `knowable_utc` the latest of its inputs. Every `fundamentals` answer holds only the asked `kind`'s rows. Each row names its `provider`; unpinned, an `income`, `balance` or `cash_flow` line its provider does not state fills, in place of the kernel's row, from the first provider in rank stating it on the nearest period ending within 31 days (a tie none) in the same `unit` (a money line's ISO 4217 code, lower case: `usd`, `jpy`; the reporting currency, never converted), naming that provider; `ratios` never joins, and a ratio across currencies is null. The agentic venue's (equity) by `kind`: `analyst` one `target_price` row (the mean target, `usd`, `snapshot`, `knowable_utc` the ratings' `updated_at`), `float` one `float` row (`shares`, `snapshot`, `knowable_utc` the fetch; `shares_outstanding` is never float), every other `kind` not served. The OAuth venue's (`equity`) the vendor's `fundamental` block as `ratios` snapshot lines, `marketCap` and `sharesOutstanding` left out (their unit unmeasured) |
//! | `GET /get/earnings?symbols=&from=&to=&limit=&at=` | earnings dates and results, by symbol or the market's. The typed row (`symbol, knowable_utc, report_date, timing, fiscal_year, fiscal_period, eps_estimate, eps_actual, eps_surprise, eps_surprise_pct, revenue_estimate, revenue_actual, revenue_surprise, revenue_surprise_pct, verified, provider, revenue_estimate_provider, revenue_actual_provider, name, primary`; `timing` `bmo`\|`amc`, `fiscal_period` `Q<quarter>`; `name` and `primary` off `listings` (the embedded FinanceDatabase table of US-listed equities and ETFs): a listed symbol's name and `true`, else both null; none at a past `at`; `provider` the row's, each `revenue_*_provider` its figure's: unpinned, the union of every linked provider's rows on (symbol, `report_date` within 2 days), a key the walk's first stating it, a symbol the walk refused or left pending asked of every one, and each revenue figure the first in its own order to state that report's (`revenue_estimate` the realtime-socket source's then the keyless source's; `revenue_actual` the former's row of the date, else the filings source's then the keyless source's quarterly statement revenue on the first report after its quarter's end within 95 days, an actual only on a report dated by the read's instant; each provider's rows cut at it; a surprise is the provider's own where it states one, else the kernel's off its estimate and actual, a `revenue_surprise` only one provider's pair's; at now, off what the store holds, a provider holding none `pending` while it is read behind, unless `wait`), its last 8 quarters, dated ones only, a `from` before the first answered from it, the span before held by none, and without `symbols` the market's calendar over `[from, to)`, one call per 31-day window, no reach claimed, joined so beside the keyless source's market calendar alone (no statement is read: a week is hundreds of symbols) |
//! | `GET /get/filings?symbols=&forms=&items=&period=&text=&from=&to=&limit=&at=` | a filer's SEC filings index: one row per accession. `equity`, the filings source's alone, through its Python package: newest first, `limit` per symbol, `knowable_utc` its acceptance, `title` the primary document's description, `url` the filing's index page, `flags` its 8-K items `4.02` and `5.02`, `event_kind` `corporate` (an 8-K without `2.02`, `event_title` its first item's name) or `earnings` (a 10-Q, a 10-K or a `2.02` 8-K, `event_title` its fiscal quarter), `event_id` the corporate one's accession or the earnings one's `<cik>:<title>`, none on a `text` search, `snippet_*` a `text` search's match in each of its 10 newest hits' documents, an unknown symbol no rows; `symbols` or `text` (text without symbols searches every company's filings) |
//! | `GET /get/filing_sections?accession=&section=&at=` | one filing's sections and text, and what changed from the filer's prior filing of the form: one row per section, by `accession`, with `section`. On its `taji_brokerage::reference` schema with `accession` and `knowable_utc` (SEC's acceptance), `class` absent `equity`: the filings source's alone |
//! | `GET /get/insider_trades?symbols=&insider=&kinds=&roles=&min_value=&from=&to=&limit=&at=` | Form 3, 4 and 5 transactions: one row per Table I or II line. On its `taji_brokerage::reference` schema with `accession` and `knowable_utc` (SEC's acceptance), `class` absent `equity`: the filings source's alone |
//! | `GET /get/holdings?symbols=&filer=&quarter=&quarters=&limit=&at=` | 13F-HR holdings: one row per position of a filer's quarter. On its `taji_brokerage::reference` schema with `accession` and `knowable_utc` (SEC's acceptance), `class` absent `equity`: the filings source's alone |
//! | `GET /get/ownership_stakes?symbols=&forms=&from=&to=&limit=&at=` | Schedule 13D and 13G stakes: one row per reporting person. On its `taji_brokerage::reference` schema with `accession` and `knowable_utc` (SEC's acceptance), `class` absent `equity`: the filings source's alone |
//! | `GET /get/executive_comp?symbols=&from=&to=&at=` | the proxy statement's summary compensation table: one row per executive and fiscal year. On its `taji_brokerage::reference` schema with `accession` and `knowable_utc` (SEC's acceptance), `class` absent `equity`: the filings source's alone |
//! | `GET /get/political_trades?symbols=&politician=&kinds=&from=&to=&limit=&at=` | trades members of Congress disclosed: one row per trade, its amount the disclosed range. On its `taji_brokerage::reference` schema with `politician` and `knowable_utc` (the disclosure's), `class` absent `equity`, `symbols` optional (the feed's without it), each row naming its `source` |
//! | `GET /get/estimates?symbols=&period=&at=` | analysts' consensus as it stands: one row per symbol, fiscal period and line (`revenue`, `eps`, `ebitda`, `ebit`, `net_income`), its `low`, `mean` and `high` and how many analysts it is of. `symbols` required; `period` `annual` or `quarterly`, both without it, another word 400 `bad_ask`. On its `taji_brokerage::reference` schema with `knowable_utc`, by `period`, then `period_end_date`, then line, `unit` null where the provider does not say, each row naming its `provider`; reused until the next session |
//! | `GET /get/ratings?symbols=&from=&to=&limit=&at=` | analysts' rating and price target changes: one row per firm's action (`upgrade`, `downgrade`, `initiate`, `maintain`, `reiterate`, null on a target alone), newest first. On its `taji_brokerage::reference` schema with `firm` and `knowable_utc`, `class` absent `equity`, `symbols` optional (the market's latest without it), each row naming its `provider`; reused for 300 s |
//! | `GET /get/transcripts?symbols=&call=&at=` | a company's earnings calls: without `call` the list of them, newest first, `turn`, `speaker` and `text` null; with `call=2025Q3` (a fiscal year and quarter) that call, one row per speaker's turn, in order. `symbols` is one item, required; more than one, or a `call` of another shape, is 400 `bad_ask`. On its `taji_brokerage::reference` schema with `fiscal_year`, `fiscal_quarter` and `knowable_utc`, each row naming its `provider`; reused for 300 s |
//! | `GET /get/search?search=&exact=&first=&symbols=&exchanges=&contracts=&members=&lists=&limit=&at=&…` | symbols and roots by text, else the members of a symbol list or of whole exchanges, or a future root's dated contracts. `class` is not required (a listing's is `equity`, or `future` with `contracts`). A `search` is stored like any other, as a range under `from`/`to`, else a now answer reused for 300 s, and a `search` with no text answers a JSON 200 carrying `product`, `class`, `provider`, `source` (`"cache"` when no vendor was asked, else the provider) and `fetched_at_utc`. `search` with no `provider` lists first, each a row with `provider` `store`, what this device charts: the store's series of the class holding the search case-blind, exact then prefix then the rest, the first 25, then each provider's rows not already listed (case-blind, an index's `$` aside), a row naming another class dropped; with nothing linked serving the search they are the answer, and with none held the refusal stands. `search` with text reads `listings` then `contracts` before any vendor; with no `class` it asks every class at once, one read: one batch of every class's rows, ranked exact symbol first (an `index` above the rest on that tie), then a prefix, then the rest, an `index` row's `symbol` spelled with its `$` (`$SPX`), every row's `mic` the ISO 10383 MIC its `exchange` names (`NASDAQ` and `XNAS` are `XNAS`, `NYSE Arca` `ARCX`, `CBOT` `XCBT`; `taji_trading::hub::reference::VENUES`), `null` where the kernel names none, a class nothing linked searches left out, and a class that has not answered in 1.3 s left out of that answer; none answering with a class still out is 504 `timeout`, else the first refusal that is not `not_served`, else equity's. `exact=1` (with text, without `provider`) keeps only the rows whose symbol is the text, case-blind and an index's `$` aside, off `listings`, `contracts` and the store, no vendor asked and every class waited for (an import resolving `NASDAQ:NDX`); none is 200 with no rows. Without `first` a search adds the other linked providers' rows, waiting up to 1 s on them, a late or refusing one adding nothing; `first=1` (with text) asks them all at once and answers off the first to answer, adding none of the others' rows, a class out at 300 ms left out: the window draws it, then adds the full read's rows. `search` with no `search` text lists (`symbols` or `exchanges`, comma lists, `contracts`, a future root, or `members` or `lists` alone, one required, else 400; `limit`; `from`/`to` with `contracts` alone, else 400; those words beside text, or `criteria` and `projection` without it, 400): the members of the listing in its order, `{rows: [{symbol, exchange, name, tradable, expiry, facts}]}`, `facts` what the vendor states (`Facts`, as `instrument` rows carry it), `expiry` `null` and `facts` `{}` for an equity; an equity list the store's `listings` hold whole (every symbol asked, or a row on the exchanges) is answered from them, `source` `"listings"`, `provider` `null`, else the key-and-secret venue's tradable `/v2/assets`. `members=<list id>` (the refresh-token venue's, equity) is a v2 symbol list's members in its order (`SP500`, `NDQ/100`, `CHSEM`; ids case-blind), the list's own index left out, `tradable` `null`, an unknown id 400; `lists=<text>` the lists whose id or name holds the text, case-blind, `all` every one, each `{symbol, name, kind: "list", category, subcategory, path, tradable: false, expiry: null, facts: {}}`, `symbol` the id `members` takes. `contracts=<root>` (class `future` where none is named) is the root's dated contracts, `expiry` `YYYY-MM-DD`, at now each `dte` the whole days to it from New York's date, led by the provider's own continuous row (its spelling: `@MNQ`, `MNQ.c.0`; `expiry` `null`, `tradable` `false`, never orderable): a point off the refresh-token venue's v2 search `C=FU&R=<root>` and its symbol details, each row its `instrument` row; with `from`/`to` the metered source's (`fetch_first`) union of the contracts `GLBX.MDP3` `definition` lists for the parent (`MNQ.FUT`) in the range, each its first definition `{ts_utc, knowable, symbol, exchange, name, tradable, expiry, facts, instrument_id}`, `knowable` (= `ts_utc`) its listing day's `ts_recv`, `symbol` the vendor's raw symbol (`MNQZ5`), `facts` `{ticks, multiplier}` off `min_price_increment` and `unit_of_measure_qty`. The agentic venue's a row per hit of its three lists. The refresh-token venue's on `crypto` (`search` a case-blind substring, empty for every pair) a row per vendor crypto pair name; on `equity` (`search`, `criteria`) a row per hit of the vendor's v2 suggest (the first 25 stocks), or with `criteria` (`N=…&C=…`, escaped in the query) its v2 search, its `Category` the class. The OAuth venue's (`equity`) a row per listing, symbol matches first, or one `projection` (its alone: `symbol_search`, `symbol_regex`, `desc_search`, `desc_regex`, `search`, `fundamental`) |
//! | `GET /get/statistics?symbols=&from=&to=&limit=&kind=&period=&at=&after=` | a venue's published statistics: settlement, open interest, session high and low, auction prints (a point `statistics`' `limit` a top-N, never `clamped`). Each row names its `provider`; an unpinned read is the union of every linked provider's rows on (symbol, `stat`), each stat whole over the span off the walk's first stating or deriving it, a ratio or rank only off its own provider's figures. `after` (`YYYY-MM-DD`) adds each symbol's `implied_move`: one provider's latest chain snapshot by the read's instant (the pinned one, else the walk's first; a past read sees only held snapshots), its at-the-money call and put `mid` on the first expiry after `after` over the snapshot's spot, a fraction, `ts_init` the snapshot's time and `ts_ref` that expiry, served where that provider serves no `statistics`, `delayed` with `delay_s` as a quote row's where that snapshot's feed is delayed; a snapshot with no spot or no two-sided quote at the money is a `missing` entry naming why, never a zero. `kind` (`stats`, `hv`, `iv`, `fee_rate`, `histogram`) and `period` are a gateway venue's. The metered source's (`equity` off `XNAS.ITCH`, `future` `GLBX.MDP3`, `option` `OPRA.PILLAR`; metered) a row per dbn `StatMsg` whose `stat_type` has a `stat` word (`open`, `indicative`, `settlement`, `low`, `high`, `cleared_volume`, `open_interest`, `close`, and on `XNAS` `luld_upper` and `luld_lower`), `update_action` `new` or `delete`; the key-and-secret venue's `equity` off `/v2/stocks/auctions` on `sip` (free) a row per opening (`stat: "auction_open"`) or closing (`"auction_close"`) print, a session without an auction no row |
//! | `GET /get/imbalance?symbols=&from=&to=&limit=&at=` | the auction imbalance a venue publishes before an open or close. The metered source's (`equity` off `XNAS.ITCH`; metered) a row per dbn `ImbalanceMsg`, `indicative_price` its `cont_book_clr_price`, `auction_price` its `auct_interest_clr_price`, `imbalance_qty` its `total_imbalance_qty`, `side` `buy`, `sell` or `none`, `auction` `open`, `close`, `halt` or `other` |
//! | `GET /get/status?symbols=&from=&to=&limit=&at=` | each item's trading state as the venue publishes it: halts, pauses, resumptions (a point `status`' `limit` a top-N, never `clamped`); a gateway venue's and the realtime-socket source's are now-only |
//! | `GET /get/instrument?symbols=&from=&to=&cusip=&at=` | what one instrument allows an order: tick, point value, quantity step and minimum, tradability, halt (`limit` a top-N, never `clamped`). A row per instrument the provider lists, a symbol it does not list passed to the next provider: the refresh-token venue (`equity`, `index`, `future`, `option`) off its v3 symbol details, `tick_size` `PriceFormat.Increment` (under an `IncrementStyle` of `Schedule` the lowest rung, its rungs `tick_schedule`), `multiplier` `PriceFormat.PointValue`; the key-and-secret venue `equity` off the day-held `/v2/assets` row, no vendor call, and `crypto` off one `/v2/assets/{pair}` call (the slash sent `%2F`), its increments and flags; the agentic venue `equity` off `get_equity_tradability` on the grant's agentic account and `crypto` off `get_currency_pairs` (`BTC-USD`); the OAuth venue (`equity`; `cusip`, its alone, reads by CUSIP) the listing, every tick, step and tradability `null` (the vendor states none). A `parent:` item (`parent:MNQ.FUT`) is the root's listing: the refresh-token venue's point (the `contracts` listing's rows), or with `from`/`to` (the metered source's alone, at most a year apart) its `definition` history (metered, `fetch_first`), a row per definition, `knowable_utc` its `ts_recv`. Every row states `trades_as`, the item an order on it names (an instrument's own `item`; `null` where none is stated), and `until`, the last New York date that holds (an instrument's expiry, else `null`). A front-rank `continuous:` item (`@NQ`, `NQ1!`, `NQ.c.0`) is one row trading as the contract its provider states now: the refresh-token venue's `Underlying` through that contract's `ExpirationDate`, the metered source's symbology mapping holding the day through its `valid_to` less a day, the OAuth venue's quoted contract through its `futureExpirationDate`, the keyless source's `underlyingSymbol` through its `expireDate`; the store reuses it to the next Globex open; a later rank (`NQ2!`, `NQ.c.1`) is 400 `bad_ask` before any provider is asked; a `parent:` without `from`/`to` is the metered source's symbology, which is no definition and answers no row; a parent is every listed contract and spread, `symbol` each one's raw symbol; a dated `future:` is a dated contract, the others' and never the metered source's |
//! | `GET /get/details?symbols=&at=` | one instrument's identity, profile, contract and key statistics, off the linked sources' `instrument` and `fundamentals`. One row on the `details` schema in Taji's words whichever providers are linked (`kind` one of `stock`, `etf`, `fund`, `index`, `future`, `option`, `future_option`, `crypto`, `forex`, `bond`, an equity's only where a source states the difference; `exchange` the common word, `ARCA` read `AMEX` and `BATS` `CBOE`; `sector` and `industry` in the source's own taxonomy): each linked source's own answers are read in parallel through the cache, per column the first stated in the hub's ranking for the class and the column's group wins (`engine/crates/taji-trading/src/hub/details.rs`), `knowable_utc` the latest of theirs; `sources` names the provider of each non-null column; a figure's field metadata states its `unit` (`usd`, `shares`, `price`, `ratio` or `percent`); none answering is the 501 `not_served` naming each skipped and why, and a named `provider` is asked alone |
//! | `GET /get/index_daily?symbols=&from=&to=&at=` | the daily SPX, VIX, VIX1D and VVIX history: one row per index and day. Its items are `index:$SPX`, `index:$VIX`, `index:$VIX1D` and `index:$VVIX`, `symbols` and `from` required; rows on the `taji_brokerage::reference` `index_daily` schema `symbol, ts_utc, open?, high?, low?, close, knowable_utc`: `ts_utc` the day's midnight stamp, a close and, where the source states them, the open, high and low (Cboe's SPX and VVIX files are close-only), no volume. The keyless Cboe source (`cboe-daily`, `plugins/cboe-daily/README.md`) serves it: one GET of a symbol's whole history CSV per released day, no key, a row knowable 28 hours (100,800 s) after its midnight stamp, so an `at` read holds only the rows known by then; a span with `to` is held as a range |
//! | `GET /get/constituents?symbols=&limit=` | an index's or a fund's members: one row per member, largest `weight` first, then by symbol. `symbols` is one `index:` item or a fund's `equity:` item, else 400 `bad_ask` (`at`, `from` and `to` are 400: the source states today's members only); an index no linked source states, a stock that is no fund and a fund of no US-listed holding are 501 `not_served`, naming each source skipped and why. `limit` is the largest by weight, or the first by symbol where the source states none (1 to 10,000; every member without it), and the members past it are not quoted. Rows on the `taji_brokerage::reference` `constituents` schema `symbol, name?, sector?, industry?, weight?, last?, change?, change_pct?, delayed?, knowable_utc, sources`: `weight` a percent of the index or fund as the member source states it, null where it states none; `sector` and `industry` from `listings`; `last`, `change`, `change_pct` and `delayed` from one now `quotes` read of the members, null where none answers. The hub joins them (`taji_trading::hub::constituents`); the keyless SSGA fund-holdings source serves `index:$SPX` and its own funds, first in rank |
//! | `GET /get/{bars,trades,option_flow,quotes,depth,chains,corporate_actions,news,screener,fundamentals,earnings,filings,filing_sections,insider_trades,holdings,ownership_stakes,executive_comp,political_trades,estimates,ratings,transcripts,search,statistics,imbalance,status,instrument,details,index_daily,constituents}?class=&provider=&refresh=&wait=&calc=` | the rules every data product shares, beside its own row: it takes `class`, `provider`, `refresh`, `wait`, `calc` and the words its `takes` names (`data-products.json`). `calc`, on any `get/<product>` but `indicators`, is sums, each a column the answer gains (the `GET /get/calc` row); one over the rows of a page cut at `cursor` is 422 `too_many_rows`. `class` (`equity`, `index`, `future`, `option`, `crypto`, `future_option`, `forex`) only on a read of no `symbols`, required but on `search` (a listing's is `equity`, or `future` with `contracts`), the SEC forms, `political_trades` and `ratings` (`equity`) and `ipos` (none), and beside `symbols` 400 `bad_ask`: each item names its own kind. An item is `kind:text` (`taji_brokerage::Subject`), split on its first `:`, the kind one of the seven classes, `continuous` (a continuous future, its root upper case and a `.c.` roll lower case however typed: `continuous:es.C.0` is `continuous:ES.c.0`; `continuous:@ES`, `continuous:ES1!`), `parent` (a root's every contract, `parent:ES.FUT`), `spread` (`spread:buy:1:<OCC>,sell:1:<OCC>`, each `buy:`/`sell:` item after it one of its 1-4 option legs; bars and quotes take 2-4 and refuse one leg 400 naming its `option:`) or `series` (`series:GDP`); an index is `index:SPX`, `index:$SPX`, `index:SPX.X` or `index:$SPX.X`, all `$SPX`; a bare item (400 naming `equity:<it>`), an unknown kind (400 listing the kinds), text its kind refuses (`equity:$SPX`; `future:@ES`, naming `continuous:`; `future:ESZ6`, naming `future:ESZ26`) and a leg with no spread before it are 400 before any provider is asked; one read mixes kinds, each item read as its own class, the parts in the asked order; a `future_option` symbol is `<dated future> <C\|P><strike>`, `NQZ26 C30750`, and on a gateway venue a trading class off the root's its third token, `CLZ26 C80 LO`, the two-token spelling of such a contract refused naming it; the refresh-token venue refuses the token. `provider` (optional; a provider word or an account handle off `link.accounts`), `refresh` (`0`\|`1`), `wait` (`0`\|`1`: a joined read answers only once every candidate is read, never `pending`); a word it does not take, a word its `requires` names missing (`data-products.json`: `get/<product> needs <word>`, or `needs one of <a>, <b>`, before any provider is asked), an unknown `class`, an unknown `provider`, or a malformed filter or bars word (`right=sideways`, `session` on daily bars) is 400. Every product keyed by a symbol (`bars`, `chains` by its underlyings, `quotes`, `trades`, `option_flow` by its underlyings, `depth`, `statistics`, `imbalance`, `status`, `instrument`, `details`, `fundamentals`, `filings`, `index_daily`, `constituents`, and `news`, `earnings`, `corporate_actions` (splits), `insider_trades`, `holdings`, `ownership_stakes`, `executive_comp` and `political_trades`, the market's without it) takes `symbols`, a comma list of items (`symbol` is 400 on every product); one item is a list of one (an item named twice read once, an empty item 400); A product takes only the items `taji_brokerage::read::takes` admits, else 400: `chains` an `equity:`, `index:` or dated `future:` underlying, `option_flow` an `equity:` or `index:` one; `series:` only `get/series`; `spread:` `bars` and `quotes`; `continuous:` `bars`, `trades`, `quotes`, `depth`, `statistics` and `imbalance`; `parent:` `instrument`, `search`, `statistics` and `imbalance` (on `bars`, `trades`, `quotes` and `depth` its rows would name no contract). Each part's `symbol` and each `missing` entry's echo the item as `kind:key` (`future:ESZ26`, `index:$SPX`, `continuous:ES.c.0`); its rows name the key (`ESZ26`, `$SPX`), as the store keys the series. A reference row naming a symbol (`instrument`, `details`, `fundamentals`, `corporate_actions`, `earnings`, `insider_trades`, `holdings`, `ownership_stakes`, `executive_comp`, `political_trades`, `ipos`, `screener`) names it again as `item` beside its `symbol`, an item of the kind the vendor states for the row, else of the part's class, never of its spelling, null only where `symbol` is (a screener row may carry `EXCHANGE:SYMBOL` and a type, some sources' an asset type: the row names its own kind); a row no class names is left out, its symbol listed under the part's `summary` as `unnamed`. `bars`, `chains`, `quotes`, `trades`, `option_flow`, `series`, `instrument`, `search`, `details`, `fundamentals`, `news`, `corporate_actions`, `earnings`, `filings`, `screener`, `statistics`, `imbalance`, `status` and `depth`, each but with `hold`, answer 200 `application/vnd.apache.arrow.stream`, one IPC stream of one batch, the symbols' rows in the asked order, an empty answer a zero-row batch of its schema (its own row names it; `taji_brokerage::reference`'s are the reference products'; prices, sizes and volumes `Decimal128(38,10)`, instants `Timestamp(µs, UTC)` (a reference row's `Int64` UTC seconds, a tick row's `ts_event` and `ts_init` `Int64` ns), a calendar date `Date32`). Its schema metadata, each a string: `source` a JSON object by item (as echoed), each its part's `source` word (`store` or `vendor`), an array of them in part order where several parts served it; `provider` alike, each its part's provider id (`null` for a custom dataset's part); `cursor` on a clamped page, an empty one included, absent on the last; any product's `summary`, a JSON object by symbol (`""` for a part with none) of the part's figures that are not rows, a key absent where no part states one; and `missing` beside served rows, a JSON array of `{product, symbol, timeframe, error, status}`, `status` and `error` that symbol's own refusal (a `ReadError` body below); its own row names any more. Every symbol missing is the first entry's refusal, its status and its body, plus `missing` beside it, every entry. `cursor` is the one paging word: a span product's `limit` (default 5,000, max 10,000) is a page that ends on a whole second, and a clamped page's metadata names `cursor`, read as the `?cursor=<id>` row says; a point product's `limit` (`screener`, `instrument`, a point `statistics` or `status`) is a top-N and its answer is never `clamped`. The provider is the one named, else the linked ones in `hub::source`'s rank, `link.prefer.products[product]` first, then `link.prefer.data[class]`, each one whose source reads the product for the class (`plugins/<provider>/src/source.rs` `READS`, `data/coverage` `reads`) and takes every word the ask carries: a word only some providers take (their `WORDS`, `data/coverage` `more`; the product's own row names them) routes to one of them; a `continuous:` item spelled `<ROOT>.c.<n>` and a `parent:` item on `bars`, `trades`, `quotes`, `depth`, `statistics` and `imbalance` are the metered source's alone (its own symbology), another continuous spelling (`@ES`, `ES1!`) its vendor's own symbol; a value the first lacks passes to the next, 400 only when named or when none takes it, and a named provider that does not take it is `not_served`; an unnamed metered provider that would have to buy is passed over for a free one. Cache-first: every answer the hub fetches is written to the store under the provider that gave it (but ticks and `depth` read through, identical asks in flight at once sharing one vendor call). A RANGE product (`bars`, `corporate_actions`, `earnings`, `news`, `statistics`, `imbalance`) grows one series per (provider, class, symbol, product): a covered ask is the cache, a partial one fetches only the uncovered head or tail (`bars`: each gap against the intervals held) and a restated overlap refetches and replaces the whole span (`bars`: the ask's span alone), rows of a session still running (`bars`: a bar still forming) are answered and never stored, and a vendor refusal on a partial hit answers the stored part with the refusal under `error`; they take `from`/`to` (an instant: epoch seconds, RFC 3339 with `Z` or an offset, a fraction floored, or a `YYYY-MM-DD` New York session date; `to` defaulting through now, `now + 1`, so a row stamped in now's own second is in, or with `at` through `at`'s, `at + 1`), `at` (an instant alike) and `limit` (default 5,000, max 10,000) and answer typed rows, a clamped page its `cursor`. `from`/`to` are `[from, to)` on a row's own stamp, but a plugin product's read with no `from` answers the rows of its newest instant at or before `to`, a `marks` product's the day before `to`; a written plugin's product with `store_only=1` asks no process: each item's rows as its last read under the same words served them, the newest 10,000, those within `from` and `to` and, with `at`, knowable by it, `source` `store` (its version's throw does not reach them), 409 `fetch_first` for an item no read served; a `YYYY-MM-DD` is a New York session date, `to` the next day's start so the date is whole, a daily-or-coarser `bars` ask, `earnings`, `corporate_actions` and `ipos` reading both at UTC midnight because their rows are stamped at their date's midnight (UTC, or a venue's New York, inside that UTC day); a market calendar (`earnings` or `corporate_actions` without `symbols`, `ipos`) spans 31 days at most, else 400; `at` is inclusive, a row knowable at `at` is in; `chains` held snapshots are the one `[from, to]`. Every other ask (a range product without a span or off a provider that holds no history included) is a NOW ask, its stored answer served again while reusable (`chains`, `status` and `imbalance` 5 s, `screener` 1 min, `instrument`, `statistics`, `news` and `corporate_actions` 5 min, every other, and every one off a metered provider, until the next session opens) unless `refresh=1`; a now answer is appended to its history; a past `at` on a now-only provider answers the newest stored at or before it, else `not_served`; `limit` cuts its rows, a top-N. `instrument`, `search`, `details`, `fundamentals`, `news`, `corporate_actions`, `filings` and `screener` take `at` (an instant, as `bars`' `at`; `to` defaults to it, but on a `news` or `corporate_actions` span, whose `to` bounds the events) and answer rows on their `taji_brokerage::reference` schemas, each with `symbol` (`news` and `filings` `symbols`, a list) and `knowable_utc` (UTC seconds: when the row became knowable, a filing's acceptance, a definition's receipt or a story's last update, else the fetch), a row leaving only once `knowable_utc` is at or before `at` (else the read's instant), a field the vendor does not state `null`; a provider that holds no history (each on `search`, `details` and `screener`, all but the realtime-socket source and the metered source on `instrument`, all but the realtime-socket source on `fundamentals`, a gateway, an OAuth and the agentic venue on `corporate_actions`) asked at an `at`, or a span-less `to`, over a minute past answers the newest it stored at or before it, else is skipped, its `not_served` reason `<product> is now-only on <provider>; nothing stored at <at>`, and no `not_served` reason is empty. `statistics`, `imbalance`, `status` and `depth` take `at` alike and answer rows on their `taji_brokerage::reference` schemas, each with `symbol` (a one-instrument body's the asked one), `ts_event` (the venue's instant) and `ts_init` (`Int64` ns: when the source received it, a metered source's `ts_recv`, else when the source makes it known, a gateway venue's volatility bar the end of its New York date, a realtime-socket source's settlement the end of its session's), a row leaving only once `ts_init` is at or before `at`; they ask the providers serving them in rank. 409 `fetch_first` when a named metered provider would have to buy that span: `fetch` it; 501 `{error: "not_served", product, class, skipped, reason}` when no linked provider serves the ask, `skipped` every linked one passed over and `reason` why, `"<provider>: <why>; …"`. Every refusal of a data read is one `ReadError` body `{error: <code>, reason, …}` at its own status, the body a `missing` entry's `error` carries: 400 `bad_ask` or `lookahead` `{at, to}`, 402 `budget` `{scope, spent_usd, budget_usd, quote_usd}`, 404 `not_listed` `{symbol}`, 409 `fetch_first` `{provider, from, to, gaps, quote_usd}`, 410 `cursor_expired`, 422 `not_linked` or `no_replay` `{provider}`, 429 `rate_limited` `{provider, rest_after}` (the not-before epoch second, else `null`), 202 `pending` `{provider}` only on a joined read's error part (that provider's figures read behind it, framed `changed get/<product>` when they land), 501 `not_served` `{product, class, skipped: [{provider, reason}]}`, 502 `vendor` `{provider}`, 504 `timeout` `{after_s}`, and 500 `unknowable` for rows the kernel cannot cut at `at` (no `knowable_utc` or `ts_init`: its defect, never a pass). Answered on the connection thread, never on the app's |
//! | `GET /read/data/datasets` | 200 `Datasets` — every dataset this device holds, bought and registered alike, newest first, off the store's catalog, each by its `origin` (`provider` or `custom`) |
//! | `GET /read/data/coverage` | 200 `Coverage` — where each source serves and where each venue trades, UNLINKED ones too (so it can also say which link is missing): one row per provider × instrument class and one per venue × class, rendered as `docs/reference/coverage/README.md` and `docs/reference/coverage/<provider>.md`. A measured cell no doc measures is `null`, never a plausible value |
//! | `GET /read/data/coverage/<class>` | 200 `ClassCoverage` — how far back each read reaches for the class, one row per (product, granularity) any provider serves: bars at `D` and `1m` off the source rows' `depth`, every other product off the sources' `READS`, one no provider holds a past of `today`. `sources` are the linked providers, `extend` the unlinked; nothing is chosen. An unknown class is 404 |
//! | `GET /describe/data/coverage` | 200 `Line` — one clause per class: `equity · bars/D 2016→ ×2 · …`, `not measured` where `from` is null, `none linked` with no source |
//! | `GET /read/data/hub` | 200 `Upstreams` — the open vendor upstreams, one row each. ONE upstream per (provider, symbol, timeframe) however many readers want it. Empty until something subscribes. `/describe/data/hub` gives the line |
//! | `GET /read/data/liveness` | 200 `Liveness` — whether the feed is up, folded off those rows, and `down` `[{provider, reason, reopen}]` each linked provider whose source is down, whatever class it reads, else whose option is down (`link.data`'s `options`), as a bars `status` names it. Staleness is the reader's subtraction, not a word chosen here. `/describe/data/liveness` gives the line |
//! | `GET /read/data/freshness[/<class>]` | 200 `Freshness` — what each linked source's live path CAN give, per class and product off its `READS` `Live` side and `plugins/<provider>/src/offer.rs` `FRESH`: the key-and-secret venue's `lag_s` is 900 on equities and options unless its `link.venues.<id>.tier` is `atp` (`why` saying so), a metered source's 0, present on a `plan` tier alone, the agentic venue's 1 (a twice-a-second poll), the refresh-token venue's 0, keyless Yahoo's 600 on futures quotes and trades. `delays` `{<source>: [{class, lag_s}]}` is, per source, each class whose least `lag_s` over its products is 60 or more, in `rows`' class order; a source within the minute on every class is absent. Nothing linked is `rows: []`, `delays: {}`; nothing is chosen (`prefer_set {kind: data}` is). `data/liveness` is the feed now; this is the ceiling. `/describe` is one clause per class |
//! | `GET /read/data/panels` | 200 `Panels` — what a provider's page in Connections lists, off the routing `docs/reference/coverage/panels.md` states. `/describe` is how many panels each provider feeds |
//! | `GET /read/data/cache` | 200 `Cache` — what this device keeps, folded each call off the store's bar catalog: one row per handle. Nothing fills toward a target yet: `fetch` grows a range. |
//! | `GET /read/recorder` | 200 `Recordings` — what the recorder keeps with no window: at each US equities session close the whole chain of every symbol on any watchlist, in a position or a plugin that is on names (`record`: GEX's watched symbols, its last list kept across restarts), read once that day off the first provider serving it, a refusal not asked again; a subscription to each `store = true` product of shape `values` a layer of any Desk's layouts binds, on its pane's symbol; and the tape: of each item `recorder_tape` (a JSON array, `["equity:SPY"]`) in `ui/settings` names, and of the symbol of each pane of any Desk, active or shelved, holding a layer whose product reads `depth` or `trades` `live` and is no `values` product, its `quotes`, `depth` (the whole book) and `trades` streamed live (no delayed plan) and unbilled (a provider that bills for its stream refused unopened, a plugin's process admitted): its quotes and prints folded into a row a second while the feed is live and kept fifteen rows at a time, rows older than `recorder_tape_days` (default 30) pruned at the first pass and each close, with the flow store's recorded UTC days before it, then its oldest recorded days until it fits `recorder_tape_gb`, bought spans never; its book's changed levels each 100 ms and its prints sealed a minute at a time into the flow store (`<store root>/flow.db`), a run ending where the feed is not live, its provider changes or it stalls, read back by `get/depth`' `tape=<width>` and `get/trades`' `tape=ticks`. Per row its provider, the New York date of its first row held and the rows held; a tape stream lists a row per provider holding it and one where it is refused (`refused` the reason) or its provider holds no row yet, and an entry that is no item `refused` `not an item`. A `depth` row is what the flow store holds: per provider its first recorded instant's New York date and the rows of its 100 ms tier. `tape_bytes` is the tape's row text, uncompressed, `flow_bytes` the flow store's recorded bodies, compressed (`bytes` the whole store on disk), `tape_days` the days kept and `tape_gb` `recorder_tape_gb` (default 20), the gigabytes of recorded books and prints kept across symbols. `recorder_off` `true` in `ui/settings` stops all three; the answer is `off: true` and still lists what is held, a product's `provider` `null` where it holds no rows; a flip of it is read at the next poll and framed `changed recorder` |
//! | `GET /held?product=&symbols=` | 200 `Held` — every series the store holds of that product, one entry each (`product` required, `bars` or `chains`; `symbols` a comma list of items as a read's, `equity:AAPL`, else all), a span the vendor answered empty included, a chain's one span per New York day it holds a file for; no `product`, another `product`, or another word, 400 |
//! | `GET /get/{bars,chains,news,corporate_actions,statistics,imbalance,status,depth,trades,option_flow,quotes}?cursor=<id>` | the next page of the clamped `get/bars`, `get/chains`, `get/news` (with or without `symbols`), `get/corporate_actions`, `get/statistics`, `get/imbalance`, `get/status`, `get/depth` or `get/series` read, or `get/trades`, `get/quotes` or `get/option_flow` span, that minted `id`, answered as that read answers, its metadata's `cursor` while more remain (a word beside `cursor` 400, a cursor of another product 400); a cursor reads once, 64 are held (the least recent dropped) and one unread 60 s is gone: 410 `cursor_expired` |
//! | `GET /get/{quotes,depth,chains,trades,option_flow,status,imbalance}?hold=<ms>` | streams instead (`hold` 100..60000 ms). It takes `symbols` (a list), `from` (a replay, the metered source alone), `expiry`, `right`, `strike_min` and `strike_max` (`chains`), each only where the provider declares it, else `not_served` `does not take from` (or the chain's word) for each provider, so no provider replays `chains` or `option_flow`, and `session` (as a `stream`'s below: required of an equity's `quotes`, `trades` and `depth`, keeping on `quotes` and `trades` an equity's ticks in that session) and `limit` (default one frame per symbol on `quotes` and `depth`, which restate their whole state, 100 on `chains`, one strike a row, `trades`, `option_flow`, `status` and `imbalance`, max 1000) and nothing else, attaches to the hub's one upstream per (provider, class, product, symbol) (`hub::stream`), and answers 200 at `limit` frames or `ms`, market closed included: one Arrow batch on the product's `get` schema (a zero-row one when nothing came), each source's frame mapped as its `get` maps it, a `quotes` frame a quote or a trade no quote of its symbol follows (an index streams trades only), its row the symbol's newest book beside its newest print with the day figures, a `trades` frame one print, an `option_flow` frame one print classed as a span's, a `depth` frame its symbol's whole book, the metadata `provider`, `source` (`{<symbol>: "live"}`) and, where any lapsed, `lapsed`; none is stored; `lapsed` the words of an upstream that ended or whose source is shut for its hours, a list's each symbol's as `<symbol>: <reason>` joined by `; `; refused as the reads are, `not_served` adding `reason` per provider skipped, plus 422 `{error: "no_replay", provider}` for a `from` outside the metered source's last 24 hours. The key-and-secret venue's live rows ride the socket its bars do and carry the answering `feed`: a correction (`T: "c"`) is priced at `cp`/`cs`, a cancel or error (`T: "x"`) no row; equity `status` a halt, pause or resumption (`action` the status code, `reason` the reason code, `is_trading` false on `H`, `P` and `2` and true on `T` and `3`) and a limit-up/limit-down band (a row stating none); crypto (`feed` `us`) `depth` a frame per `orderbooks` message, the book folded so far, whole, as `get/depth` maps it; option `feed` `opra`, else `indicative`, one subscribe per contract. The realtime-socket source's live rows (a class whose `link.data.<id>.tier` is `realtime` or `delayed`, the latter 15 minutes late, `delayed: true`) off the socket's elements (`client-python` `websocket/models/models.py`): `trades` (`T`, `XT`) `TradeTick`s, `quotes` (`Q`, `XQ`) `QuoteTick`s and an index `V`'s `val` a `TradeTick`; equity `status` off `LULD` and equity `imbalance` off `NOI` as `get` maps them, `ts_init` the second after receipt; an upstream the plan refuses lapses with the vendor's status `message`. Its 1m bars reach `/ws/market` on a `realtime` class alone, closed off `AM`/`XA` and forming off `A`/`XAS` folded into the minute; a key real-time refuses lapses them. The OAuth venue's on `quotes` (not `index`) and `depth` (`equity` off `NYSE_BOOK` and `NASDAQ_BOOK`, `option` off `OPTIONS_BOOK`) off the streamer's content with its numbered fields named (its client library's `streaming.py`), a level-one quote the whole quote so far (the vendor sends changes alone) as its two ticks, `halted` off `SECURITY_STATUS` as `securityStatus`, a book frame its levels as `get/depth` maps them, `ts_init` its receipt; its equity and future 1m bars reach `/ws/market` closed, one per `CHART_*` frame |
//! | `GET /get/series?symbols=&from=&to=&limit=` | registered tables (`verb/data/register`), each a `series:<table>[@<n>]` item (the newest version, else `n`; another kind, or `names`, 400), as `series_schema` rows, one a value of each row's columns, in `knowable` then `timestamp` order: those knowable by `to` (default now) and from `from`, no `from` the last `limit` (default 5,000, max 10,000) per table; a span past `limit` pages like a range, each page whole `knowable` seconds, its metadata `cursor`; `to` is exclusive on `knowable`, `at` inclusive; a table not registered a `missing` entry `bad_ask`; another word 400 |
//! | `GET /get/economic?from=&to=&at=&releases=&countries=&provider=` | the economic calendar of the first linked source to answer one, best first, dated in `[from, to)` (`from` and `to` read as `get/earnings` reads them, both required, a span of at most 31 New York days, else 400), as `economic` rows in `knowable_utc` then table order: every calendar row, `event` Taji's `<release>.<event>` on a headline US event (`cpi.mom`, `headline` true, `title` its own name `CPI MoM`), else `<country lower>.<slug of the source's name>` (`title` the name without its `*`); `name` the calendar source's raw, `country` its code (`EU` kept), `time_utc` and `knowable_utc` its instant, `date` that instant's New York date, `period` its `For` (`Oct`, `Q3`) as the period's first day, a week's (`Oct/10`) as the day it names, `actual`, `estimate`, `prior` and `prior_revised_from` the calendar source's: where it says what they measure, in `unit` (a headline event's own, else `percent` or `count`, whole) to `decimals` places, else as stated with both null, `values` its provider word, `verdict` `beat`\|`miss`\|`inline` of `actual` against `estimate` (lower is better for CPI, PCE, PPI, the unemployment rate and jobless claims, higher for payrolls, GDP and retail sales), null for any other event or a missing figure. With the series source linked a headline row's `actual`, `prior`, `prior_revised_from`, `period`, `unit`, `decimals`, `series` and `transform` (`lin`\|`chg`\|`pch`\|`pc1`) are the series source's at the release's own vintage (`actual` and `period` null where it has not landed), `values` the series source's provider word, `estimate` still the calendar source's; a headline release the calendar source dates gains a row of each event it leaves out, and one the series source dates on a day the calendar source lists none of its events is a row of each event with null `time_utc`, knowable when its New York day ends, `name` the series source's release name (never the FOMC decision). `at` (an instant, read as `get/earnings` reads it; a future one is now) answers what was knowable then: calendar rows after it listed with null figures, the series source's values at the newest vintage on or before `at`'s New York date, the day before for a series whose release that day is not yet knowable; `releases` a comma list of release keys (`data/coverage`'s `economic.releases`; an unknown key 400) keeps the US headline rows of those alone; `countries` a comma list of two-letter codes (any case; every one where absent). The page's metadata `providers` names its parts' providers (the calendar source's word then the series source's, the series source's alone where the calendar source is off, unlinked or failing); neither is stored. `provider=<either word>` pins one part: that provider's rows alone, the other not asked (the series source: the US headline rows, dated and valued by it), another provider 501 `not_served`, one unlinked or off 422 `not_linked`. Neither read is 501 `not_served` saying the calendar source is off or not linked, as it stands, and the series source's key missing; the calendar source failing without the series source its refusal; another word 400 |
//! | `GET /get/ipos?from=&to=&at=` | The market's IPOs listing in `[from, to)` (both required, read as `get/earnings` reads them, 31 days at most; `class` 400), as `ipos` rows by listing day, unpinned the union of the providers' on the symbol alone (an offering postponed to another `listing_date` is one row, the first provider's), each naming its `provider`: `status` `filed`\|`expected`\|`priced`\|`withdrawn`\|`postponed`, else null; now-only, an offering known when first fetched, so a past `at` or `to` is refused 501 `not_served` unless held |
//! | `GET /get/calc?calc=&at=` | figures over no product's rows, a slider's: 200 one Arrow row holding the sums of `calc` alone (required; none names a product bare, as the row has no symbol). `at` is the instant the reads under it are as of; another word 400 `bad_ask`. `calc` here and on every `get/<product>` but `indicators`, a plugin's included, is `name = formula`, more joined by `;` (`docs/reference/wire.md` Sums), each a nullable `Float64` column, its field metadata `calc` the formula asked and `unit` what it counts, absent with none. Names, columns and units are judged before anything is read, 400 `bad_ask` naming the sum and the character, as `calc` beside `cursor` is. The other reads a sum names are made as they are asked alone, each once and those that wait on no other at the same time, as of the asking read's `at` (a bracketed one that names a later `at` is 400 `lookahead`), each charged to the budgets it is charged to alone and refused where it is refused alone; the first refused is the whole answer's refusal. `provider` then names every read's by item, `follows` is a JSON array of the items whose quotes a sum read, a read's `lapsed` is the answer's, and every read's written plugin is marked and its words told in `x-taji-untrusted` as if read alone |
//! | `GET /get/indicators?chart=&binding=&from=&to=` | one binding's rows as the `indicators` stream on `/ws/market` frames them: 200 one Arrow IPC batch, `start_dt` as `get/bars` types it, then one nullable `Float64` per output named by it in output order (null where it drew nothing; none for a custom with no plot, whose rows are `start_dt` alone), then one nullable `UInt8` palette slot per painted output, `<output>:color`, then per painted fill k, `fill:<k>`, each with field metadata `of` (`<output>` or `fill:<k>`): row i's index into that output's or fill's `colors` (a fill quad between rows i−1 and i takes row i's), null where nothing draws (its output's value null, a script's slot not an integer or past its palette); a script's computed output or fill (`computed`) has a non-null `UInt32` there instead, the row's colour as `0xRRGGBBAA`, 0 where it has none. Colours are lowercase words: `accent`, `up`, `down`, `#rrggbb`, `#rrggbbaa`, or empty for the window's palette. Each output's field metadata: `kind` one of `line`, `line_breaks`, `step`, `step_breaks`, `step_diamonds`, `histogram`, `cross`, `area`, `area_breaks`, `columns`, `circles` (the plot styles), or a script's `char`, `arrow`, `candle`, `bar`, `bgcolor`, `barcolor` or `marker`; `title`; `color`, a painted output's slot 0; `colors`, a painted output's palette as a JSON array of words; `width` `1`..`4`; `line` `solid`\|`dashed`\|`dotted`; `price_line` `true`\|`false`, a line across the pane at the last value; `offset`, bars the plot draws late, omitted when 0; `bridge` `true`, only on every output of a `calc` binding with `calc_closes` true (its line joins across the nulls); `visible` `false`, only when hidden (its slot column stays); `char` and `at`, a `char` plot's glyph and where it draws; `shape` and `at`, a `marker`'s shape (`triangle-up`\|`triangle-down`\|`circle`) and `above`\|`below` its bar; `computed` `true`, a script's computed colour; `unit`, a script plot's, one of a card value's units, absent where it states none. Schema metadata: `name` (the legend's short name), `definition` (`name@version`, empty for a registered column), `pane` `overlay`\|`subplot`, `legend` as JSON `[{text, key?}]` (the inputs the legend prints after the name, `key` the param a number or word reads, numbers as the legend prints them, the source word what `source` reads: a field word, or `<name>: <title>` for another indicator's plot), `levels` as JSON `[{title?, value, color, line, visible?: false}]` (`title` the definition's, omitted where the definition names none; `line` `solid`\|`dashed`\|`dotted`), `fills` as JSON `[{between: {plots: [a, b]} \| {levels: [a, b]} \| {plot_at: [a, value]} \| {level_at: [a, value]}, title, colors, alpha, computed?: true, visible?: false}]` over plot or level indexes (`plot_at` and `level_at` run from a plot or a level to a constant, a hidden helper line, and have no row of their own; `title` the paint's for a painted fill, else `Background`; `colors` its palette, else its one colour; drawn at its plots' offset), `show` as JSON `{values, inputs, scale_labels, lines, boxes, labels, tables, interval}` (the Style tab's switches; `interval` false where the binding's visibility excludes the chart's interval, never its `calc`), and `precision` (`0`..`8`), `fault`, `origin` and `calc` when set, `provider`, a script reading `data.product`, as JSON `[id]` the providers its reads were answered by, sorted, present while one names any, and `drawings`, a custom's drawings and tables now (or Pivot Points', its levels' lines and labels), only while it holds one: JSON `{"lines": [{x1, y1, x2, y2, color, width, style, extend}], "labels": [{x, y, text, yloc, color, style, textcolor, size, textalign, tooltip}], "boxes": [{left, top, right, bottom, border_color, border_width, border_style, extend, bg, text, text_color, text_size, text_halign, text_valign}], "polylines": [{points: [[x, y]], curved, closed, line_color, fill_color, line_style, line_width}], "tables": [{position, columns, rows, bg, frame, frame_width, border, cells: [{column, row, text, color, bg, halign, size}]}], "cards": [{position, pill: {text, tone} \| null, caption, estimate, values: [{label, value, unit, signed}]}], "bars": {caption, unit, signed, estimate, categories: [{label, sub, value}]}, "first", "last"}`, keys in that order, every x UTC seconds (a script's bar index served as its bar's time, past the last bar as the last bar's time plus the last bar spacing per bar ahead, before the first bar as the first bar's time less the first bar spacing per bar before) and y a price, null for na; a drawing with an x off the series (past the last bar or before the first) also carries `off`, per such x by its key (a polyline's by point index from `"0"`) its bars off, positive past the last bar and negative before the first, a time's on the same spacing, counted from the bar whose time `last` or `first` is, each present while an `off` counts from it; widths `1`..`4`, a line's `style` `solid`\|`dashed`\|`dotted`\|`arrow_left`\|`arrow_right`\|`arrow_both` (a head at x1, x2 or both), `extend` `none`\|`left`\|`right`\|`both`, a label's `yloc` `price`\|`abovebar`\|`belowbar` (on its bar's high or low, y unread), its `style` the `label.style_*` word without the prefix, sizes `auto`\|`tiny`\|`small`\|`normal`\|`large`\|`huge`, a box's `text_valign` `top`\|`center`\|`bottom`, a border, bg, line or fill colour null for none; each kind in creation order, at most its cap plus 5 (the definition's `max_lines`, `max_labels`, `max_boxes`, `max_polylines`, 50 by default: past cap + 5 the oldest go down to the cap), tables one per `position` in the order `top_left`, `top_center`, `top_right`, `middle_left`, `middle_center`, `middle_right`, `bottom_left`, `bottom_center`, `bottom_right`, cells by row then column from 0, `halign` `left`\|`center`\|`right`, `size` `tiny`\|`small`\|`normal`\|`large`\|`huge`, `bg`, `frame` and `border` a colour or null, `frame_width` the frame's px outside the cells (0 draws none); `cards` and `bars` each present only while the instance holds one: a card sits at a table's `position` (one table or one card each, the newest wins), `cards` in the same order, `pill` null for none, `tone` `positive`\|`negative`\|`neutral`, `caption` `""` and `estimate` and `signed` `false` where unset, 1 to 12 `values` (`unit` `price`\|`usd`\|`shares`\|`contracts`\|`ratio`\|`percent`\|`count`, the window formats the number from it); `bars` one signed bar panel for a binding of `pane: "own"` with no plot, 1 to 50 `categories` in order (`sub` `""` where unset), a `value` NaN or infinite served null (no bar), neither kind with an x; every slice carries the whole set as of its last row, a tick's changes undone at the next tick; a `calc` binding carries its calc series' drawings, moved by that series' ticks alone, each x the lane served off that series placed on the chart's bars (on the chart bar at its time, else its bars off the chart's first or last bar on that end's spacing), `first` and `last` the chart's. Every look field is the definition's under the binding's `params.style`, which is no part of what it computes: a style edit resends the binding whole and recomputes nothing. `fault` why a binding computes nothing, JSON `{kind?, message, at?, line?, column?}`: a custom definition's script `kind` `threw`, `budget` (`message` `ran past its budget (<n> fuel …)`), `memory` (`memory past 4 MiB`, or `too many indicator instances (<N>)` past the kernel's count of them) or `compile` (the compiler's first error, or a stored AssemblyScript version's `<name>@<N> is AssemblyScript, which Taji no longer runs: rewrite it in Rust (docs/indicators/sdk.md)`, with no `line`), `at` the UTC seconds of the bar it faulted on, `line` and `column` its place in the source, each absent where unknown; a refusal its `message` alone (a setting refused, such as `source` on a def that reads none; a `source` naming no indicator or plot on its pane, a cycle, or a source that faulted; a `calc` below the chart's interval, on a frozen pane or beside a plot `source`; a custom definition's bad params), its rows then empty until its version, params, source or series change, `origin` the UTC seconds (decimal) it computes from (no row before the first bar at or after it), `calc` the interval word it computes on (also the legend's last entry, key `calc`), `repaints` `true` on a `calc` binding with `calc_closes` off, `yours` `true` on a Desk custom's binding (`origin: yours`, written on this Desk, whoever typed it; its `definition` the custom's `name@N`; the `agent` token's read of it is marked, listed in the `origin` of the agent's next order's approval); with `calc`, `calc_closes` true (the default) a row holds the newest closed `calc` bar's value only on the chart bar whose close closes that bar and on the first chart bar, null elsewhere, `calc_closes` false the newest `calc` bar closed by that chart bar's close (the live bar the forming `calc` row, history forward-filled), bar ends from the symbol's calendar. A plugin layer's binding (a `definition` `<plugin>.<word>`, its `[[ui.layers]]` row) computes nothing: its batch is `start_dt` alone with no row, its schema metadata `name` its label, `definition` its id, `pane` `overlay`, plus `reads`, JSON `[{product, query}]`, the product read its window draws (`query` `symbols=<the chart's item>` then `&<word>=<value>` per word of the product, sorted, defaults filled; `params.style` enters none), and `shader`, its declared shader path, absent with none; on a chart drawn off time (Renko, Kagi, line break, point and figure, range) its `fault` is `a plugin layer draws on time charts only`, and with its plugin disabled or not installed `<plugin> is not enabled`, `reads` then absent. `chart` is `desk/<id>/chart[/<pane>]` on the active Desk (bare only with one chart pane), `binding` a `chart/indicators` row's `id`, `from`/`to` UTC seconds or RFC 3339, each optional and inclusive. 400 `bad_ask` without `chart` or `binding` or for a bad bound, 404 `not_listed` for a chart no Desk has, 404 `no_binding` for a binding the pane does not hold or a chart off the active Desk |
//! | `GET /read/options/payoff?symbols=&qty=&net=&what_if=&greek=&provider=` | `symbols` one `spread:` item of 1 to 4 legs of one expiry, a lone contract one leg (`spread:buy:1:<OCC>`; another item, `option:` included, or `legs`, 400), priced as a `spread:` quote, or with `provider` off one read of that provider's chain on the legs' expiry (its refusals `presets`'; 409 `no_source` where the chain quotes a leg no bid and ask): 200 `PricedSpread`. `net` the signed per-share price the payoff is bought at (default the mid; a credit negative), `qty` combos (default 1), `what_if` `days:iv_shift_pct,…` (each leg `days` later at its IV plus `iv_shift_pct` points, floored at zero; default `5:0,0:10,0:-10`, Time +5d, IV +10%, IV −10%; `none` none), `greek` (`delta`\|`gamma`\|`theta`\|`vega`\|`rho`) adds that greek's curve at `payoff.current`'s points. The model is the chain's (`GET /get/chains`) at each leg's IV, at `spot`, probabilities lognormal at the legs' mean IV under its 4.34% drift; its members are empty and `null` with no spot, a leg's IV or a leg's model (VIX). `delayed` and `delay_s` as a quote row's: whether the legs' feed runs late, so every figure does, and by how many seconds. 400 a word it does not take or a malformed one, 409 `no_source` where nothing quotes the legs, `no_multiplier`, 400 `bad_ask` for legs of two expiries or two settlements (SPX at the open, SPXW at the close); 409 `no_multiplier` where the legs state no multiplier |
//! | `GET /read/options/presets?symbols=&expiry=&width=&provider=` | 33 ready-made setups: 200 `Presets`. Bare, `PresetList`, each template's `legs` `[{right, side, ratio, offset}]` (`right` `null` the shares, `offset` in widths from the strike nearest spot). With `symbols` (one symbol; more is 400 `bad_ask`) one chain read (`expiry`, else the listed expiry nearest 30 days within 60) lays each on it, on the one root listing the most contracts that day, `width` listed strikes a width (default 2): `LaidPresets`, each preset a `LaidPreset`; a setup holding shares (Covered Call, Covered Put, Protective Put) has `legs`, `net` and `payoff` `null` and `note` why: a draft holds no shares, and its options alone are another position; `legs` `null` and `note` where the chain lists no strike that far out. 409 `no_spot`; 404 `no_expiry` where the chain lists no expiry to build on, 502 `no_chain` where no chain answers |
//! | `GET /read/options/finder?symbols=&period=&expiry_from=&expiry_to=&range=&types=&volume=&width=&moneyness=&symmetric=&spread_pct=&strikes=&limit=&provider=` | the Strategy finder over one chain read (`strikes` per expiry, default 30, `all`): each finder preset laid at every strike and width of every expiry in `period` (`this_week`, `this_month`, `next_30_days`, `next_45_days`, `next_90_days`, `next_month` (default), `next_quarter`, each from today in New York) or `expiry_from`/`expiry_to`, kept where every leg is quoted with an IV and inside `volume` `lo:hi`, `width` `lo:hi` strikes (default 1:5), `moneyness` (`otm,atm,itm`: the centre strike's, `atm` the strike nearest spot, else as the first leg's right reads it), `symmetric` (`1`: gaps between the strikes read the same both ways) and `spread_pct` `lo:hi` (the legs' mean (ask − bid) ÷ mid, percent); either end of a `lo:hi` may be empty. 200 `Finding`: at most 20,000 priced (`capped` past it), the `limit` best (default 60, at most 200) by `expected_payoff`, then reward/risk, expiry, type and formula; `range` `lo:hi` percent from spot, default `5:10`. 400 a bad word, `period or expiry_from/expiry_to, not both`; 409 `no_spot` |
//! | `GET /read/options/surface?symbols=&expiries=&dte_to=&strikes=&provider=` | one underlying's volatility and volume off one chain read (`dte_from=0`, `dte_to` default 500, past the 1Y tenor, `strikes` default 60): 200 `VolatilitySurface`, `smiles` per `expiries` (a comma list; default the listed expiry nearest 30 days); volume and IV history are not served: no vendor serves them by strike. 409 `no_spot` |
//! | `POST /fetch` | `Fetching`, `{desk_id, product?, …}`, answering 200 `Fetched` or Arrow: `product` (default `bars`) any `get/<product>` word but `option_flow` (400 `bad_ask`: `get/option_flow` reads it, and a metered source answers `fetch_first`), and for any but `bars` the rest of the body is that read's query words (each item naming its kind, `class` beside `symbols` 400); the desk must exist, the ask goes through the same cache path as the read with buying allowed, and it answers the read's body (`symbols` is one item, and `quotes` and `trades` answer Arrow as their `get` does, priced as the sum of the parts; `chains` `ChainAnswer`; any other a `VendorRow`). The provider that would answer prices it first — a metered one by its own quote for the windows it would fetch, a free one, a point or a covered span at 0 — and it is held as bars are (402 `budget`); `dry_run` answers 200 `PricedProduct`; a bought quote is a pull in `pulls.db`, which `spent` sums with the bars'. For `bars`: `{desk_id, symbols, timeframe: "1m"\|"5m"\|"30m"\|"1h"\|"4h"\|"D", from, to?, provider?, dry_run?, adjustment?}` — `symbols` one item (`equity:AAPL`, `continuous:ES.c.0`; `parent:` and `series:` 400), `from`/`to` an instant as a read's, `to` defaulting to and clamped at through now, `now + 1`, as a read's (a bar opening in now's second is forming, never stored), `adjustment` `raw`\|`split`\|`split-spinoff`\|`split-dividend-spinoff`, default the named provider's own basis as `get/bars` takes it (`raw` for a metered source and for a `continuous:` or `parent:` item it reads by symbology), else `split-spinoff`. A cached dataset covering the range on that adjustment, from the named provider when one is and any else, answers 200 `CachedBars` and charges nothing; else the named provider (a provider word or an account handle), else `link.prefer.products[product]`, else `link.prefer.data[class]`, else the cheapest linked one prices it, and the price is held to the device's `data_budget` (the sum of `cost_usd` over the pull log plus the cost above it is 402 `budget`, `ReadError`'s as a read's: `{provider, spent_usd, budget_usd, quote_usd, reason}`, `reason` saying `ui_open` with `form: "budget"` opens Taji's window to raise it). `dry_run` answers 200 `PricedBars` (every `*_usd` on a data read and `/fetch` is a decimal string, `"0.25"`, `null` where unpriced); a fetch writes `dataset_id` into the store and answers 200 `BoughtBars`, a rate limit's `rest_after` the bars then being what is stored and the rest askable from that instant; a vendor's no-bars answer for the range is that 200 with `rows: 0`, the range recorded as fetched with none, which a run reads as that symbol having no bars (a 5xx, transport or auth failure records nothing). 400 a bad field or a range `DataRequest` refuses, 404 `{"error": "desk"}` for no such desk, 404 `no linked provider serves <request>` with each linked provider's reason, 422 `not_linked` for a provider that is not linked (the `reason` says what to pass), 501 `not_served` for one that cannot serve the request, 404 `not_listed` `{symbol}` for a symbol the vendor does not list (as `get/bars`), 502 the vendor's words. Answered on the connection thread, synchronous, one fetch at a time per call: a long `1m` range takes minutes |
//! | `POST /verb/data/register` | `Registration`: the agent's own data, declared. `path` is a `.csv` (header row, the FIRST column an RFC 3339 or epoch-seconds timestamp, the rest numbers) or a `.parquet`, 64 MiB at most; Taji copies its rows into the store (a `file` verbatim), `series:<name>@<N>` its `dataset_id`. The same bytes under the same declaration (`available`, `kind`, the value columns kept) as the newest version answer that version's id; changed bytes, rule, columns or kind under the name are the next `version`, which is what `series:<name>` then reads; `sha256` stays the file's own. `available` is REQUIRED for `bars` and `series` and has no default, because it is what releases a row wherever Taji reads it; an unparsable time or zone is 400 `bad_ask`. 200 `Registered`; 400 `bad_ask` on a member, `name`, `path`, `available`, `columns`, `rows` or `csv` (the `reason` names the line to fix), 404 `{"error": "desk"}`; 403 `state_dir`, before a byte is read, for a `path` that resolves (symlinks followed) into the state dir, which holds the tokens and the vault, the Desks' own directory excepted. Answered on the connection thread |
//! | `POST /verb/data/dump` | `Dumping`: a dataset's stored rows, coverage and `applied` marks go; its pulls and their cost stay, so the spend and the device budget are unchanged, and a rebuild of the store does not bring it back. A later read of the range fetches and pays again. 200 `Dumped`; 404 `no_dataset`; 409 `fetching` where a fetch of it is in flight; 400 `bad_ask` without a `dataset`. Answered on the connection thread |
//! | `POST /verb/data/cache/set` | `Retention`: how far back a handle off `data/cache` is kept. 200 `Retained`: `dry_run` answers the `RetentionQuote` and writes nothing; else it writes `<state dir>/cache.json`, frames `data/cache` and answers the `Handle` row. 400 `bad_ask` for a body `Retention` refuses; 400 `id` for an unknown `id`, 400 `target_from` for one that is not `YYYY-MM-DD` or is after `held_from`; 409 `reach` for one before `reach_from`, naming it |
//! | `GET /read/trading/<acct>/<path>`, `GET /describe/trading/<acct>/<path>` | the read 200 `Node`, the describe 200 `Line`; `<path>` the rest of the node's path, slashes included: the trading node, a root node rather than a Desk's: the trading model's own nodes plus `ticket`, or a snapshot boot's pinned `trading.json` read as data; 409 `{"error": "not_bound", "reason": "<acct> is not bound: <reason>"}` for a row `link.accounts` holds unbound (`reason` its own, `no credential` while the vault is locked), 404 with no book or for a handle no row has |
//! | `GET /describe/trading/orders/<class>` | 200 `Schema`, `OrderKind`'s JSON Schema with every subschema inlined but `Exec`, which recurses through a vol hedge and rides in `$defs`: what `trading/orders/<class>/{route,place,preview}` takes as `kind`, the same at every door, `<class>` theirs |
//! | `GET /read/trading/<acct>/account` | 200 `AccountBook`, the account's positions, today's P&L and the venue's own money, margin and state. A change to the exits frames `trading/exits`, then every bound row's `account`; 409 `not_bound` on a row with no model |
//! | `GET /read/trading/<acct>/capability` | 200 `Capability`, what the account's venue declares for equities, per class who holds an order's `constraints.activate` price rule; the MCP bridge describes its trading tools from this |
//! | `GET /read/trading/<acct>/fills` | 200 `AccountFills`: every execution Taji's record of the account holds, and the venue's own since ET midnight of an order placed outside Taji (the key-and-secret venue's `FILL` activities, asked with the fees every ten minutes; a venue that states none adds none), ascending by `at`, folded from Taji's recorded `LegFilled` events so a relaunch replays them, and on a `Venue` row from the venue's fills, asked again on a relaunch's first pass. Read-only; `changed …/fills` when the row count moves |
//! | `GET /read/trading/<acct>/breaks`, `GET /read/trading/<acct>/breaks/<break_id>` | 200 every open break between Taji's record of the account and its venue, one per instrument, or the one: a `BreakRow`, `[]` with none. A human's break adopts the venue's book on confirmation, so one that stays is one the book cannot settle alone. `[]` with none; a break id not open is 404 |
//! | `POST /verb/trading/<acct>/breaks/<break_id>/adopt` | `Adoption`: the operator moves the book to the venue's quantity and average entry price, as the last refresh pass read them, for one confirmed break and resolves it, `reason` kept with it; `class` (`equity`, `option`, `future`, `crypto`; another word 400) is required only when Taji holds no single filled key for the instrument (a position it never placed or never heard fill), and never overrides one. 200 `BreakAdopted`; 409 `{"error", "reason"}`: `not_open` (unknown or already resolved), `not_confirmed` (the `reason` carries the sightings), `not_adoptable` (a lost order with no intent, or an `UnspelledLeg`: fix it at the venue), `class_required`, `no_basis` (the venue reports no average entry price), `moved` (the venue's quantity changed since the sighting: the next pass re-sights it), `not_sighted` (no refresh pass has read the venue yet) or `reason_required`. The reconcile pass it wakes lifts the seats' halt the break latched; 409 `one_click_off`/`settling`/`not_bound`; 409 `class_unsupported` for a class the break cannot be adopted as |
//! | `POST /verb/trading/resume` | `Resuming`: the user resumes halted trading, by hand alone (any verb, below), as `approvals/<id>/approve`. `reason` is the `halt_reason` they were shown on an `account` node, the reasons joined by `; ` where more than one halt stops their orders. It lifts those halts, the one on every order and the one on their own, on every account and in `halt/HALTED`; a strategy's own halt and hold stand. 200 `Changed` `{node: trading}`, and `changed trading/<acct>/account` for every bound row; else nothing is lifted: 409 `not_halted`; 409 `moved`, `reason` naming the one in force; 409 `still_halted`, `reason` naming why, where the journal did not take a write on every account's file and answer a read, or a task that trading needs stopped, which only a restart of Taji starts again; 409 `not_bound` while no account is connected |
//! | `GET /read/trading/<acct>/awaiting` | 200 `AwaitingOrders` `{rows}`: each pending approval on `<acct>` whose act places one instrument (an order door's `place`, `account/market`, `draft/place`; a spread, an exit pair with no entry and an entry `OrderType` does not word are not listed), oldest first, `{rows: []}` for none and for an account no approval names; each an `AwaitingOrder` `{approval, symbol, side, qty, order_type, price, stops, takes, draft_rev}`: `symbol` its item as `orders` rows spell it (`equity:AAPL`), `side` `buy` or `sell`, `price` the limit, else the stop, `null` for a market order, `stops` and `takes` each exit's, `draft_rev` the staged draft a `draft/place` names, else `null`. Answered by the wire, as `GET /read/approvals` is, to every token that reads `orders`; each change of an approval naming `<acct>` frames `changed trading/<acct>/awaiting` |
//! | `GET /read/trading/<acct>/orders[?working=1&limit=&from=&to=]`, `GET /read/trading/<acct>/fills?from=&to=`, `GET /read/trading/<acct>/trades?limit=&from=&to=`, `GET /read/trading/<acct>/analytics?from=&to=` | `orders` is 200 `Orders`: every order of ours, terminal included, newest first by `at_utc`, the venue-held rows, which carry none, ahead; at most `limit` rows (1..10000, default 500, 400 outside). `orders?working=1` is 200 the working set alone, an `Orders` (`limit` beside it 400, `working` any word but `1` 400). `from`/`to` bound either, which is how a month of orders is read a day at a time: UTC seconds or RFC 3339, each end optional and inclusive, a fill on its `at`, an order on its `at_utc`; a row with no `at_utc` — a venue-held order, which no event of this app's dates — is inside no bound. `fills` with no query is the whole list. `trades` takes `limit` as `orders` does and bounds on `last_at`; `analytics` bounds on `closed_at` and takes no `limit` (400). 404 a bound that is neither, and 404 a query on any other trading node; 409 `not_bound` on an unbound account |
//! | `GET /read/trading/<acct>/trades` | 200 `RoundTrips`, newest first by `last_at`: each instrument's round trips, flat to flat at average cost, a fill through zero closing one and opening the next. Computed on ask; re-read on `changed …/fills` |
//! | `GET /read/trading/<acct>/groups` | 200 `Groups`, the account's positions as groups (a vertical, a covered call), over the `account` node's own rows: the venue's groups where it keeps them, else the kernel's, made by the verbs, each named by the strategy preset its members are copies of (else `Custom`) and priced from those rows; every held share and option quantity no group holds in `ungrouped`; both `null` until the venue first answers. A group's `id` may change with any edit of it. Computed on ask; a membership move (a verb, the venue's own regrouping, a close that shrinks a group) framed `changed …/groups`, the figures re-read on `changed …/account` |
//! | `GET /read/trading/<acct>/analytics` | 200 `Analytics`, the performance-report figures over the closed trades. Computed on ask; re-read on `changed …/fills` |
//! | `GET /read/trading/<acct>/ticket` | on EVERY bound row, 200 `Ticket`, the ticket's face verbatim, what the window's ticket draws, composed by the app from that row's draft, the gate's last verdict and the instrument facts its venue last served, so a snapshot boot answers what was recorded; a `route` that is a refusal (the venue certainly refuses the order) reads `can_send` false and `disposition` `REFUSED · <reason>`; `{"staged": false}` on a row with nothing staged, 404 a handle no row has; an open spread states `ref_price` its payoff's max loss per share, or its own net where that loss has no bound or its legs end apart, the venue judging it. `changed …/ticket` when a verdict lands, and on a staged spread's re-quote: no edit asked and no vendor called, a row of its `spread:` `quotes` stream (`/ws/market`'s), two-sided and uncrossed (a disconnect unprices it until the next row) and no older than the last evaluation's `net`, at most once per 250 ms and never while an evaluation is out, re-sets `preview`'s `net` (the row's), `natural` and `fill`; `payoff` (off the draft's own net), `greeks`, `venue`, `contract`, `notional`, `warnings`, `feed`, `gate`, `disposition` and `can_send` keep the last evaluation's, and a net whose word turned against the draft's is refused at the place, not here; and on a staged lone instrument's quote: a row of its own `quotes` stream moved, at most once per 250 ms and never while an evaluation is out, `quote` its newest two-sided bid, ask and mid at `ts`, `null` before one or while its source is shut, `spread`, `price_against` and `limit_against` read off it. `ticks` is `null` or the ladder (`[{from, increment}]`) the price, a spread's net, moves on (the venue's own statement of it once read, else Taji's table; `price_against` and `limit_against` count on it), and `track` is `null` or `{anchor, held}` (`anchor` `bid`, `mid` or `ask`, the side of its quote the draft's limit or a spread's net follows): `held` is `null` while it follows, else why the price stays where it is, `no quote to track`, `a live order does not track a delayed quote`, `a plan is written over this entry`, the quotes stream's refusal words or the seat's; `controls.track` is the chips `Bid`/`bid`, `Mid`/`mid`, `Ask`/`ask`, `on` the tracked one, `[]` on a draft that is neither a limit nor a spread. A tracking draft is re-priced off its own quotes stream (a spread's `spread:` row), at most once per 250 ms, under the same `rev` (a re-price mints none), at that side of the quote on the ladder, the passive tick where it falls between two (a buy rounds down, a sell up; a spread's net toward −∞, so `net: null` rests there too), and a spread's `bid` is the lower price the ticket shows and `ask` the higher (a credit's `bid` its natural); pairs ride the re-price by the entry's delta, the size re-derives, `changed …/ticket` is framed, and the gate is re-asked at most once per 5 s and never while one is out (`payoff`, `venue`, `gate`, `disposition` and `can_send` keep the last evaluation's between). |
//! | `GET /read/trading/exits` | 200 `HeldExits`: `rows`, every level Taji holds itself, every account in one list, one `ExitRow` per symbol (`suspended`, why Taji will not send a leg, below). Each leg is judged on one hub stream per (symbol, product), its `feed` (`ExitFeed`): the position's own `trades` (an equity, future, coin or pair) or `quotes` (an option or future option, judged on the side that crosses it last: a level below on the ask, one above on the bid), or, a leg with an `on` (a plan's stop on another symbol, `plans/{draft,open}`), the `on` symbol's, an index's, option's or future option's prints riding its quotes; a `tick` leg on each live print, a `quote` one on its quote side; never on bars, never delayed: a delayed tick lapses that stream, `failed` `feed for <symbol> <product> lapsed: <why>; reopening`, a source shut for its hours lapses it with the hold kept (`…lapsed: <its hours>; resumes with its next row`; a price ask on it refused at once in those words), and the first live print through after either fires. A print stamped outside the position's own session (an equity's or option's regular hours, a future's Globex session) is neither judged nor flagged. A `quotes` stream a tick leg reads that carries no print for 3 s is framed once `failed` `<symbol>: <provider>'s quotes carry no last price; its tick levels are not judged: judge them on quote bid, ask or mid`, and an arm of one whose quotes give no print in 3 s is refused so (`no_feed`). A print that reaches a level (at or below a stop below, at or above one above) sends that leg's market exit through the account's own book, `intent.source` `{"Exit": <owner>}`, the level and the rest of its tranche (an OCO) dropped before the send, its quantity cut at the trip, on a book refolded then, to the account's own position on that side less what every order of the book, and every order the venue works outside Taji, still trades on that side and every exit decided and not yet in the book (zero: nothing sent, `failed` `held <tranche> <leg> <symbol> on <account> for <owner>: nothing sent: held <n>, working <n>, in flight <n>`, or, where only an order reconcile lost leaves nothing, the level held suspended, `suspended` `close <id> was lost and may still fill; move or close it`, framed `failed` `flagged: <what> <suspended>`); a spread's close cuts each leg so, sending the combos every leg holds alike, else nothing (the tranche `failed`, `note` `legs no longer form the combo: <leg>: held <n>, working <n>, in flight <n>; …`). A send the venue refuses, no order made, holds the tranche again, `failed` `held <tranche> <leg> <symbol> on <account> for <owner> did not fire: <why>; still watching`, and the next print through it sends again; a close Taji refuses before its submit (a future whose point value no one states) is held again so, and never counts toward the venue's refusals; a level whose own close, or its account's close of the symbol (`positions/<symbol>/close`), was refused before is held suspended instead, its `suspended` `the venue refused the close twice: <why>; move or close it`, framed `failed` `flagged: <what> <suspended>`, a count this run keeps and never saves; a send whose answer was lost is framed `failed` `<what>: its close <id> is not confirmed; nothing more fires on <symbol> for <account> until the venue's orders say`, and nothing does until they say: filled, it is done; lost or ended unfilled, its tranche is held again as a refused send's is, `<why>` `its close <id> ended lost` (or `rejected`, `not placed`, `canceled`, `expired`, `partly filled`); a relaunch before they say holds that tranche again, the level suspended `its close <id> was not confirmed when Taji closed; move or close it`. A level is bound to the position it was held over: an arm or a new bracket binds the account's position in the symbol held then, for its owner, even when the venue holds every pair; an edit (a move, a size), whoever makes it, keeps that binding and its owner, and an edit holding a level where no binding is held or its position has ended is refused before anything is sent, `released: flat; arm again`, the plan unchanged. A fill that leaves that position flat or reversed after it, Taji's or one the venue's fills read show, or a venue listing reversed, or flat on two passes in a row, after a pass after it, ends the position, and its owner's levels there and the binding are released at once, `failed` `released: flat: <symbol> on <account> is flat or was closed since; held <tranches> for <owner> released`, as a spread's supervision ends, `failed` `released: flat: spread <id> on <account>: its legs are flat or were closed since`; a relaunch holding levels, spreads or bindings asks the venue's positions and fills at once, and once the venue's fills back to the account's earliest binding, which end a binding and never enter the book, nothing on the account judged until that read lands; where the venue serves none, each level, spread and binding holding no level is framed `failed` `<what>: outside trades before <UTC> not readable; bound as held` (`<what>` as `unresolved` names it, a spread's `spread <id> on <account>`, a binding's `binding <symbol> on <account>`); a cross while Taji was closed is never sent: watching a level restarts at a relaunch and that read's landing; a print stamped before that which reaches the level suspends it, as does the first print after it past the level (`<symbol> crossed <level> at <UTC> while Taji was closed`); a print stamped before the level was held is not its; while that read is out nothing fires and a cross suspends. A lapse while Taji runs restarts nothing: the first live print through a level after it fires, however far past; the gap's 1m bars are read once on the reopen, and a level they reach is framed once `failed` `<what>'s prints crossed <level> during a feed gap at <UTC>; not fired, still watching`, a read that fails `the gap on <symbol> was not read, a stop may have traded through unseen: <why>`, never retried; while a close of the position is out nothing fires, and once it ends the next print through a level does. A suspended level is framed once `failed` `flagged: <what> crossed <level> at <UTC> while Taji was closed; not sent: close it, or move the level to watch it again; a move to a price the market is already past sends at market on the next print`, kept so across a relaunch, every re-hold of that tranche's leg and a refused close's re-arm of its plan, which keeps the level's owner and holds it in Taji, never at the venue, never judged, and lifted only when an edit moves that level. The plan's leg node carries the same `suspended`. The first update of a New York day that judges anything held on an equity (its own, an option's underlying, a level's `on` or a rule's symbol) reads that equity's corporate actions first: a split, reverse split or symbol change ex that day suspends every level, activation and spread tranche held on it before the day, `suspended` (a spread tranche's `note`) `<equity> <split\|reverse split\|symbol change> ex <date>; move or close it`, framed `failed` `flagged: <what> <suspended>`, never rescaled; where no provider answers within 2 s it is framed once `failed` `<equity>: corporate actions ex <date> not checked: <why>; what Taji holds on it stays live`, what is held stays live, and each row held on it carries those words as `actions_unchecked` (`null` once a read answers, or with no equity). A short or an excess reconcile adopts that no fill Taji saw explains suspends the account's levels and activations held on that symbol before it, `suspended` `<symbol> went <expected> to <actual> at <UTC> with no fill Taji saw; move or close it`, framed `failed` `flagged: <what> <suspended>`. A level is held on a live stream only: a hold whose stream only a delayed source serves, or none, is refused before anything is sent (`no source for <symbol>: …: only a delayed source streams it; live only`, the plan arm's `no_feed`); a saved one at boot is held, its stream lapsed, `failed` `feed for <symbol> did not open: <why>; retrying`, and reopened with the backoff. Each exit is written to `exits.json` under `fired` before its submit and cleared on the answer (a spread's in the save that marks its tranche); one found at boot is noticed `unresolved: <what> was decided as <intent id> and its submit never answered; not sent again, check the venue` (`<what>` `held <tranche> <leg> <symbol> on <account> for <owner>` or `spread <id> tranche <n> on <account>`), and is never sent (a spread's tranche `failed` with it as `note`; a held level's tranche held again, the level suspended `its close <id> was not confirmed when Taji closed; move or close it`). A level of an account the kernel did not bind stays held and on disk, unworked, noticed `held exits on <account> are not worked: the account is not bound` at boot; an entry of `exits.json` that does not read is not held, noticed `dropped at boot: <what> in exits.json does not read; not held`, and the file as read is kept beside the fresh one, noticed `exits.json did not read whole; kept as <path>`. Kept in `<state dir>/exits.json` and held again at boot, with every spread that has a tranche still `supervised` (the `exits` of its `orders/<id>` row; an unbound account's stays on disk under the same notice, one whose order the book lacks is dropped, noticed `spread <id> not in the book`). An order whose `activate` price rule Taji holds sits on its order instrument's row under `activations`, its `orders` row (`HeldOrder`) plus `feed` (its rule symbol's stream, as a leg's) and `suspended`, judged on the rule symbol's stream per the rule's `judge` (`tick` on each live print; a `quote` side on its quote; none named, as a level's own: an option's or future option's crossing side, else `tick`) inside the order instrument's session, in `exits.json` under `activations`, held again at boot (an unbound account's kept, unworked). A relaunch holds it as a level: the first update after the boot stamped at or after the hold that passes the rule suspends it, `suspended` `<rule symbol> crossed <op> <price> at <UTC> while Taji was closed`, framed once `failed` `flagged: held activation <id> on <account>: <suspended>; not sent: cancel it, or cancel and place it again to watch`, never sent and kept so across a relaunch until its cancel or its time in force ends it; a close of its order's symbol suspends it from the close's start (`positions/<symbol>/close`), `suspended` `a close of <symbol> withdrew it; cancel it and place it again`, and one that fills in part and leaves less than it trades keeps it so, `a close of <symbol> filled in part and left <n>, less than it trades; cancel it and place it again`, framed `failed` `flagged: held activation <id> on <account>: <suspended>`; the gap's 1m bars a reopen reads frame a rule they pass `failed` `held activation <id> on <account>: <rule symbol> crossed <op> <price> during a feed gap at <UTC>; not sent, still watching`. Frames `changed trading/exits` on a hold, release, accepted exit, fired activation or spread held again at boot; `failed trading/exits` `held <tranche> <leg> <symbol> on <account> for <owner> did not fire: <outcome>` or `held activation <id> on <account> did not fire: <outcome>`, or `feed for <symbol> <product> lapsed: <why>; reopening`, reopened at once with a backoff to 5 s. `notices` is every line boot noticed, an activation whose time in force ended while Taji was closed among them (`held activation <id> on <account> expired: <why>`), and so is each plan or staged draft that did not read, kept beside where it was as `<file>.unread-<ms>`, and each account file that did not, left in place; kept for the run and framed never: nothing this run does resumes what one names, so a client that joins after the boot reads them all; `[]` with none |
//! | `GET /read/trading/book[?stage=]`, `GET /read/trading/book/{trades,orders,fills}[?stage=&account=&item=…]`, `GET /describe/trading/book` | 200 one book across every `link.accounts` row of `stage` (`live` the live rows, `paper` every other, the sim's included; no stage spans both; the window's `ui.stage` where none is named; any other word, `all` among them, 400 `bad_ask` (`stage is live or paper`)), built on ask off each row's own `trading/<acct>/…` nodes; `changed trading/book` (path only, one frame whatever the stage) follows each frame on what it reads: `trading/<acct>/{account,orders,fills}` and under them (an `account` frames within a second of a held mark's tick), `trading/exits`, `link` (a refused ceremony's aside, and each change of the strategies, which moves a row's `allocated_usd`) and `ui/stage`. Every money figure is assumed USD: no row states a currency. The body is a `Book`; `trades` is every row's round trips (`trades` above) plus `account`, `item` and `placed_by`, newest first by `last_at`, `limit` and `from`/`to` as `trades` takes them, a `Trades`; `orders` every row's `orders?working=1` rows plus `account`, a `BookOrders`; `fills` every row's fills plus `account`, `Fills` of `BookFill`, ascending by `at`, from `since_utc` unless `from` names a bound. `account` (a handle) and `item` (an item, or a symbol) narrow the three lists. `/describe/trading/book` is a `Line`, `<stage> book · <n> accounts · equity <total> · <m> positions` |
//! | `GET /read/<path>` | 200 `Node`, the node at the path, else 404; a `chart` path naming none of several panes answers with the `chart/<pane_id>` paths there are. `<path>` is the tree path verbatim, query and all (`desk/<id>/notes?from=&to=`); 404 `report` for a path under `/read/reports/` that names no report. A node its plugin seats with `Build::pull`, as a process plugin does every node path holding `{`, is pulled per read, off the kernel's turn, each of its plugin's last 64 such reads kept until the plugin frames `changed` at or above its path or clears what it pushed; one a compiled-in plugin seats with `Build::node` is read at once and never kept. A pull's refusal is its plugin's: a process plugin's 504 `timeout` past its call timeout, `plugin_exited` (status 502) once its process exits, or its own |
//! | `GET /read/desk/<id>/chart[/<pane>]/view` | 200 `ChartView`: `visible_range` is set by `set_visible_range`, a range preset, Go to and the window's pan; `indexed` scales the first visible bar's close to 100; `box_size` and `box_method` are computed from the pane's loaded bars: the `box` pick (`traditional`), else the Percentage LTP of the last close (`settings.box_percent`, not on `range`; `percent`), else Wilder's ATR(14) of the pane's own bars (`atr`), the last two rounded to a multiple of half their decade then the tick (the ladder's increment at the pane's last close; a tick multiple, at least one; two significant figures with no tick), on renko, kagi, point_figure and range alone; `panes` `[]` draws the price over each subplot indicator's own pane, `log` an indicator pane's own log scale; `ratio` is in the axis's own units, ln price on `log`; `settings` is the chart Settings dialog's, every field at its value (`engine/crates/taji-pane-layout/src/settings.rs`: the candles' body and wick colours and visibility, each other style's colours, Baseline's level, Line break's lines and point & figure's reversal, the legend's rows, the axis labels and lines, the background, grid, separators, crosshair, scale text, navigation buttons, orders, executions and alert lines); `link` (🔶 🍀 💧 ❤ 💩): a `set_symbol` or `set_timeframe` on a pane in a group moves every other chart pane in it to its symbol and interval both, framing `changed` per pane, and rebinds the group's panes on the Desk's other layouts, which a `layouts/pick` brings back so, sync on or off; the pane's own, kept across relaunches; `adjust_dividends` and `session` are `set_view`'s (`session` a `get/bars` word: the pick, else the class's own, `extended`); `pin` is `set_provider`'s, the pane's `/ws/market` stream's `provider`; `window`, on an older day's frozen window, which reads the stored `split-spinoff` bars alone, is the span whose `/ws/market` `get` (`adjustment=split-spinoff`, `store_only`) is the pane's rows, and no stream; `instrument` (`InstrumentSpec`): an option's `underlying` is its underlying's item (`SPXW` `index:$SPX`), `price_format` `"32nds"` for ZB, ZN, ZF, ZT; `trades_as` the `taji_brokerage::Instrument` an order on the pane names, posted verbatim as an order's `instrument` (`{"Future": {"root": "NQ", "year": 2026, "month": 12}}`), `null` for an index, a forex pair or a spread, which take no order, and beside `trades_as_why` for a future option, ordered from its chain: a dated item's its own, a continuous roll's what `get/instrument` of it states under the provider drawing the pane's bars, else the earliest unexpired contract `contracts=<root>` lists (`taji_trading::hub::trades_as`), read again at its next session open or once that provider changes, absent while the kernel reads it, `null` beside `trades_as_why`, the refusal's words, where it trades as none (a later roll, `ES2!`, `ES.c.1`: only the front trades; a root listing no contract); `charted`, that contract, where no provider serves the roll's bars and the pane draws the contract's own series, else absent; `facts` `Facts::table`'s for the symbol (`ticks` a ladder `[{from, increment}]`: an equity's 0.0001 under $1, an option's 0.01 under $3 then 0.05, a future's its CME root's; `multiplier` dollars per 1.0 of price per unit; `qty_step` and `min_qty` `"1"`; a fact Taji does not know absent, a crypto pair's, an index's or a future option's tick among them: derive it from the bars' decimals; a spread's its first leg's). A spread, a symbol spelled as its 2-4 option legs in the `spread:` grammar (`buy:1:<OCC>,sell:1:<OCC>`), adds `legs` |
//! | `GET /read/desk/<id>/chart[/<pane>]/indicators[/<indicator>]` | 200 `Bindings`, never their values; one indicator's own node is `BoundIndicator`, its row and its `provenance` |
//! | `GET /read/desk/<id>/chart[/<pane>]/drawings/values[?id=<oid>\|tool=<tool>][&anchors=<t0>[,<t1>]]` | 200 `ComputedDrawings` for the four drawing tools the kernel computes off the pane's loaded bars, a drawing's span from the last bar at or before the earliest anchor (the first bar if none) to the last at or before the latest; a one-point tool runs to the last bar. `regression_trend` takes 2 points (its bands ±2 × √(Σresidual²/(n−1)) off the line), `anchored_vwap` 1 (Σ(hlc3·volume)/Σvolume), `fixed_range_volume_profile` 2 and `anchored_volume_profile` 1, each `profile` as `profile` below. No query: every such drawing on the pane. `id=` answers that drawing only, `anchors=` (UTC seconds, comma-separated) overriding its stored times (a drag frame); `tool=` with `anchors=` answers an unsaved drawing (`id` `null`). 404 for a malformed `anchors`, an `id` that is not a computed drawing, a `tool` not among the four, `anchors` alone, `id` with `tool`, or an anchor count that is not the tool's |
//! | `GET /read/desk/<id>/chart[/<pane>]/profile?from=&to=` | 200 `RangeProfile` over the pane's bars in the range (`from`/`to` UTC seconds, each optional and inclusive). With the symbol's tick (the ladder's increment at the pane's last close: an equity's 0.01 from $1, an option's 0.01 under $3 then 0.05; none for a symbol with no ticks), `row_height` is `max(1, ceil((high − low)/24/tick))` ticks and the rows are as many as cover the range, at most 24 (the Number of rows), else 24 equal rows; a bar's volume spreads over the rows its high–low covers in proportion to overlap (a flat bar into its row), `up` when close ≥ open else `down`; `poc` the busiest row (the lowest on a tie), `poc_price` its middle, `value_area` the rows from it that take the larger neighbour (on equal volume the one nearer the POC, then above) while they stay within 70% of the volume, the first row that would exceed it ending the area, `val`/`vah` their edges |
//! | `GET /read/desk/<id>/{meta,layout,notes}` | 200 the Desk's own nodes — its `desk.json` with `capital_allocation` as a decimal string (the file keeps a number), the pane topology, and the notes left on it. `meta` is a `Meta`, `layout` an `Arrangement`: the whole window, its `panes` the store's own `PaneRecord` per pane plus `reads`, the `GET` routes it draws as its plugin's `[[ui.panes]]` names them (`[]` for a core pane or a kind no plugin declares), `provider`, the pane's pin (`set_provider`), absent with none, and `title`, the kernel's words for a stock pane's content, and `badge` beside it, a `Badge` as `desk/<id>/badge?table=` serves it for a `taji.table` pane or answer on a stored table, and as `?indicator=` serves it for a `taji.card` on an indicator the Desk holds, and, for a `taji.table` or `taji.card` over a written plugin's product, the study that tested any column of it (no `badge?` form serves that: `product=` names one column, so the layout's `badge` is the one to read), `null` for any other (the studies are scanned once per read, and only when one shows such a table, indicator or product), and `origin`, a `Sourced` naming the written plugin version whose product a `taji.table` or `taji.card` pane reads, or whose `[[ui.layers]]` row a chart holds (the first in definition order), by `<id>@N` and the hosts it reaches, `badge` `null`, a version that no longer loads named off its record, `null` for any other pane; `state` and `sentence` beside them, the pane's item as `recipe::plan` judges it, off the Desk's own recipe (`GET /read/desk/<id>/recipe`) unchecked (`recipe::pane_states`): `ready`, `no_data` or `not_built`, and its sentence, a `taji.view`, the popup too, on its parts, as `add_pane`'s `short` names them (`not_built` where nobody holds what one reads), a `taji.table` or `taji.card` over a stored table or study judged on that tool's needs (`not_built` where its file is gone or no longer reads), one over a plugin's product on it (`not_built` where no enabled plugin owns it, else on the needs it declares); a `taji.table` or `taji.card` over a written plugin's product (`recipe::written_pane`) `checking`, `waiting`, `stale`, `fault` (its health's `state` `fault`, or a throw of the version seated since its seat on a read of the pane's product and words, no such read served after: a throw keeps health `live`, and a disabled plugin's pane is never `fault`), `no_data`, `not_built` or `live`, its sentence the fault's or the wait's words, `null` while `live`; any pane, the popup and an answer too, whose stored props this Taji cannot read `unread`, its `props` none and its `unread` why, the stored ones kept until `set_props` replaces them whole; `null` both for a pane no item judges (any other popup) and where the tree embeds the layout (`GET /`); `answers` the Desk's answers in the order they opened, each with its `title`, `badge` and `origin` (by its props, else its lease's layers), its `state` and `sentence`, a `taji.view`'s or over a written plugin's product, as a pane's, and each lease layer's `read`, `{product, query}`, and `shown` the one focused last. Every change to the answers, and each ended a day after it was last focused (checked every 500 ms), frames `changed desk/<id>/layout`, as does every frame on `catalog` (a link or a data switch moves a pane's state), every Desk's after a written plugin's `plugins/<id>/health` frame (it moves the state of a pane over its product), and a chart's indicator added or removed, or an undo or redo of a step on its indicators (a layer moves its `origin`), and the end of a study, a run again that keeps the card before included (a badge's verdict moves) |
//! | `GET /read/desk/<id>/layouts[/<lid>]` | 200 `Layouts`, the Desk's named layouts in strip order, exactly one `active`: its grid is `layout`. A row's `panes` are the ids of every pane it holds, its popup's included, in tree order. A Desk from before layouts reads one, `Layout 1`. `/<lid>` is that one `Layout`, 404 a layout the Desk has none of |
//! | `GET /read/desk/<id>/series` | 200 `SeriesBindings`: one row per registered column drawn on a pane |
//! | `GET /read/desk/<id>/watches[/<watch>]` | 200 `Watches`, the Desk's alerts, levels, moves, drawings and instants, each a `WatchRow` (the one `<watch>` names a `WatchRow`): the members' meanings are on its fields; a drawing's `waiting` and `refused` say why its `level` is `null` (`the forming bar is past the trendline's end`, `the drawing's first anchor is older than a drawn alert reads (32000 bars of 5m, 365 days at most)`, `no bars for 5m: …`, `drawing removed`), an indicator's `refused` the indicator store's refusal in its words (`no indicator my_rsi@3`); `message` the alert's own else the default (`SPY Crossing 778.10`, `RSI (14) Crossing EMA (20) on SPY, 1D`, `SPY Entering Channel (Upper Bound: 780.00, Lower Bound: 770.00)`, `SPY, 1D Moving Up 1% in 1 bar`). A watch whose drawing is gone reads `refused: drawing removed` and never fires; back under its id (an undo) it is live again, and gone 5 minutes it is dropped, framing `changed desk/<id>/watches`. `/describe` gives `2 watches, 1 fired` |
//! | `GET /read/desk/<id>/studies[/<study>]` | 200 `Studies`, the Desk's studies run since Taji started, then those stored under its `studies/` before, oldest first, each a `StudyRun` (the one `<study>` names a `StudyRun`, 404 for none): `running` with `done` of `of` symbols read, then `done` or `cancelled` with its `card`, or `failed` with its `reason`; one stored by an earlier run of Taji reads the state it ended in. `kept_utc` is when a card on it was kept (`layout/keep`): while that card is docked in its Desk's layout the study runs again under its id once a US equities session close passes its last run (`due` `pre_open`: once 09:00 New York on a session day does), a close missed while Taji was down run once at the next start; a run again that measures no symbol (every read failed) keeps the card before, its `reason` saying when and why, and runs again at the next close; its card's `since_kept` `{n, hits, lead}` the separate periods at its first horizon entering after `kept_utc`, led in its text. A card measuring more than one symbol carries `by_symbol`, each symbol's rows, `since_kept` and `splits` as a study of that symbol alone reads them, which a card pane linked to a chart draws for the chart's symbol. Each read moves a `path` card's `today` to the latest closed bar as of now, never past the study's `to_utc`, its span or its session, and ranks it among the stored periods (C1), each `by_symbol` entry's off its own symbol's bars, and `near`'s `today` to that bar, its features and line read again there and every candidate day the run ranked ranked again against them; a read that fails leaves each at its `through_utc`. What a run keeps beside its card is stamped with a format: the read of one stamped older, or not at all, or whose kept lines do not restore, is refused 409 `stored_older` ("stored by an older Taji: run it again"), and in the list that study carries the same refusal as `refused`, its card's `near` `null`; so does one whose card no longer reads, and one whose spec no longer reads ("stored by an older Taji, its spec no longer reads: post it again", which a run again at a close answers too), each listed with that member `null`; every other study's `refused` is `null`. `changed desk/<id>/studies/<study>` frames its start, each symbol read, its end and its Keep; its end, and a run again keeping the card before, also frame `desk/<id>/layout`, `badge` and `catalog`, whose badges read the stored studies |
//! | `GET /read/desk/<id>/tables[/<table>]` | 200 `Tables`, the Desk's tables as a playbook's `table` step stored them under its `tables/`, oldest first, each a `Table` (the one `<table>` names a `Table`, one whose first run is still reading too, with its rows and gaps so far in its universe's order and `reading` `{done, of}` its symbols read, `null` once stored; 404 for none, its reason what failed one never stored): its spec, its title, `computed_utc` the instant every read is as of, its `columns` (`name`, `label`, `unit`, `how`, and `origin`, a `Sourced` for a `plot` column whose definition resolved to a Desk custom at compute: `origin` `yours`, `name` its `name@N`, `badge` as `desk/<id>/badge?indicator=<name@N>` serves it, `lead` `Read <name@N>, written on this desk: ` and `said` `lead` and the badge's text, filled at read; for a `fold` over a written plugin's product: `origin` `yours`, `name` the `<id>@N` seated at compute, `reach` the hosts it reached then (`Reaches <h1>, <h2>.`, then ` New in <id>@N: <added>.`; `null` for none), `lead` `Read <id>@N, written on this machine: `, `badge` as `desk/<id>/badge?product=<product>&column=<column>` serves it and `said` `lead` and the badge's text, filled at read, a `count`'s `badge` `null` and `said` `lead` and `reach` less its last stop (`Read <id>@N, written on this machine` where it reaches none); `null` for any other column), its `rows` (each `symbol` and one cell per column, `{value, provider, at_utc}` or null where it could not be sourced), ranked by its last column where a `rank` step scored it; its `gaps`, a hotlist or index served empty among them, and a symbol whose newest bar is older than the last the calendar closes by `computed_utc`, its bar cells null, and `assumed`. A table docked in a `taji.table` pane of its Desk's layout is computed again under its id, ranked again, at each close of its bars (an intraday timeframe's bar, else the US equities session close) after its `computed_utc` (`due` `pre_open`: at each 09:00 New York on a US equities session day instead), a close missed while Taji was down computed once at the next start. `changed desk/<id>/tables/<table>` frames its start, each symbol read and its end. The `agent` token's read marks each `origin` column's custom, as `GET /get/indicators` does, or written version, as `GET /get/<id>.<name>` does |
//! | `GET /read/desk/<id>/badge?indicator=<name>\|product=<word>&column=<c>[&<word>=<v>]\|table=<tid>` | 200 `Badge`, whether a study on the Desk tested the signal: `untested`, or the newest `done` study holding a card that names it (a failed, cancelled or not yet run one is no test), its text `tested on <symbols>, <trigger words>: <lead>: <verdict>` off its first row without a split, else its first row, the side named after the trigger words, led `tested on the source's times: <symbols>, …` where the study held an event from a row its source stated the time of, and `short`, `<hits> of <n>` off that row's periods (absent untested). An indicator resolves as `add_indicator` does: a built-in or a plugin's is named by a study at any pin, a Desk custom at its `name@N` alone (a bare name is its latest). A product column is named by a trigger operand of the same name, column and words, or by an `Events::Product` study of that product testing the column with no words. A table is named by a rank study on it, and by any study naming what one of its columns' `origin` badge is of (a fold's product column, a plot's Desk custom), so its head reads tested when a column does. `changed desk/<id>/badge` frames the end of a study. 400 `bad_ask` unless exactly one of `indicator`, `product` (with `column`) and `table` is named, for a word that is not its subject's, and for `symbols`; 404 `not_found` for an indicator or table the Desk does not hold, `no_node` for a Desk the list does not hold |
//! | `GET /read/desk/<id>/recipe` | 200 `DeskRecipe`: the Desk as a `recipe` `desks/new` takes, and `left_out`, a sentence per thing it holds that no recipe carries. Every layout in strip order, `active` the one shown, each pane inline: its kind and props, a chart's symbol, timeframe and indicators in z order, its link. `tools` are the tables and studies a pane, a layer, an active or paused alert's `{tool}` operand or a watchlist `{tool}` column names, a rank study's table with it, each under its stored `as`, else `table` or `study` (a second of one name `-2`, `-3`), its spec as stored with unset members absent, a study's lineage as `carried`, its root's `carried` plus the lineage's studies on this Desk less one (absent at 0), in canonical order: tables by name, each followed by its rank, then studies. `customs` are the Desk's by bare name, each at the newest version something names, else its seated; `playbooks` the ones it saved, each as `Written`, by id; `alerts` each active or paused alert as `watches/add` takes it; `watchlist` and `watchlists` as the Desk holds them, a `{tool}` column by its table's name. A pane naming a table or study the Desk no longer holds reads `props: null`; one whose props this Taji cannot read, those stored, which `desks/new` refuses. `left_out` names drawings, alerts on a drawing, ended or paused alerts, an alert's start of the agent, a popup, a chart's view or frozen window, a card's question, on-focus count and count since Keep, another named version of a custom, registered series, answers, notes, symbol notes, documents, `DESK.md` and the capital allocation, each where the Desk holds one. 404 `desk` for a Desk the list does not hold |
//! | `GET /read/desk/<id>/takeaway` | 200 `Takeaway`, the agent's takeaway over this Desk, framed `changed desk/<id>/takeaway` when it is posted, cleared or moved to a renewed chat; every field `null` (its lists `[]`) until one is posted and once cleared; never recorded. 404 `desk` for a Desk the list does not hold |
//! | `GET /read/desk/<id>/playbooks[/<playbook>]` | 200 `Playbooks`, every playbook Taji ships as `GET /read/playbooks` lists them, then those saved on the Desk (`playbooks/write`), each at its seated version, `origin` `yours` (`<playbook>` that one whole, a `Playbook`, the Desk's first; 404 `not_found` for none) |
//! | `GET /read/desk/<id>/playbooks/runs/<run>` | 200 `PlaybookRun`, a playbook run since Taji started as it stands, as `playbooks/run` answers it once it ends: its `studies` and `tables` with their progress, its `gaps`, and its `view`, open from its first table's start; 404 for none. The `agent` token's read marks each `origin` column of its `table`, as the tables read does |
//! | `GET /read/desk/<id>/watchlist` | 200 `Watchlist`, the active list's rows and how every list shows; each row a section or a symbol with its `instrument`, figures (`volume` the quote's own where its provider states one, else Taji's bars'; `computed` the names of those Taji worked out) and `added`: per added column in order its cell `{value, provider, at_utc}`, a product column's newest row knowable now (read each minute and at once on a list or column change, off the app loop), a tool column's on the row's symbol in its stored table, `null` for no row or a null cell. The `agent` token's read marks the custom of each tool column whose table column carries an `origin`, as the tables read does, and the written version serving each product column's product, as `GET /get/<id>.<name>` does. `/describe` gives `3 symbols` |
//! | `GET /read/desk/<id>/symbol_notes[?symbols=]` | 200 `SymbolNotes`, the Desk's Symbol notes, newest edit first; `symbols` (a comma list) narrows them to those items' (`equity:SPY`), and `symbol` or a bare item (`SPY`) is 400 `bad_ask`, the item naming its kind. `/describe` gives `2 symbol notes` |
//! | `GET /read/desk/<id>/drawings/<oid>` | 200 `DrawingRead`, one annotation on the Desk, on any symbol, whichever layout is active, its anchors' `price` a decimal string (`chart/objects/<oid>` prints the number). 404 an id the Desk holds no annotation for |
//! | `GET /read/desk/<id>/notes?from=&to=&author=` | 200 `Notes` in the range by that author, each word optional: `from`/`to` UTC seconds or RFC 3339, both ends inclusive, and `author` an exact match, so `seat:<name>` is one seat's telemetry and nothing else's. No query is the whole log, as before. 404 a bound that is not an instant |
//! | `GET /read/desk/<id>/<path>`, `GET /describe/desk/<id>/<path>` | 200 `Node` and `Line`; `<path>` the rest of the node's path, slashes included: the same nodes for ANY Desk the list holds, active or not: an `<id>` that is not the active one is answered off that Desk's own tree, built per request (`App::tree_of`), and a Desk the list does not hold is 404. Reading another Desk is not switching to it — `GET /` still carries the active one |
//! | `GET /read/catalog?kind=<kinds>&q=<words>` | 200 `CatalogRows` (`{rows: [CatalogRow]}`), every part a desk is composed of, one `CatalogRow` each, folded per request (framed `changed catalog`, and `changed desk/<id>/layout` and `changed desk/<id>/catalog` of the active Desk, when a plugin is seated or unseated, and on every `link` frame and data switch), in this order. `indicator`: each indicator its plugins register, compiled in, shipped beside it (`TAJI_BUNDLED`), `TAJI_PLUGINS` or installed, `id` the `definition` `add_indicator` takes, `name@<version>`, a plugin's script's its bare `name`, so a chart on it follows the plugin, never a Desk custom of its name. `layer`: each enabled plugin's chart layer (`[[ui.layers]]`), `id` `<plugin>.<word>`, `title` its label, `about` its product's `model`'s first sentence. `pane`: each core pane kind, its `needs` the kernel's table of what the window cannot draw it without and its `uses` what it also reads when served, then each enabled plugin's `[[ui.panes]]`, `schema` its props, `forkable` whether `write {from: "<id>"}` starts a written plugin from it. `product`: each core data product, then each enabled plugin's, `id` its `get/<id>` word, `about` and `schema` its `GET /read/routes` row's summary and query words, `columns` its typed rows (`null` for `series`, `economic` and `ipos`, whose rows the route types none of). `playbook`: each shipped playbook, `about` its question, `schema` its params, `desk` whether it has a `## Desk`. `plugin`: each enabled plugin. `origin` is `taji` for the kernel's and a plugin this build adds, else `plugin`; `plugin` and `version` name the plugin a row comes from. An indicator's or layer's row carries `indicator` (`name`, `short`, `category`, `pane`, `defaults`, `plots`) and `schema`, its settings as a JSON Schema: a definition's parameters, then `source` (a def that reads one, `format: "source"`), `calc`, `calc_closes`, `offset`, `origin` and `style`, the binding's look, whose `plots` keys are the outputs; a layer's, one property per word of its product (`enum` its values, `minimum` and `maximum` its bounds) then `style` of its style rows, `category` `Plugins`, `pane` `overlay`, `defaults` its words at their defaults, `plots` `[]`. A plugin's script's `category` is its `[[kernel.indicators]]` row's, else the plugin's id, and `about` its row's, else empty. Every row carries `needs` and `readiness` as `GET /read/plugins` judges them, empty where it reads nothing, and `uses`, what it also reads when served (a core pane's alone, else `[]`), which `readiness` does not judge. `kind`, a comma list, keeps the rows of those kinds, 400 `bad_ask` for a word that is none; `q` keeps those sharing a word with it, best ten first, scored as `read/desks?q=` scores: 3 per query word in `id` or `title`, 1 per one in `about`, ties in catalog order. `GET /` does not inline it, ~400 KB whole: read it by `kind` or `q`. `GET /describe/catalog` is one line, the count of each kind |
//! | `GET /read/catalog/<kind>/<id>` | 200 `CatalogRow`, the row of `kind` holding `id`, an indicator's resolved as `add_indicator` takes it, `name` or `name@<version>`; 404 for none. `GET /describe/catalog/<kind>/<id>` is one line, `<kind> <id> · <title>`, an indicator's or layer's then `· <pane> · <n> plots` |
//! | `GET /read/desk/<id>/catalog[/<kind>/<part>]?kind=<kinds>&q=<words>` | 200 `CatalogRows` (`{rows: [CatalogRow]}`), the catalog of one Desk the list holds: framed `changed desk/<id>/catalog` of the active Desk as `read/catalog` is; every row `read/catalog` serves, then each of the Desk's custom indicators at its seated version (the newest unless a seat moved it back), `origin` `yours`, off its manifest (`id` its bare `name`, so a binding on it follows the seated version, `title` and `indicator.short` its `name`, `about` empty, `indicator.category` `My scripts`, `schema` one property per input with `format: "source"` on a Source input, then `calc`, `calc_closes`, `offset`, `origin` and `style` whose `plots` keys are its outputs, `plots` `[]` for a script with none, each plot's `color` `#2962ff` (`color.blue`) where the script names none, a `char` plot's `char` and `at`, a `marker`'s `shape` and `at`, `computed: true` instead of `colors` for a computed colour); a seated version that no longer compiles is held, its binding faulting `compile`, and listed with no `indicator` or `schema`, `id` and `title` its `name`, `about` why it did not compile; then each playbook the Desk saved (`playbooks/write`), `kind` `playbook`, `origin` `yours`, built as a shipped one's row is (`about` its question, `schema` its params, `desk` whether it has a `## Desk`, `needs` and `readiness`). `kind` and `q` as `read/catalog`'s, over all. `…/catalog/<kind>/<part>` is one `CatalogRow`, an indicator resolved as `add_indicator` does: a registered one by `name` or `name@<version>`, else a custom by `name` (its seated version) or `name@<N>`, which also carries `source` (its Rust) and `expected` (its expected answers, as a write takes them), a version that did not compile answered 200 as it is listed; `…/catalog/playbook/<part>` is a saved playbook, a Desk's first, at its seated version, or `<id>@<N>` at version `N`, its `source` the playbook's file text and `test` `null`, a shipped one's row as `read/catalog` serves it, with no `source`. Every indicator and layer row of it carries `badge`, a `Badge` as `desk/<id>/badge?indicator=` serves it (a built-in, plugin script or layer by its `indicator.name`, a custom by the `<name>@<N>` its row is built from), all off one scan of the Desk's stored studies per read; `GET /read/catalog` has no Desk, so its rows carry none. 404 for a Desk the list does not hold, and for a row neither holds. `GET /describe/desk/<id>/catalog[/<kind>/<part>]` is one line as `describe/catalog`'s, the Desk's own last as `<m> yours`, 404 as the read |
//! | `GET /read/calendar/<class>?from=<yyyy-mm-dd>&to=<yyyy-mm-dd>[&root=<ROOT>][&expiry=<yyyy-mm-dd>]` | 200 `Sessions` — every session day of the class's calendar, or with `root` that futures root's or an option's root's, in the range, both ends inclusive: `calendar` `us-equities` (`equity`, `option`, `index`: an index's `close_utc` ten minutes past the others' on a full day, SPX to 16:10 ET, and theirs on a half day; an option's `root` its OCC root, its `close_utc` 16:15 ET, 13:15 on a half day, on an index or ETF root (`SPY`, `SPXW`) but on the `expiry` day of an expiring PM index series, else, as with no `root`, the equities'), `cme-equity-index-futures` (`future`, `future_option`, and every root but these: 09:30 to 16:15 ET), `cme-globex` (`CL`, `MCL`, `NG`, `GC`, `MGC`, `SI`, `HG`, `ZB`, `ZN`, `ZF`, `ZT`, `6E`, `6J`, `6B`: the same hours, its own name for its own holidays), `cme-grains` (`ZC`, `ZS`, `ZW`: 09:30 to 14:20 ET), `cme-livestock` (`LE`: 09:30 to 14:05 ET, its one session, shut on every NYSE holiday, to 13:05 ET the day after Thanksgiving and 13:15 ET on Christmas Eve) or `cme-crypto` (`BTC`, `MBT`: 09:30 to 16:15 ET, its Globex day from 17:02 ET the weekday before to 17:00 ET), `ext_open_utc`/`ext_close_utc` the extended session, 04:00 ET to four hours past the close (on CME the Globex day, from its open the evening before, the Friday before on `cme-crypto`, to its Globex close, or its regular close on a short day; `null` for an index, an option and on `cme-livestock`, which have one session). A day it does not list is closed. 400 an unknown or continuous class (`crypto`, `forex`), a missing or malformed `from`/`to` or `expiry`, `to` before `from` or a range over 400 days |
//! | `GET /read/seasonals?symbols=<item>[&years=3]` | 200 `Seasonals` — the details Seasonals off one item's daily bars (`equity:AAPL`, as `get/bars` takes it) through `Hub::get` (the provider rule every bars read uses) from Jan 1 of `years - 1` years back (UTC) to the end of today: `years` newest first, at most `years` (1 to 10, default 3), each a UTC calendar year, `points` one per held close of a price above zero. No bars is 200 `years: []`; a read refused answers its usual refusal body and status (a span the store lacks is 409 `fetch_first`). More than one item, a malformed one, a `years` outside 1 to 10 or another word is 400 `bad_ask` |
//! | `GET /describe/<path>` | 200 `Line`, the node's one-line description, else 404; a process plugin's node's line ends `; computed by <its id>, not a Taji study` |
//! | a verb, `<node>/<verb>` | JSON body; 200 `Changed`, `seq` set where its row names one: the `/ws/live` number of the last frame the verb sent, so a frame whose `seq` is at or past it covers the change (a verb that sends none names none); 400 `bad_ask` a bad word or body; 404 `no_node` no such node or verb; 409 `declined` the model's or the apply's refusal of an ask that parsed |
//! | `POST /verb/trading/<acct>/draft/{stage,edit}` | `DraftStaging` or `DraftEdit`, the draft's own fields their `DraftTerms`: a key absent keeps it, `null` clears it, a value sets it (`session: null` returns it to the default: the clock's for a limit, regular otherwise; a chosen session is sent as chosen; a limit defaulted to the clock's extended hours carrying pairs is sent in the regular session, its bracket working from 09:30 ET, since no venue takes a bracket beside extended hours, and pairs beside a chosen extended or 24h session are 409 `extended_bracket`, the ticket's `controls` serving those chips and `exits` disabled with that `reason`, and its `outside_rth` the session the window's "Fill order outside RTH" sends, the one holding the hour: `24h` at night, else `extended`); `stage` takes them beside `{symbol, price, spot, side}`, `symbol` an item (`equity:RKLB`; bare text 400 naming `equity:<it>`), which the draft node's `symbol` echoes, and `edit` writes them onto the seated draft, naming `rev`, the draft's as the editor read it (the ticket's or the draft node's, or its own last `stage` or `edit` answer's): 409 `stale_draft` (`draft/place`'s refusal) once another seat replaced it, nothing edited. `stage` also takes `object`, the id of the chart drawing it came from, which the draft node carries until the next stage, and `replaces`, a working order's `intent_id` that `place` cancels first (the node's `replaces`, `null` absent; an `edit` keeps it): 409 `{"error": "not_working", "reason"}` unless it is an unfilled working order of the hand's or the agent's on the draft's symbol, no plan's (`<id> is the plan's; edit the plan`), not placed outside Taji (`<id> was placed outside Taji; reprice it, or cancel it`), not `the venue holds <id> inside a bracket group; reprice it, or cancel the group`, with no `reprice in flight`. `pairs` is `[{take?, stop}]`, each a price or `{unit, value}` off the anchor (`unit` `ticks`, `pct` of the anchor, `usd` over the pair's own share of the size, `balance_pct` of equity; whole ticks of the symbol's own increment, a take's the nearest and a stop's floored in every unit, so it never sits farther off than stated; 400 `<symbol> has no known tick; state a price` on a symbol whose tick Taji does not know (a crypto or forex pair); 400 `a pair's distance is above zero`, `<take\|stop> is under one tick`, `usd needs the contract's point value`, `balance_pct needs the account's equity`, `a risk budget sizes off the stops; state usd exits on a qty`), the quantity split evenly over them, the remainder on the first; at most one stop-only pair (the runner, sent as an OTO), and each leg on its side of the anchor (`price`, `spot` for a market entry): a Buy's take above it and its stop below, a Sell the reverse. `{stop, takes?, runner?}` is sugar in prices: one pair per take at that stop plus a stop-only runner unless `runner: false`, `stop` alone one stop-only pair. `order_type` (`limit`, `stop`, `stop_limit`, `market`, `trailing_stop` with `trail: {amount}`\|`{percent}`, `moo`, `moc`, `loo`, `loc`) OVERRULES the quadrant, which infers `limit` or `stop_limit` (`stop` off an equity); `limit` is a `stop_limit`'s limit price, unstated or `null` at the stop, which the draft node's `limit` reads (`null` off a stop limit); a future, an option or a pair takes `limit`, `stop` or `market` alone, and a pair's `tif` starts `GTC`. `risk_budget` sizes floor(budget ÷ the mean per-share distance to the stops); with none, `notional` sizes a crypto pair in dollars, floor(notional ÷ price) to the pair's step (eight decimals with none), the draft node carrying it, and a `qty` without it clears it. `risk_pct` is the budget as a percent of the row's equity, to the cent toward zero (400 `risk_pct is above zero`, `risk_pct needs the account's equity`, `risk_pct risks under one cent`; 400 `risk_budget or risk_pct`); `funds_pct` sets `qty` to that percent of the row's buying power for the class at the anchor, floored to the lot (a pair's step), clearing `risk_budget` and `notional` (400 `funds_pct is above zero`, `a spread is sized by sizes, not funds_pct`, `funds_pct needs buying power and a point value`, `funds_pct buys under one unit`; 400 `funds_pct or a size` beside `qty`, `notional`, `risk_budget` or `risk_pct`). An `edit`'s `side` flips the draft as a restage would: its shape kept, its pairs mirrored about its price (the spot for a market, moo or moc entry) unless `pairs` restates them, a stop limit's limit about its stop, its `chase` and `object` dropped (400 `a spread's side is its legs'`; 400 `side is buy or sell`). Every price lands on the instrument's ticks where Taji knows them, else the cent for an equity or option, else as given. An `edit` of `price` carries every pair and a stated limit by the entry's delta. `chase` `{every_secs, step, cap, then?}` as `orders/<class>/place` takes it, on a limit without pairs or `replaces` (400 `a chase takes no bracket`, `a replace takes no chase`, and `<acct> does not replace a <class> order` where the row cannot walk it); `place` holds it to the venue and the tick as that door does, framing the refusal `failed trading/<acct>/draft`; the draft node carries `chase`. `legs` (1 to 4 `{instrument, side, ratio, effect?}`, `kind.Spread.legs`' own spelling, options on `symbol`; else 400 `legs is 1 to 4 {instrument, side, ratio, effect?}`) makes the draft one spread at `net` (`{"Debit": <px>}`, `{"Credit": <px>}` or `"Even"`), `qty` its combos (default 1), or `sizes` the contracts per leg, the legs' ratios their quotient by the greatest common divisor and `qty` that divisor (400 `sizes is one whole count ≥ 1 per leg`, `sizes are a spread's`; 400 `sizes or qty`; an `edit` stating `sizes` without a `net` re-mids it), `tif`, `session` (default regular) and `chase` on its net: a `stage` with `legs` reads no `price` or `side`, and a stage stating no `net`, an `edit` naming `legs` without one, or `net: null` sets it at the legs' mid on its net tick (Taji's ladder for the contract, half away from zero; the cent with none), its word the mid's sign, answering once quoted (409 `declined` `no net quote: …`; on a live row a mid off an `indicative` or `delayed` feed is refused 409 `declined` `<provider> quotes these legs off its <feed> feed, not OPRA: state a net to rest a live spread`). 400 `a spread is 1 to 4 option legs on its symbol`, `a spread takes no pairs, risk_budget, notional or trail`, `a spread replaces no order`; the draft node carries `legs` and `net` (`[]` and `null` off a spread). A spread's `exits` `[{take?, stop}]` are net-priced, positive amounts in the net's word (a credit's stop above it and take below, a debit's the other way), the combos split evenly over them (the remainder on the first), and Taji supervises them on the net from the entry's first fill, as `orders/option/place`'s `Spread.exits`; they never move with the net: 400 `exits are a spread's; a single leg takes pairs`, `an even spread takes no exits`, `a credit's stop is above its net and its take below`, `a debit's stop is below its net and its take above`, `more exits than combos`, 400 `exits is [{take?, stop}]`; the node carries `exits` `[{take, stop, qty}]` (`[]` with none). 200 `DraftSeated`, the draft seated with its size re-derived; 400 the model's refusal, `one stop-only pair at most`, `a take rests past the entry`, `a stop rests past the entry`, `a leg is not a price`, `qty is whole contracts or combos`, `a trailing stop is day or gtc`, `<class> takes limit, stop or market`, `notional sizes a crypto pair`; 400 `price is a price` for `price: null`, `pairs or stop and takes` for both forms, `trailing_stop takes trail`. `track` (`"bid"`, `"mid"`, `"ask"`; `null` clears, absent keeps, a stage none) makes a limit's `price` (a spread's `net`) follow that side of its live quote, the ticket's `track` and `controls.track` reading it and the draft node's `track` echoing it, until the place: stating `price` or `net` as a value without `track`, or an `order_type` other than `limit`, clears it (`net: null`, `legs`, `sizes`, `side` and `qty` keep it), and `track` beside an `order_type` other than `limit`, or on a stage inferring another shape, is 400 `bad_ask` `track is a limit's or a spread's`. A `stage` stating `order_type` `stop` or `stop_limit` whose stop is through the market off the newest bid and ask of a live quote stream of the symbol (never a vendor read), a buy's under the ask or a sell's over the bid, is 409 `through_market` `Selected price isn't valid for this order type: a buy stop at <px> is under the ask <ask>`, nothing staged; no live stream, a delayed one, or no quote on the stop's side passes, the venue judging it; a `qty` at or under zero is 400 `bad_ask` (`qty is above zero`) before anything is staged; 409 `nothing_staged` on `edit` with no draft, 409 `live_intent`/`not_live`; 409 `one_click_off`/`settling`/`not_bound`. On the `agent` token a `stage` over a draft the user or their pane staged, or an `edit` whose `side` flips one, is 409 `draft_occupied` `the ticket holds the user's own draft; to place an order, give its terms as draft on draft/place`, the draft kept; any other `edit` of it leaves it theirs, and an agent's draft is any agent's to stage over. On that token a 2xx `stage` or `edit` records each Desk custom the token has read since its last order (`GET /read/approvals`' `origin`, peeked, not taken) as the ticket's `actor.origin` and frames `changed trading/<acct>/ticket`; a refused one records nothing. `stage` also takes `compare`, the agent's alone (400 `bad_ask` `compare is the agent's` on another token), a kept comparison's id (`desk/<id>/instruments/compare`'s `cmp-<n>`; 400 `bad_ask` `no compare <id>: compare again` once dropped, nothing staged), which a 2xx records as the ticket's `actor.instruments`, its `staged` the row the draft trades; an `edit` keeps it, one naming `side` drops it, and a stage without `compare` records none. Both take `rationale`, the agent's alone (400 `bad_ask` `rationale is the agent's` on another token), plain text up to 500 characters (400 `rationale is at most 500 characters`), served as the agent draft's `actor.rationale`; an `edit` without one keeps it, and one on a draft the user staged records none. |
//! | `POST /verb/trading/<acct>/draft/clear` | `OneClick`: the staged draft dropped: 200 `Changed`, also when none was staged; on the `agent` token 409 `draft_occupied` (`draft/stage`'s) for a draft the user or their pane staged, the draft kept; 409 `one_click_off`/`settling`/`not_bound` |
//! | `POST /verb/trading/<acct>/draft/place` | `DraftPlacing`: `rev`, the staged draft's as the sender was shown it (the ticket's, or a `stage`/`edit` answer's), or `draft`, the order's own terms, the ticket neither read nor written: 400 `bad_ask` `draft/place takes the rev of a staged draft, or the order's terms as draft` with neither or both. `draft` is `draft/stage`'s body, a member `null` left out, that leaves Taji no choice: 400 `bad_ask` `draft needs an intent_id, so a repeat is not a second order`, `draft states its order_type`, `a stop_limit states its limit`, `a spread states its net and each leg's effect`, `draft states one size: qty, sizes, risk_budget or notional`, `draft states its size, not a percent`, `risk_budget needs a stop, an entry price and a known point value; send qty`, `a market order states qty, not notional`, `the draft sizes nothing to send`, `draft states each exit as a price`, `takes states runner: whether part of the size rides the stop alone`, `each exit covers at least one whole share`, `exits ride a limit or market entry`, a term its order goes out without (`limit is a stop_limit's`, `trail is a trailing_stop's`, `runner goes with stop and takes`, `net is a spread's; a single leg takes price`, `price is a single leg's; a spread takes net`, `side is a single leg's; a spread's legs state theirs`, `order_type is a single leg's; a spread rests at its net`, `a market, moo, moc or trailing_stop order rests at no price: price is its spot`, `a session off regular is an equity or option order's`), `<track, replaces, object or compare> is a staged draft's`, `<live or one_click> goes beside draft`; 409 `declined` `<symbol> has a plan; nothing was sent` for one with exits over a plan; its `tif` left out is the class's default, its `session` regular hours whatever the clock says. Held for approval, the order its card shows is the one approving sends. As it is sent, held or not, it is refused where it would no longer do that, nothing sent: 409 `moved` `<symbol> on <acct> is now <net>: this would sell <n> and open a short of <n>, not reduce your position; nothing was sent` for one that reduced the position as it was built and would not now, by what is held less what the other entries on its side still have to trade (`…is now <net>, and a sell of <n> is already working: …`), or `what <acct> holds of <symbol> is not known now, so this may not reduce your position; nothing was sent`; 409 `through_market` for a stop entry through the market (below), an exit's stop it has passed (`the stop at <px> is over the bid <bid>: it would be stopped out at once; nothing was sent`, a sell's `under the ask <ask>`) or a market entry's take (`the take at <px> is not over the bid <bid>: it would be taken at once; nothing was sent`), on the symbol's live quote stream, else one quote waited on for 2 s: with none, a delayed one or one over a minute old the venue judges. Refused as it is sent it is one `rejected` outcome in the answer's words, its order `Rejected`. It answers and frames on `trading/<acct>/orders/<id>`, where a staged draft's is `trading/<acct>/draft`, or the order's own node where the venue moved it in place. 409 `expired` `expired at <hh:mm:ss>, arrived <n> s late; nothing was sent` when it reaches the kernel past its `expires_ms`, the draft kept, judged as it arrives, so one held for approval is sent when approved, 409 `{"error": "stale_draft", "reason": "the draft changed since it was read; nothing placed"}` once another is staged or while a place is out on it, nothing framed; on the `agent` token a `rev` naming a draft the user or their pane staged is 409 `draft_occupied` (`draft/stage`'s), nothing parked; the draft read once here is what is placed, a tracking draft at the price it holds at the claim, which nothing re-prices while a place is out on it (a refused place releases the claim and tracking resumes). The live-intent rule, repeated (409 `live_intent`/`not_live`, `one_click_off`, `settling`): a staged draft's own `live` authorizes nothing. `intent_id`, a UUIDv7 the sender mints (another version 400 `bad_ask` `intent_id is a UUIDv7 the sender mints`), is the id the order goes out under, the kernel minting one where it is omitted: a repeat whose order Taji has recorded on an account, refused there or not, answers 200 `IntentSent` `{node: trading/<acct>/orders/<id>, intent_id}` and places nothing; one naming another account's order, another sender's or one of other terms (another `rev`, another `draft` however either is spelt, or, where no `draft/place` sent it, another instrument or side) 422 `intent_id_reused`; one while a place under it is under way 409 `in_flight` `an order under <id> is being placed; send it again once that answers`; one whose approval was declined, refused or expired 409 `state` (any verb, below). An id is kept as long as Taji keeps the order's record: no expiry. Beside a draft that is a working order's `reprice` (below) it names no order: the answer's `node` and `intent_id` do, and a repeat, its draft spent, is 409 `nothing_staged`, or 200 naming that order while its approval is listed. 202 `IntentSent` once the order is recorded or placed, its `intent_id` the order's (the one replaced where the venue moves it in place); a place refused before its order is recorded answers that refusal (409 `declined`, `moved`, `through_market`, `not_working`, `arming`), never a 202, and frames `failed` too, so it may wait for commands already running on that account; each order it places framed `changed trading/<acct>/orders/<id>`: at a row that holds a pair natively one bracket per take pair and one OTO for the stop-only pair, each an `Order` with one tranche, else the plain entry with the legs supervised; at a row whose class declares `multi_bracket` (a futures venue) a limit entry whose every share rides a take is ONE `Order` with a tranche per pair instead, every tranche bound to it. A spread draft is ONE `Spread` with its chase and its `exits` as tranches (the combos split evenly, the remainder on the first), held to `trading/orders/option/place`'s net word, chase and tick, a refusal of those framed `failed trading/<acct>/draft` and the venue's on its order. 409 `declined` `<the ticket's drops>; clear the pairs` when the pairs cannot ride this row. 409 `held_exits` (as `plans/arm`'s) when the draft leaves a leg Taji holds itself, its `exits` or a pair the row would not seat on the entry, and `held` is not `true`, the draft kept. 409 `nothing_staged` with no draft to `edit` or `place` and 400 `continuous` on a draft whose symbol is a continuous future (`@ES`); every refusal of the place itself frames `failed` on `/ws/live` once: on `trading/<acct>/orders/<id>` where it names an order, else on `trading/<acct>/draft` (a bracket's on `trading/<acct>/plans/<item>` and again on `draft`). Every place spends only the draft it placed, one staged meanwhile staying. A draft that `replaces` an order and moves only its price, on a row that re-prices that shape in place, is that order's `reprice` (the same id where the venue replaces it); any other cancels it as a reprice's fallback does and places only once the venue confirmed the cancel, after which it replaces nothing: 409 `not_working` (the stage's words) when the order no longer qualifies, and the same words, ending `; nothing placed`, framed `failed trading/<acct>/draft` when it stops qualifying before the place runs; a cancel that filled instead places nothing, framing `failed trading/<acct>/orders/<id>` `filled before the move · nothing re-placed`, and one the venue has not confirmed within its wait places nothing, framing `The cancel hasn't been confirmed; the old order may still be working and the change was not made`; the draft kept either way. A stop through the market as `stage` refuses one (the quadrant's stop limit over the last and under the ask included) is 409 `through_market`, framed `failed trading/<acct>/draft`, the draft kept; 409 `not_bound` |
//! | `POST /verb/trading/<acct>/plans/{draft,open}` | `symbol` an item as `draft/stage` takes it, echoed on the plan node. An account holds one position management per item, each its own node `trading/<acct>/plans/<item>` (`<item>` the item, a space, `/`, `%`, `?`, `#` or a byte outside printable ASCII in it as `%XX`), and `plans` lists them all; `open` over an unarmed one replaces it, over an armed one is 409 `declined` `<item> has an armed plan; …` and nothing changes (409 `arming` while an arm is in flight; 409 `live_intent`/`not_live` the live-intent rule); `PlanDrafting` over the shares held (a venue-held position's net and basis, adopted at `plans/arm`) or the staged draft, for the model's own plan — the staged draft's pairs, the configured ladder otherwise — and `PlanOpening`'s `pairs` (prices: a `{unit, value}` is 400 `a plan's pairs are prices`) or its sugar `{symbol, stop, takes?, runner?}` for one written by hand: `{symbol, stop}` alone is one stop-only pair (an OTO over an order; over shares a venue stop where the row rests one within its depth, else a stop Taji holds), `{symbol, stop, takes}` one pair per take at that stop plus a stop-only runner unless `runner: false`. A stop, the sugar's or a pair's, is a price or `{on, le\|ge, judge?}`: a stop judged on another symbol, `on` an item (400 `on is an item, as index:SPX`), exactly one of `le`/`ge` a positive price in `on`'s points (400 `le or ge: one price`), `judge` `"tick"` (default) or `{"quote": "bid"\|"ask"\|"mid"}`; a take never takes one, a spread refuses one (400 `a spread's stop is its own price`). It is held by Taji only (`plans/arm` `held: true`, `trading/exits`); its leg and tranche rows read `on`, and the plan node's `risk_partial` is `true`: no risk is read off a level in another symbol's points. `runner` absent is `true` on both (a stop-only pair beside the takes); `false` puts every share on the takes so each rides its own venue bracket. Each pair is one tranche, `tp{n}` in pair order; its legs read `TP{n}` and `SL{n}` on `plans/<item>/legs`, each with the `id` that `orders/<id>/{reprice,cancel}` takes and `seat`, the id of the venue order holding that pair over held shares (an OCO, a lone GTC limit or stop), `null` where Taji holds the leg, the plan is unarmed, or the pair rides an entry's bracket. 200 `Changed`, `node` `trading/<acct>/plans`, 400 `pairs or stop and takes`, 400 the model's refusal and the draft's clamp words; 409 `one_click_off`/`settling`/`not_bound` |
//! | `POST /verb/trading/<acct>/plans/legs/create` | `PairDrawing`, `symbol` an item as `draft/stage` takes it, at least one of the others, `stop` a price or `plans/open`'s `{on, le\|ge, judge?}`: 200 `Changed`, exactly the legs named written to the item's plan (a new one opened over the shares held or the staged draft when it has none), never a leg not named: a take takes the runner's shares as a new `tp{n}` with the runner's stop or none, else where no share has a stop a take-only `tp{n}`, the shares re-split evenly; a stop goes under every tranche without one, else is the stop-only runner, re-split evenly; both are one more pair; on an armed position plan 202 `Changed`, each venue seat whose quantity or legs changed cancelled (confirmed) and placed again (a pair an OCO, a lone take a GTC limit, a lone stop a GTC stop) at its quantity less what the cancelled order filled, nothing placed when none is left, then `changed plans/<item>`; on any refusal the pre-edit seats rest and `failed plans/<item>` says so with the plan unchanged; on an armed plan a stop on another symbol is first read against `on`'s live price: 409 `no_feed` without one in 3 s, 409 `declined` `<on> <judge> is <price>, already past the stop <level>; nothing changed` when reached, nothing changed. A leg's `orders/<id>/cancel` on an armed position plan re-seats the same way; 400 `a pair names a take or a stop`, 400 the clamp words, `one stop-only pair at most` or `every share has a stop; name the stop too`, 409 `held_exits` (as `plans/arm`'s) when the plan was armed without `held` and the pair would be Taji's, nothing changed; 409 `arming` while an arm is in flight; a leg's `reprice` or `cancel` (`orders/<id>/…`) that would do the same is refused the same words, framed `failed`; 409 `one_click_off`/`settling`/`not_bound` |
//! | `POST /verb/trading/<acct>/plans/arm` | `Arming` (`symbol` an item; `plan_rev`, required, the plan node's `rev` as the sender read it, which every change to the plan moves: 409 `rev` when the plan reads another or none, 409 `arming` while an arm is in flight, nothing armed, 400 `bad_ask` for one that is not a whole number; `rev` exactly when the plan's entry is the staged draft, as `draft/place`'s: 400 `bad_ask` `arming a staged entry names the draft's rev`, 409 `stale_draft`, and that draft is the entry sent) — that item's unarmed plan sent, every other management untouched. Over a venue-held position, that position adopted into the book first. Over an order, the entry's slices, each pair riding its slice's venue group; over held shares one venue order per tranche within the row's depth: an OCO for a pair, a GTC limit for a lone take, a GTC stop for a lone stop where the row rests a standalone stop, and the rest are legs Taji holds itself (`trading/exits`), which trip only while Taji runs with a live feed: without `held: true` such a plan answers 409 `{"error": "held_exits", "reason", "legs", "remedy"}` naming them (`SL1`, …) and what accepts them, and nothing is sent; 409 `{"error": "no_feed", "reason"}` when no live stream would judge a held leg (the hub opens none, or a tick stop's quotes give no print within 3 s), nothing sent (a feed lost after that check frames `failed plans/<item>` `no_feed: <why>` on a 202). A stop on another symbol (`on`) opens no 1m feed: its symbol's live stream instead, read before anything is sent, 409 `no_feed` when only a delayed source streams it or no live price arrives in 3 s, 409 `declined` `<on> <judge> is <price>, already past the stop <level>; nothing changed` when the level is reached, nothing armed. 202 `Changed`, the outcome framed on `/ws/live`: `changed plans/<item>`, or `failed plans/<item>` with nothing armed and every accepted pair cancelled — `the venue refused k of n protective seats` (a refused seat is never Taji-held). A plan node reads `held`, the opt-in an armed plan was given, `true` too once a refused close puts back any of its legs held in Taji, saved so a relaunch keeps it; 409 `one_click_off`/`settling`/`not_bound`/`live_intent`/`not_live` |
//! | `POST /verb/trading/<acct>/plans/disarm` | `PlanItem`: 404 `no_plan` (`no armed plan on <symbol> to disarm`), else 202 `Changed`: every pair and entry that plan placed cancelled (confirmed), executed or not, the legs Taji held released (`trading/exits`), the plan kept unarmed with `held` false, `changed plans/<item>` and `changed orders/<id>` each; `failed plans/<item>` `disarmed; <n> <symbol> shares are unprotected` when shares the plan covered now rest bare, `… may still rest, reconcile` appended for a cancel left unresolved; a cancel the venue refuses (a 429) leaves that order resting and bound and the plan armed with its held legs, `failed plans/<item>` `not disarmed; <id> still rests: the venue refused its cancel (<why>)`, `; <n> <symbol> shares are unprotected` for the seats it did cancel, `; the plan stays armed`; 409 `one_click_off`/`settling`/`not_bound` |
//! | `POST /verb/trading/<acct>/plans/discard` | `PlanItem`: that item's unarmed plan dropped, nothing sent: 200 `Changed`, 404 `no_plan` (`no unarmed plan on <symbol> to discard`); 409 `one_click_off`/`settling`/`not_bound`/`arming` |
//! | a verb, `<node>/<verb>` | 202 `Changed` for a verb that reaches the venue: the model has it, and the outcome arrives on `/ws/live` as the model's own `changed` or `failed` |
//! | `POST /verb/trading/orders/<class>/{route,place,preview}` | `<class>` one of `equity`, `option`, `future`, `crypto`, `future_option` (404 any other word); `OrderPlacing`, `ref_price` on an option, one contract or a `Spread`, per share (a 1.00 debit costs $100 a combo); omitted, a spread's is its max loss per share, a close's its net, one contract's the price the order names (an OCO's highest), else the contract's own quote, a buy at the higher of its ask and last and a sell at its last, dated at the quote — `kind` an `OrderKind` as its serde JSON, externally tagged, its class its instrument's: `{"Order": {instrument, side, qty, entry?, exits?, tif, session?, notional?, effect?, constraints?, chase?}}` or `{"Spread": {legs: [{instrument, side, ratio, effect?}], qty, net, tif, session?, constraints?, chase?, exits?}}` (a leg's `instrument` its contract's item, `option:SPY261016P00500000`), a `Spread`'s `net` `{"Debit": px}`\|`{"Credit": px}`\|`"Even"`, 400 `the legs quote a credit of 1.20; net says debit` where the legs' net mid lies on the other side of its word, and its ratios in lowest terms (400 `ratios 2:2 are not in lowest terms`); `chase` `{every_secs, step, cap, then?}` on a `Limit` order without exits or a `Spread`: the kernel moves the working price `step` toward `cap` every `every_secs` seconds through the venue's replace (the same as `reprice`), holding its price while the order's own session is shut, `then` `hold` (omitted, rest at the cap), `cancel` (one interval past it) or `cross` (one interval past the cap, a backtest fills at the legs' natural; live, a spread is replaced to its natural each interval, another kind rests at the cap, noted), amounts in the order's own words (a credit's cap lower than its start, an even spread's a debit); 400 `cap 1.45 is not past the start 1.20 (a credit's cap is lower)`, `step 0.01 is under the tick 0.05`, `step 0.50 is over the 0.25 between 1.20 and 0.95`, `a chase needs a limit or a net price`, `<handle> does not replace <a class> order` where the row declares no replace of the class; the order's row carries `chase` `{price, steps, cap, next_at, state, note?}`, `state` `chasing`\|`at_cap`\|`ended`, `note` why it ended (`chase ended: filled`, `cancelled`, `repriced`, `cancelled at cap`, the venue's words with `; resting at <price>`, or `relaunch; resting at <price>`: a walk survives a reboot inside the running kernel, not a relaunch) or holds (`held: <SYM> session shut`, no cancel at the cap until it opens), `null` on an unchased order; a `Spread`'s `exits` tranches `{qty, take?, stop: {price}}` priced on the net in its word (a credit's stop above it and take below, a debit's the other way; 400 `stop 0.60 is under the credit 1.20: a credit's stop is higher`), their `qty` summing to `qty`, routed with the entry alone and held by Taji on every venue: from the entry's first fill, on each row of its live-only `spread:` `quotes` stream (`/ws/market`'s) the net is judged by `spread_stop` and a trip places the reversed spread, every leg `Close`, at its natural as the owner's `{"Exit": …}`, a tranche's take and stop one OCO; a stream not live leaves no net: each tranche still `supervised` notes `no net quote: <why>` (`<leg>: <why>` where a leg took it down) and nothing is judged until it is live again, when the first net past an exit fires, the span framed once per spread `failed` `spread <id> on <account>: not judged from <UTC> to <UTC>: <why>; a cross in it is not read back`; a spread with `exits` no source streams live is refused before its submit, nothing sent (`no source for <spread>: <leg>: …`); the row carries `exits` `[{tranche, qty, take, stop, state, net, sent, note}]`, `state` `supervised`\|`suspended` (`note` `crossed its <stop\|take> <price> at <UTC> while Taji was closed`: the first net after a relaunch or its read back was past it, framed once `failed` `flagged: spread <id> tranche <n> on <account> <note>; not sent: close it`; never judged again, it ends with the position)\|`sent` (`sent` the close's intent id)\|`failed` (`note` the venue's words, or why nothing was sent)\|`ended` (`note` `cancelled`, `entry <state> unfilled`, `released: flat`, or `not supervised: relaunch` for one that ended before a relaunch: a tranche still `supervised` or `suspended` is held again at boot), `null` on any other order, `instrument` `{"Equity": {symbol}}`\|`{"Option": {root, expiry, strike, right}}` (`root` the OCC series, `SPXW`)\|`{"Future": {root, year, month}}` (`ESZ26` is `{"root": "ES", "year": 2026, "month": 12}`)\|`{"FutureOption": {contract}}`\|`{"Crypto": {pair}}`; `entry` an `Exec`, `exits` tranches `{qty, take?, stop: {price, limit?, adjust?}, oca?}` on the closing side, `take` a limit and `stop` a stop or stop-limit, each tranche's `qty` what it exits and their sum `qty`, an exit riding a `Market`, `Limit`, `Stop` or `StopLimit` entry; without `entry` one tranche against what is held, `side` the closing side; the word is the shape's: no exits the entry's own, one tranche `bracket` with a `take` and `oto` without, two or more `multi_bracket`, no entry `oco`, a `Spread` `multi_leg`. On an equity `session` `regular` (omitted) \|`extended`\|`24h`, a limit off `regular` (400 else; a venue that does not send the session refuses it `unsent`), `notional` an equity's or crypto's with no exits, `entry` also `TrailingStopLimit {trail, limit_offset}`, `Mit`, `Lit {trigger, limit}`, `Mtl` and `Auction` (the pre-open auction at a limit, `Day` alone; no venue declares it) and `tif` also `Dtc` and `{"Gtd": "YYYY-MM-DD"}` or a datetime with its offset (none 400), each sent by a gateway venue alone and refused `unsent` elsewhere, and `Gtx`, which no venue sends on an equity, and `EndOfWeek`, `EndOfMonth` and `NextEndOfMonth`, an OAuth venue's durations, sent by it alone; a tranche takes `oca?` (`cancel_with_block` omitted, `reduce_with_block`, `reduce_non_block`: a fill cuts the other exit; the word `oca`, a gateway venue alone, refused `unsent` elsewhere) and its stop `adjust?` (`{at, to}`, `to` `{"Stop": px}`\|`{"StopLimit": {stop, limit}}`\|`{"TrailingStop": {stop, trail}}`: once `at` trades the stop becomes `to`; the word `adjust`; a gateway venue adjusts a bracket's or OTO's stop alone). On an option `session?` `regular`\|`extended`\|`24h`, off `regular` the agentic venue alone but `extended` on a gateway venue's option order without exits, and `constraints?`: on one contract the words IB sends on an option, `discretionary_price`, `discretionary_to_limit`, `show_only`, `non_display`, a `peg` other than `best`, the ATS-route peg words, `price_mgmt`, `marketable_to_bbo`, `imbalance_only`, `post_to_ats`, `duration_secs`, `add_liquidity` and `book_only` 400 `this option kind takes no <word>: IB takes it on STK`, and on a `Spread` `route`, `all_or_none`, `block` and `algo` alone (else `… IB takes it on OPT`); every other field refused; an option order's `entry` also `Vol {volatility, per, continuous?, reference?, stock_range?, hedge?}` (IB's volatility order, the word `vol`: `volatility` a fraction > 0 per `daily`\|`annual`, `reference` `nbbo_average` (omitted)\|`nbbo`, `stock_range` `{lower, upper}`, `hedge` `{exec: "Market"\|{"Limit": px}}` IB's delta-neutral order on the underlying; `Day` or `Gtc`; a gateway venue alone, refused `unsent` elsewhere); an option order with exits (a bracket's or OTO's `effect` `Open`, an OCO's `Close`, regular session) the refresh-token venue and a gateway venue; an option `Spread` 1–4 legs on one underlying. On a future `entry` also `TrailingStop`; its bracket, OTO and OCO (the equity groups' fields less `session`) the refresh-token venue and a gateway venue, its `multi_bracket` (a `Limit` entry; one venue strategy that offsets each exit from the fill) a futures venue alone; a future `Spread` 2–4 dated futures on one root, a buy and a sell among them, no contract twice, `constraints` `all_or_none` and `algo` alone, one BAG on the legs' one exchange, a gateway venue alone, `ref_price` dollars per spread, required and at least the net. A future option's `contract` `NQZ26 C30750`, a trading class other than the root a third token, `NQZ26 C30500 Q1A`, `CLZ26 C80 LO`, required where IB lists one (`algo` `ad` alone), its order, bracket, OTO and OCO a gateway venue alone; `ref_price` dollars per contract, omitted the point quote's mid × the contract's `facts.multiplier` (`get/instrument` on a gateway venue), and a place with either unknown ends `failed` naming `ref_price`. On a crypto `tif` also `Minutes`, IB's limit cancelled unfilled after five minutes, sent by a gateway venue alone and refused `unsent` elsewhere. An option's or crypto's `entry` also `TrailingStop`, sent on the refresh-token venue's or a gateway venue's option and refused `unsent` elsewhere; unknown fields refused; the `constraints` words are `all_or_none`, `activate` (price rules; each rule's keys pick its kind and word: `{symbol, predicate, price, join?, trigger?, judge?}` `activate` (`judge` as `plans/open`'s `on`: `"tick"` or `{"quote": "bid"\|"ask"\|"mid"}`, Taji's, held by Taji on any row whose venue trades the class and never sent; beside `trigger`, the venue's, 400 `a price rule's trigger is the venue's and judge is Taji's: name one`), `{symbol, predicate, volume}` `activate_volume`, `{symbol, predicate, percent}` `activate_change`, `{predicate, cushion}` `activate_margin` (the margin cushion, 0–100), `{symbol, class}` `activate_fill`), `activate_at`, `trigger` (`double_bid_ask`\|`last`\|`double_last`\|`bid_ask`\|`last_or_bid_ask`\|`midpoint`, on the order's own stop or a price rule), `rules_cancel` (the rules or `activate_at` cancel instead of activating) and `rules_outside_rth`, each beside a rule or `activate_at`, `route`, `peg` (`best`\|`mid`\|`market`\|`best_passive`\|`{"bench": {symbol, start, reference, change, reference_change, decrease?}}`), `peg_offset` (`{"Amount": x}`, or `{"Percent": p}` on `best` off the ATS route; > 0), `peg_offset_half` (> 0), `peg_min_qty`, `peg_compete_size` (the last three on the ATS route, each beside `peg`), `show_only`, `non_display`, `add_liquidity`, `book_only`, `discretionary_price`, `discretionary_to_limit` (IB's D-Peg), `min_qty` (1 up to a whole `qty`), `sweep_to_fill`, `not_held`, `active` (`{start, end}` on a Gtc beside a `scale` or the `ad` algo; a gateway venue sends today's (UTC) alone), `inactive`, `randomize_size`, `randomize_price`, `price_mgmt`, `marketable_to_bbo`, `imbalance_only` (a Moc, Loc, Moo or Loo), `post_to_ats`, `duration_secs` (seconds > 0, on a Gtd, whose date it replaces), `scale` (`{level_size, increment, sub_level_size?, adjust_value?, adjust_interval_secs?, profit_offset?, auto_reset?, init_position?, init_fill_qty?, random_percent?}` on an unpegged limit), `algo` (an `Algo` on a limit, a gateway venue's algo working it, its members that strategy's alone, another 400, its values validated by the venue (a refusal reads on the row's `why`); on an equity every strategy but `balance_impact_risk` and `min_impact`, which work an option or combo alone; on a future, a future spread's included, the ones IB lists for FUT, `ad`\|`adaptive`\|`dark_ice`\|`percent_of_volume`\|`pct_vol_px`\|`pct_vol_sz`\|`pct_vol_tm`\|`twap`\|`vwap`, on a future option `ad`, another refused `unsent`), `block` (an ISE block order) and `delta_hedge` (IB's delta-neutral child on the underlying, sized by IB), each on an option alone; a gateway venue sends every word but `add_liquidity` and `book_only` (on an option, the words above), an OAuth venue `all_or_none` and `trigger` (`last`, `bid_ask`, `midpoint`, on its stop or trailing stop) on an equity or option, a future or crypto refused before any call, the refresh-token venue `all_or_none`, `activate`, `activate_at`, `trigger` (a price rule's alone, as its `TriggerKey`), `route`, `peg`, `show_only`, `non_display`, `add_liquidity`, `book_only` and `discretionary_price`; `constraints.route` names an `id` off `account.routes`, sent as the order's `Route` on the refresh-token venue's equity or option and refused `unsent` on a future, and its echo must equal it; `constraints.peg` (`best`\|`mid`; the refresh-token venue refuses the other pegs `unsent`), `show_only` (a whole number), `non_display`, `add_liquidity` (with `book_only`), `book_only` and `discretionary_price` (> 0) go out as the refresh-token venue's `AdvancedOptions`, all but `peg` and `non_display` on a limit or stop-limit only, a future refusing all but `show_only`). The kernel routes it off the kind, one `route()` for all three verbs, capability then price: the live-intent rule is the paper/live line; `account` names the row, reaching an unapproved live row, but never a class the row does not trade (409 `no_route`, `reason` `<handle> does not trade <class>`) nor an order its venue certainly refuses (409 `no_route`, the one sentence below); else rule 2's holder (a live one not approved is `no_route`; one the venue certainly refuses is `no_route` too), then `link.prefer.orders[class]`, then the lowest measured fee among the bound, approved, capable rows whose `money.buying_power` covers what the order states it spends (the notional, else qty × its limit; unknown passes, a closing sell is never weighed), `taji_sim` only when no other row qualifies, ties in link order. `route` is 200 `RouteAnswer` and sends nothing; `preview` 200 `Previewed`, the route and the routed row's own preview, asked on the connection thread and answered in this one reply, nothing placed, noted or recorded; `place` routes again (a preview is never trusted) and answers 202 `OrderRouted`, `intent_id` its order's, once the order is recorded, or its place has ended (a refusal before the order is recorded frames `failed` as before), so it may wait for commands already running on that account; on `place` `intent_id`, a UUIDv7 the sender mints (another version 400 `bad_ask` `intent_id is a UUIDv7 the sender mints`), is the id the order goes out under, the kernel minting one where it is omitted: a repeat whose order Taji has recorded on an account, refused there or not, answers 200 `IntentSent` `{node: trading/<acct>/orders/<id>, intent_id}` and places nothing; one naming another account's order (the named `account`), another sender's, or other instruments or sides 422 `intent_id_reused`; one while a place under it is under way 409 `in_flight` `an order under <id> is being placed; send it again once that answers`; one whose approval was declined, refused or expired 409 `state` (any verb, below). An id is kept as long as Taji keeps the order's record: no expiry; an `Order` whose `entry` is a `Stop` or `StopLimit` through the market, as `draft/stage` refuses one, ends `failed orders/<id>` in those words; an order whose one `activate` price rule (no `trigger`) names a `judge`, or whose row's `capability.activate` for the class is `taji`, is held by Taji and sent nothing, once the rule symbol's live price (per its `judge`, `tick` by default), read within 3 s, is short of the rule (none: refused `no source` `<symbol>: no live <tick\|quote mid…> price yet`; already passing: refused `<symbol> <judge> is <price>, already past the rule <op> <price>; nothing held`): its `orders` row reads `{intent_id, account, symbol, kind, state: "held", held_by: "taji", note: "sent when <rule symbol> <op> <px> on each live <print\|quote bid\|quote ask\|quote mid>; judged in <SYM>'s session, only while Taji runs", suspended}` (`suspended` as `read/trading/exits` says, else `null`) until a live update of the rule's symbol per its `judge`, stamped inside the order instrument's session and at or after the hold (or the boot that held it again), passes, which places it once under the same intent id, the rule cleared; its time in force ends it unsent (`expired`) at that instant, print or none; a rule symbol only a delayed source streams is refused; `cancel` (and `cancel_all`) releases it, `reprice` answers 409 `held` `held by Taji; cancel and place again`, and another rule shape answers `<acct> does not hold activate (Taji holds one price rule with no trigger)`, the order's row carrying `account`, `live`, `route_why` and `why` (the words of the refusal that ended it, the venue's or, refused before the venue, Taji's, else `null`). Both verbs refuse 400 `bad_ask` in serde's words, 400 `{error: "wrong_class", expected, got}` or a field that does not parse, 400 `validate()`'s words, 400 `continuous` on an instrument spelling a continuous future (`@ES`, `ES1!`, `ES.c.0`, `ES.v.0`, `ES.n.0`, `/ES`), which names no contract a venue holds, 404 `account` for a handle no row has, 409 `not_bound` (`<acct> is not bound: <reason>` for a named row, `reason` its `link.accounts` row's; `connecting to <brokerage>[, …]` for an order naming no row while a row on its side of the paper/live line reads `connecting`), `live_intent`/`not_live`, `ambiguous {holders}`, `account_required {rows}` (every bound handle; `place` only) or `no_route {rows}`, each row `skipped` — `not approved` (a live row the user has not approved), `buying_power`, `does not trade <class>` for a row whose `classes` lacks it, the exit-pair words (`<acct> does not send bracket`, `a bracket's entry is market, limit, stop or stop limit`, `a bracket is day or gtc`, the extended-hours words), `does not hold <words>` naming each `constraints` word the row does not declare (its execution row's `constraints` on `data/coverage`; a class whose `capability.activate` is `taji` holds `activate`, as any row does a rule naming `judge`); `not tradable`, `halted`, `not shortable` or `not easy to borrow` (a short) off `get/instrument`, and the venue's refusals, each a sentence, first true wins, on the named row and the holder as on every other: `a price must be above 0, got <px>` (any price an equity, option or crypto order states), `<class> takes <tifs>, not <tif>` (the row's declared `tifs`), `qty <n> is off the step of <step>` (shares or contracts off `facts.qty_step`; a notional order never), `qty <n> is under the minimum of <min>`, `$<cost> is under the minimum order of $<min>` (`min_notional`, an opening buy's or a short's stated cost), `<px> is off the tick of <tick>` (any price the kind states off the `facts.ticks` rung at that price) and `this name trades whole shares only` (a notional or fractional order, `fractionable` false), off `get/instrument` for the row's venue on a single order's own item (its instrument's id; a spread reads none), read once per provider per order, for the providers of the bound rows on the order's side (a live one approved) whose venue trades the class, the named row's, or the bound holders' of the symbol, passing where unknown or refused; `shorting disabled` (a short), `no options level`, or `options level under spreads` (more than one leg under level 3) off the row's own `money`, passing where unknown; a named row that does not declare them takes the place and answers `failed orders/<id>` `<handle> does not hold <words>`, and Taji refuses the same words, and a session off `regular` the venue does not declare, before every venue call (`IntentRejected`, never sent). The outcome is `changed` or `failed orders/<id>` on `/ws/live` and the node's `answer` `PLACED <SIDE> <WORD>`, else the venue's refusal followed by `; routed: <why>`, which names the rows skipped; a refused place is never re-sent; a place whose submit to the venue began and errored with anything but a refusal (an unconfirmed ack, a timeout or 5xx after the request left) frames `changed orders/<id>` with `answer` `UNCONFIRMED · <why>` (then `; routed: <why>` on a routed place) and, its order recorded, `state` `PendingIntent`, and is never re-placed by Taji: reconcile adopts it (`answer` `CONFIRMED`, `state` `Acked`) or, past 60 s with no venue row, ends it: on a venue whose listing carries every placed ref, ended orders too (Alpaca, the sim), `Rejected` (`answer` and `why` `not placed: <venue> has no such order`), holding nothing; on any other, `Unknown` (`answer` `LOST · <why>`, a break on the instrument); until then a new opening order on that instrument is refused `IntentUnconfirmed`, a reduce-only close passes; 409 `one_click_off`/`settling` |
//! | `POST /verb/trading/<acct>/orders/<order>/{reprice,cancel}` | `<order>` the venue's order id of the row the venue holds and this app did not place (`venue_held: true` on the `orders` node, `{order_id, venue_held, symbol, item, side, exec, price, limit, stop, qty, tif, state, cancelable, group}` (`item` the venue's `symbol` as an item, `null` where it names no instrument), `limit` and `stop` the legs it rests at in decimal text (`null` when none; on a bracket parent the working leg's price), `exec` `STP LMT` when both and `price` then the stop it folds to, `group` the other orders of its venue group `[{relationship, order_id}]` in the venue's words — the refresh-token venue's `ConditionalOrders`: `OSO` a child, `OSP` the parent, `BRK` or `OCO` a sibling, a resting pair listed once as its lower id — `[]` for a plain order), keyed by the venue's own id. The first act adopts it: recorded as the human's order acked under that id, a venue-held position on its symbol adopted with it, then the act runs as on an order of ours; from then on the row is ours on `orders`, under its intent id, and `orders/<venue order_id>` (any venue id an order of ours was acked, replaced or adopted under) reads and acts as `orders/<intent id>`. `reprice` takes `Repricing` as `orders/<id>/reprice` does (`{price, live?, leg?, tranche?}`, `leg` naming a group's take or stop): 202 `Changed`, 400 `a price must be above 0, got <price>`, or 409 `{"error", "reason"}` `partly_filled` (`<order> has filled <f> of <q>; cancel it instead`) when the member it moves has a fill of its own, nothing sent, `declined` `<price> is off the tick of <tick>`, nothing adopted or sent, `not_adoptable` (a limit or stop on an equity, a future or an option, a bracket, OTO or OCO of one tranche, or a spread its venue describes adopts; never one the venue lets no other client modify) or `not_working`; an adopted order moves in place only: where the venue cannot, the 202's outcome is `failed orders/<order>` naming why, nothing cancelled. `cancel` takes no body: 202 `Changed`; a row that cannot adopt is cancelled at the venue directly. A failure after the 202, of the adoption or of the act, frames `failed` on `orders/<venue order_id>` in the model's words. Every other verb on it is 404; 409 `one_click_off`/`settling`/`not_bound` |
//! | `POST /verb/trading/<acct>/orders/<id>/reprice` | `Repricing`; 202 `Changed` — the working order re-priced at the venue, its entry, or with `leg` (`take` or `stop`) that exit of tranche `tranche` (absent 0), the outcome on `/ws/live` as `changed` or `failed orders/<id>`, a stop entry moved through the market failing in `draft/stage`'s `through_market` words with nothing sent; where the venue could not replace it in place and Taji cancelled it and placed it anew, `orders/<id>` reads `successor`, the id of the order now working, and a `reprice` or `cancel` by `<id>` acts on that one, its 202 naming that one's `node`. 400 `tranche names a leg's; add leg`, `a price must be above 0, got <price>`. 409 `declined` `<price> is off the tick of <tick>` where Taji knows the instrument's tick, nothing sent (a plan leg's price lands on its plan's grid instead). 409 `{"error": "not_working", "reason"}` when `<id>` is no longer working (filled, cancelled or rejected), `{"error": "held", "reason": "held by Taji; cancel and place again"}` on an order Taji holds until its `activate` rule passes. 409 `partly_filled` (`<id> has filled <f> of <q>; cancel it instead`) on an order with a fill of its own, nothing sent; a bracket whose entry has filled reprices its held exits, `leg` required; where the venue cannot move such an exit, or an OCO's, in place, or a fallback's cancel takes a filled group's exits, Taji places an OCO over the same shares with the edit, one per tranche, `successor` naming the first; the position holds no exit between the two; a seat's order, or a venue holding no pair over a position for the class, is refused with nothing sent. `<id>` a plan leg's (`plans/<item>/legs`): that one tranche's leg moves (`tranche`, `leg` ignored), a leg the plan holds framed `changed trading/<acct>/plans/<item>/legs/<label>` whose node reads `by` `"Human"`, a refusal (the clamp words) framed `failed`. A stop on another symbol moves in `on`'s points, read first against its live price on an armed plan: past it or with none, framed `failed plans/<item>/legs/<label>` `<on> <judge> is <price>, already past the stop <level>; nothing changed`, the level unchanged; `on` itself never moves (cancel the leg, `legs/create` again). An ask, an order's, a held leg's or a plan leg's, while that order's reprice is in flight is held and sent once it resolves, the newest price winning, against the fallback's new id when one was minted, its outcome framed like the first's; 409 `one_click_off`/`settling`/`not_bound`/`live_intent`/`not_live` |
//! | `POST /verb/trading/<acct>/orders/<id>/cancel` | `OneClick`; 202 `Changed` — the working order cancelled, the outcome framed `changed` or `failed orders/<id>`; 409 `one_click_off` (`one_click` while One-click trading is off), 409 `{"error": "not_working", "reason": "<id> is no longer working on <acct>"}` when `<id>` is filled, cancelled or rejected, nothing sent; a cancel the venue refuses (a 429) is sent once, the order working, its `answer` `CANCEL REFUSED · <why> · still working`, framed `failed orders/<id>` `the venue refused the cancel (<why>); the order still works`, its `outcomes` row `refused`, `<shape> order cancel refused on <symbol>`; a cancel the venue has not confirmed in its wait is framed `changed`, its `answer` `CANCELLING · <why>`, its `outcomes` row `modified`, `<shape> order cancelling on <symbol>`, until a pass reads its end: `CANCELLED`, `FILLED · before the cancel`, or, read working with no cancel pending at the venue, `STILL WORKING · <venue> did not cancel it`, framed `failed orders/<id>` `Still working: <venue> did not cancel it`, its `outcomes` row `refused`, `<shape> order still working on <symbol>`. `<id>` a plan leg's: its pair removed — a venue OCO, or a lone GTC limit or stop, that is the pair cancelled with it — and the shares re-split over the rest, the held legs re-held; the last pair's drop closes the plan where the venue held the pair, and `failed plans/<item>` names the shares left unprotected, else is refused (`a plan keeps one pair; discard the plan instead`); a bracket's child refused (`the venue holds the … inside a bracket group`); each refusal framed `failed`. `<id>` a plan's own seat: cancelled only; the plan and its held legs stay and `failed plans/<item>` names the shares that lost that pair's protection; 409 `settling`/`not_bound` |
//! | `POST /verb/trading/<acct>/orders/cancel_all` | `OneClick`; 200 `Cancellations` after every cancel resolved — every order this app placed or adopted that is working, or recorded and not yet acknowledged, on every symbol, asked to cancel; each also frames `changed`/`failed orders/<id>`. `CANCELLED 0 of 0` and four empty lists with nothing working. A venue-held row not yet adopted keeps `orders/<venue order_id>/cancel`; 409 `not_bound` on an unbound account; 409 `one_click_off`/`settling` |
//! | `POST /verb/trading/<acct>/positions/<contract>/exercise` | `Exercising`, `override: true` exercising regardless of the money (a gateway venue alone; refused elsewhere), `<contract>` the OCC symbol the venue's positions read spells, or on a gateway venue a future option's (`NQZ26 C30750`); answered once the venue has, on the connection thread: 200 `Exercised`, 202 `Awaiting` where it parks, 409 `live_intent`/`not_live` (the live-intent rule), `halted` (while the caller's seat or all trading is halted; nothing sent), `unsupported` (where Taji has no exercise for the venue: the key-and-secret venue, a gateway venue and the agentic venue have it, the agentic venue no `do_not_exercise`; the refresh-token venue and the sim refuse) or `refused` with the venue's words; 409 `one_click_off`/`settling`/`not_bound` |
//! | `POST /verb/trading/<acct>/groups/{create,update,split,merge}` | `GroupCreation`, `GroupUpdate`, `GroupSplit` or `GroupMerge`, each member an item and the signed whole part of its position the group holds; sends no order. The kernel's rules first, the same on every venue: 2 to 4 distinct held equity or option members of one underlying, each on the held side and at most what no other group holds. Answered once the holder has, on the connection thread: 200 `Regrouped`, the ids of the groups the edit left; 400 `bad_ask` (malformed, a fractional `qty`, a group or part of one member), 404 `no_group`, 409 `declined` (a rule, or the venue has not yet answered its groups), 409 `refused` (the holder's words), 500 `unsaved` (the kernel's file would not take it; nothing changed). Framed `changed trading/<acct>/groups`, a venue-held edit's once its refresh seats it |
//! | `POST /verb/trading/<acct>/account/market` | `MarketOrder` (`symbol` an item as `draft/stage` takes it): the account sends `qty` of `symbol` at market now, opening, adding to or reducing a position. `intent_id`, a UUIDv7 the sender mints (another version 400 `bad_ask` `intent_id is a UUIDv7 the sender mints`), is the id the order goes out under, the kernel minting one where it is omitted: a repeat whose order Taji has recorded on an account, refused there or not, answers 200 `IntentSent` `{node: trading/<acct>/orders/<id>, intent_id}` and places nothing; one naming another account's order, another sender's, or another instrument or side 422 `intent_id_reused`; one while a place under it is under way 409 `in_flight` `an order under <id> is being placed; send it again once that answers`; one whose approval was declined, refused or expired 409 `state` (any verb, below). An id is kept as long as Taji keeps the order's record: no expiry. 202 `IntentSent` once the order is recorded, or its place has ended (a refusal before the order is recorded frames `failed` as before), so it may wait for commands already running on that account; one refused after the 202 (a symbol nothing prices, a quantity the gate refuses, an order on the side of a close in flight) reads at `orders/<intent_id>` and in `orders` `Rejected`, its reason in `why`; on `taji_sim` an equity or a coin fills at the ask (a buy) or bid of the quote streaming when it arrives, else at the newest print after it, its `why` naming which, the quote's provider and instant, and `delayed` where that tick says so; 409 `settling`/`not_bound` (as any `trading/<acct>/…` verb's), 409 `live_intent`/`not_live`; 409 `one_click_off` |
//! | `POST /verb/trading/<acct>/positions/<symbol>/close` | `PositionAct`, `<symbol>` the position's item (`equity:SPY`) or its bare symbol; 202 `IntentSent` once the close's market order is recorded, `intent_id` that order's, so it may wait for commands already running on that account; a close that sends none is 409 `declined`, in the words it frames `failed account`, where no code below names why — this app's own shares in `<symbol>` closed in one act, nothing Taji holds on the symbol firing from its start and every exit, order, plan or reprice already going out on it answered first (one unanswered in 40 s refuses the close, `close <symbol>: nothing sent: an exit or order sent on <symbol> has not answered in 40 s`), and until the close ends every other order on its side, and on either side whatever would stand in for an order the close withdraws (a reprice's or an edit's replacement, a bracket, a plan's orders, a rule's), refused `a close of <symbol> is in flight; nothing sent`, a venue-held position adopted into the book first (at the venue's net and basis; 409 `no_basis` framed `failed account` when the venue reports none): every order of ours the venue still works there withdrawn first, a filled bracket's or OTO's exits included whether a plan holds them or not (a resting sell holds the shares), and every order Taji holds there for its `activate` rule, which ends `cancelled`, `why` `a close of <symbol> withdrew it`, then the net left once the venue lists every one ended at market on the opposing side (an exit that filled meanwhile is in it; none left sends nothing, `flat`; a cancel the venue did not confirm, or an end it did not list in 10 s, aborts the close, as does an order working on the closing side that the close did not withdraw, `close <symbol>: nothing sent: <n> held by your <queued|working> <line>; cancel it first`, `<line>` an order's `SELL MKT 1 NIO`, and an outside one `<n> held by working order <ids>`); the outcome frames on `/ws/live` as `account/market`'s does, and a market order sent outside the regular session is titled `Queued for the open (Mon 09:30 ET): SELL MKT 1 NIO` (the next open from the US equities calendar), its order's `answer` `QUEUED SELL MKT · Mon 09:30 ET`. The agent's close parked for approval with no `expect` is parked with the net as it reads then, so a position that changed before the approval is 409 `moved`. The agent's close over a working order on `<symbol>` that Taji adopted (`adopted` on its row) parks always, `withdraws <n> orders placed outside Taji (<ids>)`. A close that does not flatten puts back what it withdrew: the plan armed again as a refused close's is, a pair whose level the last mark has passed held in Taji, never at the venue, and every pair once the venue refuses a seat (`failed plans/<item>` `Taji holds every pair of <item> instead: <why>`); where Taji cannot hold a leg (no live feed), the venue seats every pair it will and each leg left bare goes out of the plan, framed `failed plans/<item>` `<item>: <leg> <price> left unprotected: <why>`; with nothing seated or held, the plan is released, `the refused close left <item> unprotected: <why>`, which the 409 says too; the exits no plan held (a bracket's, an OTO's, a plain order's on the closing side) held in Taji at the levels the venue held, under the closer; an order held for its `activate` rule watched again, but `suspended` where the close filled in part and left less than it trades. A close whose answer was lost, or that the venue takes and then rejects, keeps what Taji holds there unfired, and further closes `closing`, until the venue's orders say: filled, it is released; ended unfilled, or never listed by a venue whose listing carries every placed ref (not placed), it is put back; lost (never listed by any other venue, so it may have filled), it stays withdrawn, `failed account` `close <symbol>: the venue never listed the close order; the exits it withdrew stay withdrawn; check the position, then close again`. 409 `live_intent`/`not_live` (the live-intent rule), `not_bound` (as any `trading/<acct>/…` verb's), `flat` (when neither this app nor the venue holds any), `closing` (while a close of the symbol is in flight), `moved` (`<symbol> on <acct> is now <net>, not <expect> as shown; nothing was sent` when the net is not the body's `expect` as the close is sent after any approval, nothing withdrawn), `expired` (as `draft/place`'s, and `expired at <hh:mm:ss>, waiting on what was out on <symbol>; nothing was sent` once `expires_ms` passes while the close waits, before it has cancelled or sent an order: past that it goes through; one held for approval is judged as it arrives alone), `venue_closed` (for an option while the account's clock reads closed; an option market is regular hours only; a limit, `DAY` or `GTC`, through `orders/option/place`, and a future or future option outside its own Globex session), `unsupported` (the account sends no market order of the class, as `taji_sim` of an option: place a limit; nothing withdrawn); an equity closed is sent anyway, its day market queued by the venue to the open; a crypto pair is never refused; 404 `unknown` where `<symbol>` names no instrument; 409 `one_click_off`/`settling` |
//! | `POST /verb/trading/<acct>/positions/<symbol>/reverse` | `PositionAct`, `<symbol>` as `close`'s; 202 `IntentSent` as `close`'s, `intent_id` the closing order's, or the opening one's where another order had closed the position first — `close`, then once the symbol reads flat the net it closed sent the other way at market (long 10 becomes short 10), the second order framed on `/ws/live` as the first; a close that leaves shares behind sends nothing more and frames `failed account`. The same refusals as `close`: 404 `unknown`, 409 `declined`, `no_basis`, `flat`, `closing`, `moved`, `expired`, `venue_closed`, `unsupported`, `live_intent`/`not_live` — a second reverse naming the net the first was sent on is `moved`. Parked for the agent, a reverse with no `expect` is parked with the net as it reads then, and parks always over an adopted order, as `close`'s does; 409 `one_click_off`/`settling`/`not_bound` |
//! | any `trading/<acct>/…` verb while the root boots (a row `connecting`) | the exits, `orders/<id>/{cancel,reprice}`, `orders/cancel_all`, `plans/{disarm,discard}` and `positions/<symbol>/{close,exercise}`, and a plugin's held verb (`VerbDecl::held`) wait for the boot to seat, the caller held on its connection, then answer as on a seated root, every exit on a row the boot seated first, then every other exit, then each held plugin verb; one not seated within 30 s answers as the root stands then. A row the boot keeps bound (`link.accounts[].settling`) reads off its model until the root it leaves is quiet, then off the book rendered from it (`orders/history`, a terminal `orders/<id>` and `trading/exits` included), and any other verb on it is 409 `{"error": "settling", "reason": "<acct> is reconciling; retry once link.accounts[].settling is false"}`. Any other verb on a row with no model, and an exit past its 30 s, is 409 `{"error": "not_bound", "reason": "<acct> is not bound: <reason>"}`, never 404; 404 only for a handle no row has |
//! | `POST /verb/desk/<id>/layout/{set_layout,add_pane,remove_pane,focus_pane,set_kind}` | `LayoutReshape`, `NewPane`, `PaneRemoval`, `PaneFocus` or `PaneRekind`, the generated schema's own input (`SetLayoutCmd`, `AddPaneCmd`, `RemovePaneCmd`, `FocusPaneCmd`, `SetKindCmd`); 200 `Panes`. A pane is of a `kind`: `chart`, `ladder`, `book`, `watchlist` or an enabled plugin's pane word `<plugin>.<word>` (an installed plugin's are its `GET /read/plugins` row's `ui.panes`; a compiled-in plugin's are its manifest's), the `kind` each `layout.panes[]` row carries; a pane whose plugin is since disabled or gone is kept as it is; only a chart has a symbol, timeframe, window and `chart/<pane>` node, the others follow the focused chart, or their link group's (`set_link`) (`book` the stage). `add_pane {kind?, anchor_pane_id?, position?, props?, provisional?, lease?}` places the pane against the anchor (the focused pane by default): `left`, `right` (the default), `above` and `below` halve the anchor's stack, `tab` joins it as its active tab, and in an empty layout it fills the canvas; `kind` defaults to `chart`, on `symbol` and `timeframe` where given, else the focused chart's (with none, the desk's last; a `window` needs both), and any other kind takes neither (else 400); a `set_layout` slot's `kind` rekinds that slot, an unlisted new slot is a chart; `set_kind {pane_id, kind, symbol?, timeframe?}` rekinds in place, same id and place, a new chart taking the focused chart's symbol and timeframe where none is given and a chart leaving taking its indicators with it, and its props cleared. `props` is the pane's whole, held to its kind's schema (`GET /read/plugins`), 400 `bad_props` naming what does not fit, a `taji.view`'s part by its node, and there too a part `GET /get/<product>` would answer 400 whoever is linked (no such product or word, a word it needs left out, a symbol with no kind) or a column it has none of; a part whose provider is missing or not linked, or over a plugin's product, is taken, and named in `short` while it has no data; 400 `no_props` for a kind that holds none. `provisional` opens an answer on any Desk instead, placed nowhere and floating over it: its id in `pane_ids`, `chat` the request's `x-taji-chat`, shown, and with eight held the least recently focused ends; `lease {chart, layers: [{definition, params}]}` the layers it draws on that chart while shown, each a `layers[]` id of `GET /read/plugins` taking its params as `add_indicator` would, else 400 `bad_ask`; a provisional `chart`, or a `lease` on a pane that is not provisional, 400. `focus_pane` on an answer shows it (stamps `last_focus_utc`), on any Desk; every other verb here names no answer (404 `unknown_pane`). 400 a body the schema refuses, 404 `unknown_pane`, 409 `no_room` a split that leaves a half under its panes' least size, or a `tab` onto a stack under the pane's, a `set_kind` into a stack under the new kind's, or a `set_layout` whose slot leaves a pane (a slot's `kind` taken as the pane) under its kind's, each changing nothing (in the canvas's 24 lines, columns by rows: a chart 6x6, a ladder 5x7, a book 7x4, a chain 9x7, any other kind 3x3; an add with no `anchor_pane_id` first tries the largest stack with room, at `position` and then a quarter turn from it), 409 `declined` the plan's or the apply's own words (`would_close_user_panes`, `range_unavailable` with the extent, `<word> is not a pane kind of an enabled plugin`, `<id> is a draft` for a draft's kind anywhere but in an answer, which `keep` docks). The window and the wire share one apply path, so a change here redraws |
//! | `POST /verb/desk/<id>/layout/{move_pane,resize,popup}` | `PaneMove`, `SplitResize` or `PanePopup`, the generated schema's own input (`MovePaneCmd`, `ResizeCmd`, `PopupCmd`); 200 `Panes`, and `changed desk/<id>/layout`. `move_pane {pane_id, anchor_pane_id?, position, layout?}` lifts a pane, the popup included, out of its stack (a stack left empty is removed, its sibling taking its place) and lands it as `add_pane` places one; onto its own stack as `tab`, or beside itself as its stack's only tab, nothing changes. With `layout` the pane may be in any of the Desk's layouts and lands in that one, which becomes active (`changed desk/<id>/layouts`); an unknown `layout` is 404 `layout`, as `layouts/pick` answers it. `resize {split, at}` moves that split's line to canvas line `at`, clamped so each stack beside the line keeps its panes' least size, as `no_room` lists them (where no line holds both sides, it stays), and no other line; never refused for `at`. `popup {kind, symbol?, timeframe?, rect?}` answers the popup when it is of `kind`, else a pane of `kind` in the stacks, focused, else a new popup of `kind` (a chart on `symbol` and `timeframe`, else the focused chart's); it never closes a pane; `rect` `{x, y, w, h}` in px is kept as the layout's `popup_rect`. `pane_ids` the pane `popup` answers and `short` as `add_pane`'s, else both empty. 400 a body the schema refuses, 404 `unknown_pane` a pane or anchor the layout has none of, 404 `unknown_split`, 409 `no_room`, 409 `popup_open` while a pane of another kind is the popup; a refusal's `reason` is its sentence without its code |
//! | `POST /verb/desk/<id>/layout/close_pane` | `PaneClosing`; the window's ⌘W addressed by id — any pane, whoever opened it, focused or not; closing the last pane leaves the layout empty; an answer, on any Desk, ends. 200 `Changed`, `node` `desk/<id>/layout`, and `changed desk/<id>/layout`; 404 `pane` (`pane_id` not a pane of the Desk), `desk`; 409 `not_active`. `remove_pane` keeps its provenance and focus refusals: it is the agent's tool, this is the user's key |
//! | `POST /verb/desk/<id>/layout/keep` | `PaneKeeping`; an answer docked in the active layout as `add_pane` places a pane, under its own id, kind and props, and focused; a `taji.card`'s study stamped `kept_utc` (once) and, as a `taji.table`'s table, `due`: `close` (absent) runs it again at each close of its bars, `pre_open` at 09:00 New York on each US equities session day, ready at the open; each layer of its lease bound on the lease's chart as `add_indicator` binds it, where that is a chart of the active layout, else released. Reads and writes no grant. 200 `Kept`, and `changed desk/<id>/layout`; 404 `pane` (no answer of the Desk), `desk`, `unknown_pane` (the anchor); 409 `not_active`, `no_room`. On a draft's answer (`plugins/<id>/provisional`) it stores the draft, so on the `page` token it is by hand alone, as the draft and `plugins/<id>/seat` are: the plain one 403 `hand`, a phone's past its five by-hand minutes 401 `passkey`; an answer that stores nothing asks no hand. There each refusal above comes first, nothing stored and the draft as it was; then its files are written as `plugins/<id>/write {base: null}` writes them, whose refusal it answers, nothing docked: 422 `check`, 409 `busy` or `manifest`, 500 `checker`, 503 `network`; then it docks, the Desk, the anchor and the room read again: refused then, the plugin is stored `@1` and its answer floats on, which `keep` docks once it can |
//! | `POST /verb/desk/<id>/layout/set_props` | `PropsSetting`; any Desk, a pane of its active layout or an answer: its props replaced whole (`props`), or changed in place by a JSON Patch (`edits`, RFC 6902), every edit or none, an answer shown. 200 `PropsSet`, `node` `desk/<id>/layout` and `short` as `add_pane`'s, and `changed desk/<id>/layout`; 400 `bad_ask` (neither `props` nor `edits`, or both), `bad_props` (as `add_pane`'s, a part that can never be answered only on the `agent` token and only where the props held had it not; a path that is not there names its first missing part and the names beside it; `edits` of props the layout reads `unread`), `no_props` (a kind that holds none, a chart's among them); 404 `pane`, `desk`; 409 `changed {now}`: on the `agent` token, a place it writes (a list, for an insert or a remove in one; the whole, for `props`) holds another value than when the same chat last wrote it or was last told of it, or is in a list with another part at its place (a table's `sort` aside, which the user sets), refused once and taken when sent again, no other token's write ever refused so; or, on any token, a `test` that fails. `now` maps each such path to its value there, `null` for none, the list where its part is another. What a chat knew is kept in memory: after a relaunch, or before its first write there, nothing is refused so |
//! | `POST /verb/desk/<id>/layout/set_sync` | `SyncPatch`, at least one, the active layout's; any Desk, active or not. With `symbol` (`interval`) on, a change on one chart pane frames `changed` per pane moved; turning one on aligns nothing, the next change syncs. 200 `Changed`, `node` `desk/<id>/layout`, and `changed desk/<id>/layout`; 400 a body naming none or a non-boolean; 404 an unknown Desk |
//! | `POST /verb/desk/<id>/layout/set_link` | `PaneLink`; any Desk, a pane of its active layout of any kind. A chart's group is its `view.link`, as `set_view {link}` writes it; another kind in a group follows that group's first chart in tree order (the popup last), else the focused chart, and a chart switch in the group never binds it. 200 `Changed`, `node` `desk/<id>/layout`, and `changed desk/<id>/layout` (a chart's also `changed` on its `view`); the pane's `layout.panes[].link` reads it, absent in none. 400 a body off its words, 404 an unknown Desk or a pane not in the active layout |
//! | `POST /verb/desk/<id>/layouts/{add,copy}` | any Desk. `add` (`LayoutAddition`) opens a layout at the end of the strip, active, over one chart pane on the focused chart's symbol and timeframe, then applies `preset` and `panes` as `set_layout` takes them before the answer; 200 `NewLayout`. `copy` (`LayoutCopy`) opens a copy of the active layout at the end of the strip, active: its panes, bindings, indicators, view picks and sync under new pane and indicator ids; drawings are the Desk's, kept by symbol, so they are shared, not copied, and every pane on a drawing's symbol lists it in `chart/objects`, a pane-scoped one still naming its original pane, none of the copy's; 200 `NewLayout`. Each frames `changed desk/<id>/layouts`, and `changed desk/<id>/layout` when the active grid changed. 400 a blank `name`, 400 an arrangement `set_layout` refuses, 409 `declined` its apply's refusal (the new layout is removed), 404 an unknown Desk |
//! | `POST /verb/desk/<id>/layouts/{pick,rename,remove}` | any Desk. `pick` (`LayoutId`) makes one active: the grid it held comes back, panes, bindings, indicators, focus and sync, while annotations, series, watches and the watchlist stay the Desk's (a new layout's sync is the default); `rename` (`LayoutRenaming`); `remove` (`LayoutId`), the active one handing over to its left neighbour, else its right; 200 `Changed`, `node` `desk/<id>/layouts`. Each frames `changed desk/<id>/layouts`, and `changed desk/<id>/layout` when the active grid changed. 400 a blank `name` or a missing `id`, 409 `last_layout`, 404 `desk`/`layout` (an unknown Desk or layout); 500 `restore` where the picked layout could not be restored |
//! | `POST /verb/desk/<id>/layouts/order` | any Desk; `LayoutOrdering`, every layout's id once, in the new strip order, kept in `layout.json`; 200 `Changed`, `node` `desk/<id>/layouts`, framed `changed desk/<id>/layouts`. 400 `bad_ask` an `ids` that is not each layout once (nothing moves), 404 an unknown Desk |
//! | `POST /verb/desk/<id>/chart[/<pane>]/set_view` | `ViewPicks`, at least one, the `view` node's words; any Desk, active or not; no pane is the Desk's chart pane. An absent field keeps its value, `box: null` returns to the ATR box, `compare` and `panes` are replaced whole (`[]` clears), `ratio: null` unlocks, `link: null` leaves the group (`link` also frames `changed desk/<id>/layout`, where `panes[].link` reads it), `adjust_dividends` asks a stock's bars provider for its dividend-adjusted basis (`split-dividend-spinoff`, stored apart; Taji computes none; another class keeps its provider's own) and the pane loads again, a provider that serves none refusing it as the `error` of the pair's `/ws/market` `status`, and `adjust_dividends: true` on a frozen window pane 400 `bad_ask` `adjust_dividends: an older day's window shows the stored bars, not adjusted for dividends`, `session` (`regular`\|`extended`\|`24h`\|`pre`\|`post`, the pane's bars read it as `/ws/market` does and the pane loads again) on a pane that is not an intraday stock's or future's, or a frozen window, 400 `bad_ask` `session: applies to an intraday stock's or future's bars`, `session: a future's bars take regular (RTH) or extended (its Globex session)` or `session: an older day's window shows the stored regular session`, a word off those 400 naming them, `settings` sets the fields it names and keeps the rest, one undo step (`edit settings`); a symbol or timeframe switch returns `box` to `null`, and a switch to a symbol that is not a spread `legs` to `false`. 200 `Changed`, `node` `desk/<id>/chart/<pane>/view`, and `changed` on that node; 400 a field off its words or none named, `settings: <why>` for a settings field it does not hold or off its words, `panes` without exactly one `main`, a `share` not > 0, two `maximized` or an id twice; 404 `desk`/`pane` (an unknown Desk or pane); 400 `bad_ask` `at most 3 compared`, `<style>: needs tick data` for `volume_footprint`, `tpo` and `session_volume_profile`, `compare holds the pane's own symbol`, `legs on a pane that is not a spread` |
//! | `POST /verb/desk/<id>/chart[/<pane>]/set_width` | `Width`, the window's; no pane the Desk's chart pane, any Desk. 200 `Changed`, `node` `desk/<id>/chart/<pane>/view`; 400 `bad_ask` a width or spacing that is not a positive number; 404 an unknown Desk or pane |
//! | `POST /verb/desk/<id>/chart[/<pane>]/set_provider` | `Pinning`, no pane the Desk's chart pane; any Desk, a pane of its active layout (`<pane>` its id, chart or not) or an answer, of a kind whose reads take a pin: `chart`, `ladder`, `chain`, `news`, `financials`, `filings`, `calendar`, `screener`, or a `taji.table`, `taji.card`, `taji.profile`, `taji.levels` or `taji.view` with a read of a core product that names no `provider`; a plugin's own product is its plugin's alone to serve, so a read of one keeps it. A chart: 200 `Changed`, `node` `desk/<id>/chart/<pane>/view`, and `changed` on it, its bars loaded again, and `changed desk/<id>/layout` where the pin moved. Any other: 200 `Changed`, `node` `desk/<id>/layout`, and `changed` on it, nothing loaded; whether the provider serves what the pane reads is that read's to refuse. The pin is `layout`'s `panes[].provider` (`answers[].provider`), kept across relaunches and `set_kind`, its provider unlinked, switched off or behind the locked vault since included, until `null` or the pane's end. 400 `bad_ask` no `provider`, or a `pane_id` that is not the path's, 400 `kind` a provider on a pane whose reads take no pin (`null` is taken on any); 422 `not_linked` a provider not linked here (409 `vault_locked` behind the locked vault), 501 `not_served` a refused plugin's source, on a chart the error a `get/bars` of the pane's symbol pinned to it answers, on any other pane `reason` alone (`reason` the refusal), nothing kept; 404 `desk`/`pane` (an unknown Desk or pane) |
//! | `POST /verb/desk/<id>/chart[/<pane>]/<tool>` | the tool's own input with `pane_id` from the path, as `NewAnnotation`, `AnnotationEdit`, `ObjectDeletion`, `Anchoring`, `NewIndicator`, `IndicatorEdit`, `IndicatorRemoval`, `SymbolPick`, `TimeframePick` or `RangePick`: the window's own `preview`, `was`, `expect` and `client` (`update_indicator`) and `pan` (`set_visible_range`) ride beside it, none in the row's `schema`; 200 `Changed` (`seq` the `desk/<id>/undo` frame's where one follows the object's, else the object's), 400 `bad_ask` the ingest rejection (with `command_kind` and `violations`), 409 `declined` the dispatch's. A `set_visible_range` that starts behind the loaded extent and ends inside it loads the history instead of refusing: 202 `Changed`, `node` `…/chart/view`, then `changed …/chart/view` once the range is applied, `failed …/chart/view range_unavailable` when the history runs out first (8 chunks at most), or `failed …/chart/view history_refused: <the hub's words>` when the hub refuses a chunk, which ends nothing: the next such ask loads again; 409 `a history load is already in flight` while one is — the App holds one such load, whoever asked; 409 `history_loading` for a `set_visible_range` while a history load is in flight |
//! | `GET /read/desk/<id>/undo` | 200 `Undoable`: whether the next `chart/undo` and `chart/redo` would act, by the same arbitration over the same last-interacted pane; both `false` off the active Desk. `changed desk/<id>/undo` follows a `changed` under `desk/<id>/chart` or on `desk/<id>/layout` (the focus) only when the pane or a step the next undo or redo would act on moved: a pan or zoom, which records no step, frames none |
//! | `POST /verb/desk/<id>/chart/undo` | no body; the window's Cmd+Z on the Desk's last-interacted pane — chart objects only, a venue action never undoes. 200 `UndoStep`; 409 `not_active` |
//! | `POST /verb/desk/<id>/chart/redo` | no body; the window's ⌘⇧Z on the Desk's last-interacted pane, `undo`'s twin: 200 `UndoStep`, `act` the redone change, 409 `not_active` |
//! | `POST /verb/desks/new` | `Founding`; 200 `DeskFounded`. With neither `recipe` nor `playbook`, the Trading layout on the active Desk's focused chart's symbol and timeframe (`TAJI_SYMBOL`'s with no Desk): the chart with Volume, the book under it, the watchlist, alerts and notes beside it. With a `recipe`, or a `playbook` `{id, desk?, params?}` (its `## Desk`, the Desk `desk`'s saved playbook first, else a shipped one, the params given or defaulted substituted through the block; its studies keep its question and params), the recipe is checked whole, then built: each tool stored as a run not yet begun and all computed in order on one thread, its customs, saved playbooks and `DESK.md` written. Every Desk built lands below the active one and becomes active. `recipe` answers the canonical recipe as built, `items` the requirements sheet (`ready`, `no_data` or `not_built`, each with its `sentence`) and `text` the sheet in words; `dry` builds nothing and answers `desk` and `path` `null`; a plain one answers `recipe` and `text` `null` and no `items`. The directory and every file are written before the answer (`path` is `null` under `TAJI_STATELESS=1`, and `instructions` then go nowhere). Frames `changed desks`, `changed ui/active` and `changed desk/<id>/meta`; `dry` and a refusal frame nothing and leave the active Desk. 400 a blank `name`, `instructions` that are not text or past 64 KiB, both `recipe` and `playbook`, `dry` with neither, a `playbook.desk` that is no id, a playbook with no `## Desk` or params its run refuses; 400 `bad_recipe` listing every failing item as `<path>: <why>`, at a build a `not_built` one among them, a pane excepted: it is built, and the layout read gives it `not_built`; 404 `desk` for a `playbook.desk` the list does not hold, 404 `not_found` for no playbook of that id; 409 `stateless` for a `recipe` or `playbook` under `TAJI_STATELESS=1`, where `dry` still answers; 500 `io` for a failed write, the directory removed and no Desk left |
//! | `POST /verb/desks/order` | `DeskOrdering`, every Desk's id once, in the new order: `GET /read/desks` lists in it, and a relaunch keeps it (the settings key `desks.order`); 200 `Changed`, `node` `desks`, framed `changed desks`. 400 `bad_ask` an `ids` that is not each Desk once (nothing moves) |
//! | `POST /verb/desk/<id>/write` | `DeskFile`; 200 `DeskWritten` and `changed desk/<id>/instructions` or `changed desk/<id>/documents`. 400 any other `file`, 400 a file past the cap, 409 `stateless` for a Desk with no directory, 404 a Desk the list does not hold |
//! | `POST /verb/desk/<id>/indicators/write` | `CustomIndicator` — a Rust indicator (one file, `use taji::*;`), compiled on this machine by the `rustc` Taji bundles and checked on the wasm lane at the manifest's defaults over a fixed 15-minute fixture, then stored as the Desk's next version, `indicators/<name>/<N>.rs` in its directory, never rewritten, `N` above every version there (a stored AssemblyScript `<N>.ts` among them, held and never run), its `note` beside it as `<N>.note` and its expected answers as `<N>.expected.json`. `expected` lists those answers, each an `IndicatorAnswer` run on its own bars as one more invariant, `expected`; unset, the newest version's are carried over and run, a list replaces them, `[]` drops them. A binding's bare `name` follows the seated version, the newest unless a seat moved it back, and `name@N` pins; a write, or a source identical to the newest with the same answers, seats the newest. The indicator pass runs before the answer, so the next `get/indicators` reads the new version; framed `changed desk/<id>/indicators/<name>/versions`. 200 `{"definition": "<name>@<N>", "expected_changed": [a sentence naming each answer this write changed or dropped against the version before], "report": {bars, ms, plots, logs, invariants, fault, drawings}}` (`drawings` `{lines, labels, boxes, polylines, tables, cards, bar_categories}`, the counts the fixture run holds at its end (`bar_categories` the `bars` panel's categories, 0 with none); each invariant compares the final drawings too); a `source` and answers identical to the latest version's answer it and store nothing. 400 `name` (`[a-z][a-z0-9_]`, 64 at most, no registered indicator's but one the Desk already holds), 400 `source` past 256 KiB, 400 `bad_ask` a `note` past 1 KiB or an `expected` that does not parse, is past 16 cases or past 256 KiB, 422 `{"error": "compile", "errors": [{line, column, message}]}` (rustc's first 20 errors, each at its line and column in `indicator.rs`), 422 `{"error": "check", "fix", "report"}` for a fault or a failed invariant, 409 `busy` when the newest version's answers changed while this one was checked, 409 `stateless`, 404 `desk` for a Desk the list does not hold. The compile and check run off the kernel's turn, one compile at a time in the process, the check bounded by the lane's fuel: four fixture runs, each history on 25,000 fuel a bar |
//! | `POST /verb/desk/<id>/indicators/check` | `IndicatorCheck` — `write`'s compile and check, nothing stored, held to `expected` where given, else to the newest version's answers of the Desk's indicator `name` where that is, else to none: 200 `IndicatorChecked`; 400 `source` and `bad_ask` as `write`, 404 `desk` (a Desk the list does not hold). Runs off the kernel's turn as `write`'s does |
//! | `POST /verb/desk/<id>/indicators/compare` | `IndicatorCompare`: on which of `symbol`'s closed `timeframe` bars two sets of values agree, each side one plot of an indicator, computed off those bars alone as a study's trigger computes it, or values given, each matched to the bar opening at its `at`, a daily or longer one to the bar of its date. Nothing is stored or changed, and it runs off the kernel's turn as `check` does. 200 `IndicatorCompared`. 400 `bad_ask` (a timeframe, span or `tol` it cannot read, an indicator, parameter or plot an alert would refuse, no `plot` where the definition draws several, the reason naming them, two values on one bar, more than 50,000 values given), 404 `desk` (a Desk the list does not hold), 409 `not_comparable` (the side named reads more than its own bars: another plot, a data product, an event or time anchor, daily bars, a `calc` timeframe or an `origin`), 409 `nothing_to_compare` (no bar has a value on both sides, or no bar was read, and why), 422 `fault` (the side named did not compute, and why) |
//! | `POST /verb/link/prefer` | `Preference`: the listed `data` sources lead every unpinned read and stream of the `class`, or of the `product` in every class, in that order, live as in history, each skipped while it is off or not seated and kept in the list, the rest after them by the hub's rule: a product's list, then the class's, then the rule. Details and a joined product's fields take the first listed source that states each, and the rest fill what it leaves. 200 `Preferred` and `changed link`; 400 `kind`/`value` for a missing one or a `class` that is not a class word, `value` for a `data` naming neither or both of `class` and `product`, a `product` beside any other kind, a `data` value that is no list of words or names one twice, an `orders` value that is no word, or a routing word that is neither; 409 `unlinked` for a handle this device has no row for or a provider it holds no credential for (a `data` word already in that list is let stay), 409 `incapable` for a row whose venue does not trade the class or a provider whose facts read the class in no product or the `product` in no class (`economic` takes no list), 400 `kind`/`class` for a pairing that half has not got. A preference is a preference: one `orders` value per class serves both sides, and a paper handle is simply ignored for a `live: true` order — the route's `why` says so. Unlinking a data provider (`link/data/unlink`) or the last record of a venue drops its word from every list, `[]` clears a product's |
//! | `live` on every acting trading verb | `draft/{stage,edit,place}`, `account/market`, `trading/orders/<class>/{route,preview,place}`, `positions/<symbol>/{close,exercise}`, `plans/{draft,open,arm}` and `orders/<id>/reprice` each take `live?: bool`, default false — the live-intent rule, which is per ORDER and never a process mode. A live book without `live: true` answers 409 `{"error": "live_intent", "reason"}` and `live: true` on a paper or sim book answers 409 `not_live`; the guard is `TradingModel::live_intent`, inside each operation, so no client routes around it. `cancel`, `orders/cancel_all` and `plans/disarm` are exempt: none sends a new order. A staged draft carries its `live` on the `draft` node, and `place` states it again |
//! | `one_click` on a trading verb | Any value but `false` under `one_click` in a `trading/**` verb's body says the user was shown no confirmation: 409 `{"error": "one_click_off", "reason"}` before the app hears it, unless the setting `taji.trading` is an object whose `one_click` is `true`. Absent or `false`, the send is a confirmed one. The window's one-click acts send it; its confirms and the ticket's Send do not |
//! | `POST /verb/desk/<id>/series/add` | `SeriesAddition` — draw a registered `series:<name>` column on the pane as an indicator, over the rows it holds; 200 `NewSeriesBinding`. 400 a missing `pane_id`/`dataset` or a `dataset` without the `series:` prefix, 404 `no_dataset` or a pane this Desk has none of, 400 `bad_ask` for a registered file, an `available` or a `column`, the `reason` naming the columns; 500 `registration` for a dataset with no registration, 500 `rows` for rows the store will not read |
//! | `POST /verb/desk/<id>/series/remove` | `SeriesRemoval` — 200 `Changed`, `node` `desk/<id>/series`, 404 an id this Desk has no bound row for. The chart's `remove_indicator` and `delete_object` on the series' pane take the same id and remove it the same way; 404 `series` for an id no bound series has |
//! | `POST /verb/desk/<id>/watches/add` | `AlertSpec`: an alert, of one of the forms the type's description lists. A move is judged only while its bars reach the one before the forming bar, else its row's `waiting` says why. A drawing's level is computed each poll from the annotation as it stands, at the open of the bar now on `interval` (absent, the chart pane's): a line's and a channel's in the bar-index space of the span the symbol's chart loads (its horizon, session and provider; the bar now one past the last closed bar read, as the chart draws its forming bar), a drag re-seeding the side so it never fires. A `trend_line`, `ray`, `extended_line`, `horizontal_line` or `horizontal_ray` takes `crosses`, `crosses_up`, `crosses_down`, `above`, `below`; a `parallel_channel` the four channel words; a `rectangle` those and `above` (over its top), `below` (under its bottom), within its time span; a `vertical_line` `crosses` alone, once, firing on the first poll its bar has opened (a time passed while Taji was closed is missed, said on the row). An indicator condition's plot names an indicator, looked up in this order: a built-in (`rsi`, a chart `indicators` row's `definition.id`), else an installed plugin's script by its bare name or at its plugin's semver `version` (`<name>@0.1.0`), else, for a name with no `.`, the Desk's custom, bare (`my_rsi`) or at an integer `@N` (`my_rsi@2`), which never names a plugin's script. It is pinned at add to the version it names then: a built-in's (`rsi@1`), a custom's (`my_rsi@<latest>`), a plugin's script's at its plugin's `version` (`<name>@<version>`); once that version is no longer installed, the row reads `refused` `no indicator <name>@<version>`, as it does once its custom is deleted. A plugin's layer (`<plugin>.<word>`) draws no plot and is refused. Its `params` are checked by its schema (a script's, by its inputs) and kept as given (a later pane edit leaves the alert), its `plot` one of its `series`, its `title` the legend's words the message uses (absent, `<name> (<param values>)`, the name without its pin); read each poll off the kernel's instance of it on the symbol's `interval` (absent, the chart pane's) in its `session`, whether or not a chart is open: the chart's own instance where a chart shows it there, so it reads the value the pane's legend and `get/indicators` show. A plot's move reads its own closed values back; a level against a plot takes any finite number. `and` is one more price or move condition (a drawing's or an indicator's a price's alone), both holding on one poll; `session` absent is the chart's: the chart pane's pick on an intraday equity's or future's chart of its `interval`, else `regular`. A stored table's value, `of` `{tool: {table, column}}` (`column` one of its columns, or `rank`, the row's 1-based place in its ranked table; `label` the kernel's `<table title> · <column label>`), is read on the symbol's row with no `interval` and judged once per compute of its table: it fires when its condition holds and did not at the last compute, never at the add, an edit or the table's first compute; an absent row or a null cell holds nothing; a table that no longer reads says so in `refused`. 200 `NewWatch`; fed by the hub's one live quote upstream for the symbol and session, shared with `hold=<ms>` reads; a symbol no provider streams reads `refused` and never fires. Each fire is a desk note `<message>: <spot>` by `watch:<id>` plus a frame on `desk/<id>/watches`; `notify.agent` true starts a turn of the user's agent on each fire that is not muted (`GET /read/agent/wakes`); on the `agent` token such an `add` parks for approval; each crossing, entering or exiting needs two polls, the first seeding the side. An instant fires ONCE at the first such instant after it was added, on the kernel's watch poll, the note `<message>: HH:MM ET`, the default message `Time alert`. An expired alert notes `<message>: expired`; a `schedule`'s span is in the display timezone (`ui/display_tz`, the row's `schedule_tz`), past midnight when `to` is before `from` and the whole day when equal. 400 an empty `symbol`, a `when` outside the thirteen, an unknown member, a `price` or channel `upper` that is not positive or equals `price`, a move's `value` or `bars` out of range, an `interval` that is not an interval word, an `and` of more than one, holding a drawing or an indicator condition, or a move beside either, an `of` that is a number, a plot naming no built-in, plugin script or Desk custom (`no indicator custom on this desk`, a dataset's), a layer or an indicator that draws no plot (`<name> draws no plot`), whose `params` its schema refuses (`rsi params: …`) or that draws no such `plot` (`plot is one of rsi`), `"price"` against the price, a table's value on a `when` other than `above`, `below`, `inside_channel` or `outside_channel`, as a bound or against one that is not a number, in or beside `and`, or naming no stored table or column (`no stored table <id>`, `table <id> has no column <c>`, `table <id> is not ranked`), a `drawing` this Desk has no annotation for (`no drawing <id>`), of a kind that takes no alert, with a `when` its kind does not take (`a trendline takes crosses, …`), a vertical line `every` or whose bar has opened, a drawing on a Desk whose chart is a brick style (`an alert on a drawing needs a time-based chart`), a drawing's other than its chart's (`an alert on a drawing reads its chart's session`), a `fire` that does not decode or no session day reaches, a member of the wrong type, a bad `expires_utc` or `notify`; 409 `duplicate` when an active or paused row already says this |
//! | `POST /verb/desk/<id>/watches/edit` | `AlertEdit`: any member `add` takes, over the watch's own (its `session` kept unless named; a drawing's re-read from its chart; a partial `notify` changes only the keys it names), checked as `add` checks it; on the `agent` token an edit setting `notify.agent` true, or of a watch whose `notify.agent` is true that does not set it false, parks for approval (a drawing's alert becomes a price or a move only with `"drawing": null`, else 400); the watch is then `active` again (Save, and its Restart with no other member). 200 `Changed`; 400 no `id`, a member `add` does not take, or an edited watch `add` would refuse (a past `expires_utc` included); 404 `watch`/`desk` (an id this Desk has no watch for) |
//! | `POST /verb/desk/<id>/watches/pause` | `WatchId`: an `active` watch is `paused` until an `edit`. 200 `Changed`; 404 `watch`/`desk` (an id this Desk has no watch for), 409 `not_active` |
//! | `POST /verb/desk/<id>/watches/remove` | `WatchId`: 200 `Unwatched`, 404 `watch`/`desk` (an id this Desk has no watch for) |
//! | `POST /verb/desk/<id>/watches/clone` | Clone. `WatchIds`: its source's trigger and options (`name`, `message`, `trigger`, `expires_utc`, `notify`, never `notify.agent`) with no fires, whatever the source's state: the one path past `add`'s `duplicate`. 200 `ClonedWatches`, framing `changed desk/<id>/watches`; 400 `ids` empty; 404 `watch`/`desk` (`no watch <id>`); 400 `bad_ask` `expired <id>` for a source whose `expires_utc` has passed, or a drawing copy `add` would refuse (a vertical line whose bar has opened; nothing cloned) |
//! | `POST /verb/desk/<id>/watches/read` | Mark as read. `WatchFires`: every fire of the watches `ids` names read, every watch's when absent. 200 `Changed`, framing `changed desk/<id>/watches`; 400 `at_utc` without exactly one id; 404 `watch`/`desk` (an id this Desk has no watch for) |
//! | `POST /verb/desk/<id>/watches/clear_log` | Clear log. `Nothing`: every watch's `fires` dropped, each keeping its `state`. 200 `Changed`, framing `changed desk/<id>/watches` |
//! | `POST /verb/desk/<id>/playbooks/<playbook>/run` | `PlaybookParams`: the recipe of the playbook the Desk saved under that id at its seated version, else of the one Taji ships, each param given or its default, run step by step on a thread and a script lane of its own: a `read` binds `$<as>` to its rows or one figure, a `study` runs as `studies/run` does, its `events.rank` naming an earlier table step by its `as`, a `table` computes one row per symbol of its universe as of now, one symbol at a time, and stores it as `GET /read/desk/<id>/tables/<table>` reads it, a `rank` scores the table its `of` names, each percentile among the rows the table kept (its `where`'s), and stores it again. It opens its `view`, an answer as `layout/add_pane {provisional}` opens one: a `taji.table` on its first table as that starts, unless a study ran before it; once its steps end, a `taji.card` on the last study (`{study, table?}`) with the recipe's `card.layers` leased on the Desk's chart pane, each layer reading a `study` word taking the study's id, the lease's `symbol` the one the study's bands are of; else a `taji.table` on the last table. The later one takes the first's place, its pane id and seat; docked since, the first stays and the later opens as an answer of its own; closed, nothing more opens and `view` is `null`. 200 `PlaybookRun` once it ends, `card` the last study's, `table` the last table, `read` each `read` step's value by its `as` (a figure of the run's instant, never of a past event), `text` their words then a line per read, `reason` why a step stopped it, else 2 s after the request, or at its first study's or table's start when later, as it stands, read on at `GET /read/desk/<id>/playbooks/runs/<run>`; the `agent` token's 200 marks each `origin` column of its `table`, as the tables read does. A read that fails is a `gaps` row, and a step taking its value does not run; a view the Desk refuses is one too (`no view: <why>`, its `need.product` the view's kind). 400 `bad_ask` a param it does not declare or one with no default left out (`param when has no default: give it`), a `card.layers` row that is no layer of an enabled plugin or whose params it does not take (`card layers: 0: nope: no word of taji.paths`), or a step it cannot run (`step 1: no product nope`, `step 2: rank of t: no earlier table is named so`, `step 1: C4: …`); 404 `not_found` for no playbook of that id, the Desk's or shipped, `desk` |
//! | `POST /verb/desk/<id>/playbooks/run` | `InlineRecipe`: a recipe of your own, its four step kinds held to the same checks, run as `playbooks/<playbook>/run` runs one; each study's `spec` reads back as posted, every param Taji defaulted in `assumed`. Refused only where it cannot run, a constraint by its id. 200 `PlaybookRun`; 400 `bad_ask` as above; 404 `desk` |
//! | `POST /verb/desk/<id>/playbooks/write` | `Written`: a playbook of the Desk's own, flat as `GET /read/desk/<id>/playbooks/<playbook>` reads it back (`id`, `question`, `params`, `steps`, `card`, `when`, `say`, `never`, `keep`, `desk`), stored as its next version, `playbooks/<id>/<N>.md` in the Desk's directory in the form Taji's own are written in, its `note` beside it as `<N>.note` and never in the file, then listed by `GET /read/desk/<id>/playbooks` and run by `playbooks/<id>/run`; a second write of an id stores its next version, and every write seats the newest (text identical to the newest stores nothing). Framed `changed desk/<id>/playbooks/<id>/versions`. Held as a run holds its recipe at its defaults, a param with none and each step taking it left to the run, and its `desk` bound to them and checked as a recipe. 200 `Playbook`, as the one read serves it; 400 `bad_ask` naming every refusal, `<path>: <why>`: an id outside `[a-z][a-z0-9-]{0,63}`, one a shipped playbook holds, `run`, `runs` or `write` (`runs is taken`), prose that would not read back as posted (it is trimmed, and a line opening `## ` is a heading), what a run refuses (`step 1: no product nope`), `desk.<path>: <why>` what its desk's check refuses, a `note` past 1 KiB (`note is past 1 KiB`); 409 `stateless`; 404 `desk` |
//! | `GET /read/desk/<id>/indicators/<name>/versions` | 200 `DeskVersions`, a Desk custom's versions, oldest first, each `{version, note, at_utc, runs, expected_changed}` (`at_utc` when it was stored, `runs` `false` for a version held uncompiled, `expected_changed` a sentence for each expected answer it changed or dropped against the version before), `head` the newest and `seated` the one a bare `name` runs. 404 `not_found` for a name the Desk holds no version of, 409 `stateless`, 404 for a Desk the list does not hold |
//! | `POST /verb/desk/<id>/indicators/<name>/seat` | `DeskSeat`: the Desk custom's version `version` seated, so every binding on the bare `name`, the Desk's catalog row and an alert set from now on take it; a binding on `name@N`, an alert already set and every version file stay as they are. The seat is a pointer beside the versions (`indicators/<name>/seated`), the newest seated by removing it; the next `indicators/write` seats the newest again. The indicator pass runs before the answer. 200 `DeskVersions` as read after it, framed `changed desk/<id>/indicators/<name>/versions` and `changed desk/<id>/catalog`; the version already seated answers so and changes nothing. 404 `version` for a version the name does not hold, 404 `not_found` for a name with none, 422 `compile` for a version held uncompiled (its held sentence, else `@<N> did not compile; write it again`), 409 `stateless`, 404 `desk` |
//! | `GET /read/desk/<id>/playbooks/<playbook>/versions` | 200 `DeskVersions`, a saved playbook's versions, as `indicators/<name>/versions` lists a custom's, `seated` the one its reads and runs take. 404 `not_found` for an id the Desk saved no version of, 409 `stateless`, 404 for a Desk the list does not hold |
//! | `POST /verb/desk/<id>/playbooks/<playbook>/seat` | `DeskSeat`: the saved playbook's version `version` seated, so `GET /read/desk/<id>/playbooks[/<playbook>]`, its catalog row and `playbooks/<playbook>/run` take it; a run in flight keeps its recipe. A pointer beside the versions, as a custom's seat; the next `playbooks/write` of the id seats the newest again. 200 `DeskVersions` as read after it, framed `changed desk/<id>/playbooks/<playbook>/versions` and `changed desk/<id>/catalog`; the version already seated answers so and changes nothing. 404 `version` for a version it does not hold, 404 `not_found` for an id with none, 400 `bad_ask` for a version that does not parse (why), 409 `stateless`, 404 `desk` |
//! | `POST /verb/desk/<id>/instruments/compare` | `IdeaAsk`: a trade idea on a stored study's symbol and 1 to 8 candidate instruments to carry it, each priced over the study's session paths (its first path row's lines; with `split`, the mean paths of that side's own periods at the study's first horizon): an item bracketed at the idea's stop and take moved by their percent from its `price`, judged on each bar's low and high, the stop first where one bar reaches both; a spread settled at intrinsic at the path's end, bought at its legs' natural ask read off the hub; an event unpriced. Each candidate's order is routed as the order doors route one, on the window's stage, its `costs` the chosen row's `cost.all_in`. 200 `IdeaCompare`, kept in memory as the next `cmp-<n>`, the newest 16. 400 `bad_ask` (no candidates or more than 8, a stop or take on the wrong side, an item that is no future or equity, bad legs, an unbounded spread, a split the study has not); 404 `not_found` (no such study, or one with no card), `desk`; 409 `no_sessions` (no full path), `no_multiplier` (a spread's legs state none), `stored_older` (a study an older Taji stored: run it again, or post it again where its spec no longer reads) |
//! | `POST /verb/desk/<id>/studies/run` | `Spec`: a study, run on a thread and a script lane of its own, one symbol at a time, each symbol's closed bars read on the bulk lane as of `to_utc` (C4). 200 `StudyRun` once it ends, stored as it ended at `<desk>/studies/<id>.json`, else 2 s after the request `running` with its progress, which `GET /read/desk/<id>/studies/<study>` reads on. A symbol whose bars do not read or measure is a `gaps` row, `tried` naming each provider asked and why it answered no bars; a `benchmark` that does not read ends it `failed`, its `reason` saying so. 400 a spec it cannot run (`exceeds needs a threshold`, `C4: …` for a split on a figure read now, `revises <id>: no such study on this desk`, `carried` beside `revises`, an indicator, parameter or plot an alert would refuse, `sma params: unknown field …, expected one of …`); a study's `carried` counts that many variants of its lineage run elsewhere into its variant and its bar's divisor, and each revision takes its root's; 404 `desk` |
//! | `POST /verb/desk/<id>/studies/<study>/cancel` | `Nothing`: the study stops after the symbol it is reading, every symbol after it a gap `cancelled before it was read`, and ends `cancelled`. 200 `StudyRun` as it stands; 404 `not_found` for no study of that id run on this Desk since Taji started, 409 `not_running` for one that has ended |
//! | `POST /verb/desk/<id>/tables/<table>/cancel` | `Nothing`: a playbook's table stops after the symbol it is reading, every symbol after it a gap `cancelled before it was read`, stored so, and ends `cancelled`. 200 `TableRun` as it stands; 404 `not_found` for no table of that id run on this Desk since Taji started, 409 `not_running` for one that has ended |
//! | `POST /verb/desk/<id>/watchlist/{add,set,create,rename,pick,flag,unflag_all,copy,clear,delete}` | the active list, or with `list` the list of that name (404 one there is not). `add` `NewListing`: one item listed as `kind:key`, or `###<name>` a section row kept as written; at row index `at`, else the end. `set` `ListDisplay`: the members named, `columns` the figures in the order above, then the added `{product}` and `{tool}` columns in the order added, duplicates dropped, each given the kernel's `label` (a product column reads `call_wall` as "Call wall", each word not its default after it, "Call wall (rate_pct 5.5)", led by its product where another product's added column takes the same word, "<product> · Call wall"; its words stored canonical, as an alert's product operand stores them; a tool column "<table title> · <column label>"; a sent one is replaced); 400 `bad_column` for an unknown product, column or table, a snapshot product, a `symbols` word, a column that is neither a number nor a bool, `rank` on a table not ranked, and 400 `too_many` past six added. `create` `ListName`: a new empty list, made active; `rename` `ListRename`; `pick` `ListName`: another list, made active. `flag` `ListingFlag`; `unflag_all` `Nothing`: every flag; `copy` `ListRename`: the active list copied under `name`, made active, or the list `list` copied under `name` beside it, the active list staying; `clear` `Nothing`: the active list's rows emptied; `delete` `ListName`: a list not active, 409 `list_shown` the active one. Each 200 `Changed`, a frame on `desk/<id>/watchlist` then and whenever a row's figures or added cells move, and whenever a table of the Desk is stored again. 400 naming a missing or malformed member (`set` with none: `columns, logo or show`; `at` past the end; a section flagged names `symbol`), 409 `duplicate` a listed row or a list name taken, 404 `desk`/`list` (an unknown Desk or list); 409 `list_full` for a list at its cap |
//! | `POST /verb/desk/<id>/watchlist/remove` | `Listing`: unlists the row from the active list; 200 `Unlisted`, a frame on `desk/<id>/watchlist`, 404 `symbol`/`desk` (one not listed, an unknown Desk), 400 naming a missing or malformed member |
//! | `POST /verb/desk/<id>/symbol_notes/add` | `SymbolNoteDraft` — a note on `symbol`, or on none, 200 `NewSymbolNote`, framed. 400 an empty `text`, 404 `desk` (an unknown Desk) |
//! | `POST /verb/desk/<id>/symbol_notes/{edit,remove}` | `SymbolNoteEdit` (the note's text, made newest) / `SymbolNoteId`; each 200 `Changed`, `node` `desk/<id>/symbol_notes`, framed. 400 an empty `text` or a missing `id`, 404 `desk`/`note` (an unknown Desk or `id`) |
//! | `POST /verb/desk/<id>/notes/add` | a desk note, `DeskNote` — what an external agent wrote on the Desk, which persists across a relaunch; 200 `NewNote`, 400 an empty `text`, 404 `desk` (a Desk the list does not hold) |
//! | `POST /verb/desk/<id>/{switch,rename}` | `Nothing`, `DeskName`; 200 `DeskRef`, 404 `desk` for a Desk the list does not hold |
//! | `POST /verb/desk/<id>/delete` | `Nothing`; 200 `DeskRef` — the Desk leaves the list and its directory goes, and its Agent panel chats are closed and forgotten, as is one still opening, and nothing is filed under it again (a chat moved out of it stays; one moved onto it whose home Desk remains is filed back there, unpinned, its title and text kept, an open one running on), and its strategies disarmed: out of the vault's index (under a locked one, at the next unlock), each held `Kernel` `desk_deleted` until it is out of force (its entries cancelled, its exits left, told once as `strategy_held`), and `<state dir>/strategies/<id>/` removed whole, a proposal, snapshot and `state/` included, so a Desk made again under its id inherits none; 404 `desk` (a Desk the list does not hold). The last Desk goes too, leaving none. When the active Desk went, `changed ui/active` |
//! | `POST /verb/ui/{display_tz,stage,cursor,point,takeaway,sources}` | `DisplayZone` / `StageChoice` / `Cursor` / `Pointing` / `TakeawayAsk` / `ToolSourcesAsk`; 200 `DisplayZoneSet` / `StageSet` / `Crosshair` / `Pointer` / `Takeaway` / `ToolSources`; `cursor` is the window's, replaces the node whole and 404s `desk`/`pane`; `point` is the agent's, replaces the last one, 400 a missing `desk`, `time` or `price` or a `label` past 80 chars, 404 `desk`/`pane` (a Desk or pane that is not there); `takeaway` is the agent's, stamped with the posting chat (`chat`), replaces its Desk's (`desk/<id>/takeaway`), and `ui/takeaway` is the newest Desk's; `{}` clears every Desk's; `{desk}` alone clears that Desk's, and with `at_utc` only while that is its takeaway's `at_utc`; either answers the Desk's takeaway after it, 404 `desk`; 400 `at_utc` without `desk` or beside a `headline` or other member, a missing `desk`, a blank `headline` or ask, an ask starting with `/`, a repeated ask, a string past its bound or a list past its cap, an unknown member or tone, a `note` with no `to`, a `sketch` off a note or of under 2 values, a bar's `of` 0 or `hits` past it, 404 `desk`, 404 `pane` (a spotlit or anchored pane not in the Desk's layout grid, or a `price` anchor whose pane is not a chart pane); `sources` is the agent's, stamped with the posting chat (`chat`), replaces the last one, `{}` clears it, 400 a missing `desk`, `items` outside 1 to 6, a blank `name` or part or one past 40 characters, an `image` past 5, `parts` outside 1 to 3 or an unknown member, 404 `desk` |
//! | `GET /read/ui/settings` | 200 `SettingValues`, `{"<key>": <JSON value>, …}` — the window's settings, kept in `<state dir>/settings.json` across launches and ports (the browser's storage is keyed by the page's origin, which moves with the port), `{}` on a fresh state dir; an unreadable or unparsable file is one `taji.log` line and `{}`; `/describe` gives it a line. Answered on the connection thread |
//! | `POST /verb/ui/settings/set` | `Setting`; the file written `<file>.tmp` then renamed on every set. 200 `SettingSet` and `changed ui/settings`, and `changed link` for a `data.<provider>` key: `false` switches that provider's data off, `true` or `null` on. Off, no read or stream routes to it, one naming it (`provider`, or the class's `link.prefer` where it serves the read) is 422 `not_linked` `<provider> data is off: turn it on in Connections`, its open streams lapse in those words and re-route, and its accounts stay linked and tradable; 400 `bad_ask` naming a key the kernel reads that `value` is not the type of (`docs/reference/configuration.md` § Settings) or a key neither the kernel nor the window has (the window's own are under `taji.`, `voice.` and `plugin.`; a `null` still clears one the file holds), 400 a missing or malformed `key` (`^[a-z0-9._-]{1,128}$`) or a missing `value`, 413 a value whose JSON passes 256 KiB, a map passing 4 MiB, or one plugin's `plugin.<id>.*` keys together passing 256 KiB; the `agent` token's set of `taji.trading` (One-click trading), `taji.plugins.registry` (where plugins install from), `taji.keys` (the hotkeys, an order's among them), `taji.open_at_login` (whether Taji opens at login), `taji.agent.wakes` (which tools and strategies start the user's agent), `update_url` (where the update page is read from) or `report_url` (where a report is sent) parks for approval (any verb, below). `taji.agent.wakes` is `{"plugins": [<written plugin id>], "strategies": [<desk>/<plugin>/<name>]}`: a fault of each plugin, and a Kernel hold of each strategy, starts a turn of the user's agent (`GET /read/agent/wakes`). `desks.active`, `desks.order` and `ui.display_tz` are the kernel's keys, the active Desk, the Desks' order (`desks/order` sets it) and the display zone it reopens on (none under `TAJI_STATELESS=1`): it rewrites each with its own value on its next pass, within half a second, after a set that changes or removes it |
//! | `GET /read/ui/sounds` | 200 `OwnSounds` — the user's own sounds, which a sound cue (`taji.sounds`) may name beside Taji's, by `name`; each `file` under `<state dir>/sounds/` beside its index `sounds.json`, served tokenless at `GET /app/sounds/<file>` (`audio/wav`, `audio/mpeg` or `audio/ogg`; 404 a file the index does not name), `[]` with none |
//! | `POST /verb/ui/sounds/add` | `NewSound`; stored as `<name, lowercased, its runs of other characters one ->.<kind>`, a name already held replaced. 200 `OwnSound` and `changed ui/sounds`; 400 a name, kind or base64 that is not one; 413 `too_large` |
//! | `POST /verb/ui/sounds/remove` | `SoundName` — the file and its row go. 200 `Unsounded` and `changed ui/sounds`; 404 `sound` for a name none has |
//! | `POST /verb/link/vault/mint` | `Sealing` — seals the vault under `password`, minted when absent, and with `device` `true` a device slot too, in one write: the kernel asks the device first (one prompt; two with Windows Hello), so a refused ask seals nothing (without one the password alone opens it until `enroll_device`); 200 `VaultMinted` (the one answer that ever carries a secret) before the boot it started lands (a row it brings up reads `connecting` until then, one it carries stays `bound`, `settling`); 400 `bad_device` for any `device` but `true` or `false`; 409 `already_sealed`, `vault_busy`, `device_unavailable` (no sensor, no helper, or the OS will not ask now), `cancelled` (dismissed, or unanswered for 60 s), `vault` |
//! | `POST /verb/link/vault/{unlock,lock,forget}` | `Unlocking` / `Nothing`; 200 `VaultStanding`, 409 the refusal in one word. `unlock` answers before the boot it started lands: a row it brings up reads `connecting` until then, one it carries stays `bound`, `settling`. `mint`, `unlock`, `rekey`, `prove`, `unlock_device` and `enroll_device` derive their key or ask the device off the loop, blocking until it answers: while one runs, every other credential verb but `lock` is 409 `{"error": "vault_busy", "verb"}`, and a `lock` wins over an `unlock` or an `unlock_device`, the unlock it overtook answering 409 `locked`, runs at once over an `enroll_device`, which answers 409 `locked` whether or not its write landed first, or a `prove`, which answers 409 `locked`, and waits for a `mint` or a `rekey` to land, then locks. `forget` deletes every credential and the agent mark (`agent.json`, framing `agent`). A lock stops nothing running: bound accounts, running seats and the hub's built clients keep what they hold; what needs the vault next is refused; 409 `wrong_password` for a password the vault does not open |
//! | `POST /verb/link/vault/rekey` | `Rekeying` — re-seal every record under the new `password` once `current`, the backup password, opens the password slot (proven before anything is written: a session the device opened is not proof); the vault stays open. 200 `VaultStanding`, 400 `current` blank, 409 `locked`/`unsealed` when there is nothing open to re-seal (before `current` is tried), `wrong password` (`current` wrong or missing; nothing written). The old password stops working at the next unlock |
//! | `POST /verb/link/vault/prove` | `PasswordProof` — whether `password`, the backup password, opens the open vault's password slot, as `rekey` proves `current`; nothing written, no boot, the lock clock untouched. 200 `VaultStanding`, 400 `password` blank, 409 `locked`/`unsealed` (before `password` is tried), `wrong password` (`password` wrong or missing) |
//! | `POST /verb/link/vault/{unlock_device,enroll_device}` | `Nothing` / `PasswordProof` — the device slot: the kernel asks the device itself (Touch ID through `taji-unlock` beside its binary; Windows Hello in the kernel, its prompt owned by the foreground window; one prompt each, two at a Windows Hello enrolment, `cancelled` once unanswered for 60 s), and the device's secret never crosses the wire. `unlock_device` opens the vault through the slot as `unlock` does with the password, and starts the TTL as it does, while unlocked too; `enroll_device` on an open vault proves `password`, the backup password, against the password slot (blank: 400; wrong or missing: 409 `wrong_password`, no prompt, nothing written; a session the device opened is not proof), then asks the device for a new slot and writes it over the open vault's, replacing any, a refused ask leaving the old one. No verb removes the slot. 200 `VaultStanding` and `changed link`; 409 `no_device` (no slot), `device_invalid` (the slot no longer derives: a changed enrolment or another device's file; the password opens it, then `enroll_device` again), `device_unavailable`, `cancelled`, `not_sealed` (`unlock_device`), `unsealed` (`enroll_device`), `locked` (a lock overtook it, or `enroll_device` with nothing open, before `password` is tried), `vault_busy` |
//! | `POST /verb/link/vault/ttl` | `LockAfter` — the absolute lock after an unlock, on (12) or off, written to `<state dir>/vault.json` `{"ttl_hours"}` (absent is 12); 200 `VaultTtl` and `changed link`, 400 `hours` for any other value |
//! | `POST /verb/link/venue/link` | `VenueLink` — `live` seals the pair under the venue's live record and mints a live account row; on the agentic venue it is live either way (the venue has no paper account) and the pair is the grant's `{key: refresh token, secret: DCR client id}`; on a gateway venue there is no pair and `live?: bool` is the live-intent rule's (`env: live` without `live: true` 409 `live_intent`, `live: true` on paper 409 `not_live`, before the vault): the ceremony walks this env's ports on 127.0.0.1 (paper 4002 then 7497, live 4001 then 7496) and client ids 1701, 1703, 1705 on 326, and seals the Gateway whose login lists the env's accounts as `{key: host:port, secret: client id}` (under its live record for live); a typed `key`+`secret` is the scripted override; it fails `not_running` (no port accepted TCP), `unreachable` (the handshake or the listing failed), `client_id` (every id 326), `no_accounts`, or `env` when the login's accounts are not the env's (`DU` is paper); on a futures venue the body is `{name, password, cid, sec}` in place of a pair (a missing field is 400 naming it): the kernel logs in on the env's host (demo for paper), lists the accounts and seals `{method: login, name, password, cid, sec, device_id}` (under its live record for live; `device_id` minted once and kept across relinks), a refused login answering 409 `{"error": "denied", "reason": <the venue's errorText>, "record"}` and a locked-out one `captcha` or `penalized`; 409 `vault` before any dial on a vault that is not open (any venue), 400 `bad_ask` for a venue word this build does not have, for an `env` of any other word, `live` on a venue whose live credential is not a pasted pair (the refresh-token venue signs in), or `paper` on a venue with no paper account. A body that seals a live record (`env: live`, `live: true` on a gateway venue, the agentic venue) while `link.vault.device.enrolled` is `true` has the kernel ask the device itself after that `vault` check, before any dial (one prompt, as `vault/unlock_device` asks): 409 `cancelled`, `device_unavailable` or `device_invalid` dial and seal nothing; while it asks, every other credential verb but `lock` and `venue/cancel` is 409 `vault_busy`, a `lock` wins, the link answering 409 `vault`, and a `venue/cancel` ends the link as it ends any (the prompt stays until answered or timed out, and lands nothing). It BLOCKS until the link ends (90 s at most, counted after that proof, then `timeout`), never for the boot it starts: 200 `VenueLinked` once the record is sealed and its rows minted, each row as `link.accounts` says it then (on a first link or a rotation `state` `connecting`, `bound` false, `reason` `connecting to <venue>`, while the boot it started brings the row up; `bound` only where nothing boots, `settling` true on a row an earlier flight still carries), and the venue's tier (`null` for none), or 409 `{error, reason, record}` with the tag word; `changed link`/`failed link` frame the same, and the row's `bound` arrives on a later `changed link` frame or a read of `link/accounts`. Every credential verb (`vault/*`, `venue/*` but `cancel`, `data/*`) is 409 `{"error": "linking", "record", "verb"}` while a link is in flight. On a venue that is already linked, `venue/link` REPLACES the stored pair and boots the order path again on it — the rotation is the same act as the first link. The `agent` token's call parks for the user's approval (any verb, below), and `read/approvals` serves none of its body but its `venue`, `provider`, `env` and `live`; 409 `gateway`, `captcha`, `client_id`, `env_mismatch`, `no_accounts`, `not_running`, `penalized` or `record` as the venue refuses, 502 `unreachable` where it does not answer |
//! | `POST /verb/link/venue/oauth` | `VenueSignIn` — `callback` an OAuth venue's alone, whose loopback serves TLS on one leaf certificate kept in the state dir, which macOS asks once to trust (the browser warns only where it is not trusted), and which has a live record alone; on it a body with neither `key` nor `secret` signs in again on the sealed record's key, secret and callback (a `callback` given wins), 409 `key` with none sealed. A sign-in mints a row for each account the venue lists, paper and live alike where its one record serves both envs, so on any venue that declares a live record it asks the device first as `venue/link` does, the same refusals before the page opens or a token is minted, nothing sealed. The kernel opens the venue's sign-in page itself (`link.linking.url` carries it), holds a loopback listener for the redirect, and BLOCKS for the sign-in, five minutes at most, counted after that proof: `venue/link`'s 200 once the record, key and secret with it, is sealed and its rows minted, or 409 `denied`/`exchange`/`invalid_key`/`cancelled`, 504 `timeout`. 409 `vault` while the vault is not open; 400 `bad_ask` for a venue word this build does not have, a venue that takes a key instead, any other callback or one on a venue that fixes its own, a `key`/`secret` missing, a `callback` not a string. On the refresh-token venue, `refresh_token` given skips the sign-in page and the loopback: the kernel mints a token off it, lists the accounts and seals the same record, 409 `exchange` (the grant refused) or `invalid_key` (the accounts read refused) with nothing sealed; 400 `bad_ask` for `refresh_token` on any other venue, with a `callback`, or not a string; it crosses in the request only. The key and secret cross in the request only, never in an answer or a frame. The `agent` token's call parks for the user's approval (any verb, below), and `read/approvals` serves none of its body but its `venue`, `provider`, `env` and `live` |
//! | `POST /verb/link/venue/redirect` | `SignInRedirect` — the URL checked as the loopback checks it (each value percent-decoded, our `state`, the callback's path), its code handed to the sign-in in flight, whose blocked `venue/oauth` answers the verdict; this one 200 `RedirectHanded`, 409 `idle` with no OAuth sign-in waiting, `denied` for `error=` or another `state`, `redirect` for no code or another path; 400 `url` missing. The URL is never echoed or logged; the link lock admits it. The `agent` token's call parks for the user's approval (any verb, below), and `read/approvals` serves none of its body but its `venue`, `provider`, `env` and `live`; 409 `redirect` for a pasted URL with no code or on another path |
//! | `POST /verb/link/venue/start` | `SignInStart`, 200 `VenueLinked`; 400 `bad_ask` for a word that is not the agentic venue. The agentic venue's sign-in is the kernel's own OAuth grant: register a client, open its consent screen in the browser (`link.linking.url` carries it), catch the redirect on a loopback port, exchange, list the one Agentic account, then `link/venue/link`'s sealing path. BLOCKS for the sign-in, five minutes at most, counted after the device's proof `venue/link` asks for a live record (409 `cancelled`, `device_unavailable` or `device_invalid` before the browser opens, nothing granted): `venue/link`'s 200, 409 `vault` before any grant while the vault is not open, else 409 `register_refused`, `denied`, `exchange`, `no_agentic`, `many_agentic`, `invalid_key` or `cancelled`, or 504 `timeout`. The `agent` token's call parks for the user's approval (any verb, below), and `read/approvals` serves none of its body but its `venue`, `provider`, `env` and `live` |
//! | `POST /verb/link/venue/cancel` | `Nothing`; ends the link in flight, a live one still waiting on the device's proof included: its blocked call answers 409 `cancelled` (framed `failed link`, read at `last.err`) and this one 200 `LinkCancelled`; 409 `idle` when nothing is in flight. The one credential verb the lock admits |
//! | `POST /verb/link/venue/unlink` | `VenueUnlink`; 200 `VenueUnlinked` — the key leaves the vault, the arms that read it come down, and every account row reading that record binds nothing at the next boot; 400 `venue` or `env`; 409 `unlinked` when no record of that venue (in that env) is sealed; 409 `vault` when the delete was refused, which leaves the record sealed. An order already working stays at the venue. The `agent` token's call parks for the user's approval (any verb, below), and `read/approvals` serves none of its body but its `venue`, `provider`, `env` and `live` |
//! | `POST /verb/link/data/link` | `DataKey`; 400 `bad_ask` (`provider is not one that links a key or signs in`) for a provider word this build does not have or a provider that takes no key (the metered, keyed and series sources and a plugin whose `[sign_in]` is a key do), a missing `key`, 409 `{"error": "budget_unset", "needs": "link/data/budget"}` for a metered provider (`link.metered`) while the device's data budget is unset, before any vendor call, 409 `vault` while the vault is not open, 409 `linking` while a venue link is in flight; 200 `DataLinked` and `changed link`. It BLOCKS on the vendor first, on the provider's own check (each vendor GET five seconds at most; the metered source prices one daily bar and buys none; the keyed source one stocks minute-bars GET and, on its 200, each class's sockets, which set the plan; a series source one `series` GET; a plugin whose `[sign_in]` is a key its process's `check`, within its `call_timeout_s`), and only the vendor's yes seals the key: any other answer is 409 `rejected`, `reason` the vendor's own words, and a vendor that cannot be reached is 502 `unreachable`; both seal nothing and frame `failed link`. The key never comes back out. A data link touches neither the venue nor the arm. The `agent` token's call parks for the user's approval (any verb, below), and `read/approvals` serves none of its body but its `venue`, `provider`, `env` and `live` |
//! | `POST /verb/link/data/unlink` | `DataSource`; 200 `DataUnlinked` — the key leaves the vault, or a plugin's sign-in, its login forgotten; 400 `bad_ask` as for the link (a plugin that signs in is taken by either kind), 409 `vault` when the delete was refused. The `agent` token's call parks for the user's approval (any verb, below), and `read/approvals` serves none of its body but its `venue`, `provider`, `env` and `live` |
//! | `POST /verb/link/data/reopen` | `Reopening`; starts again the provider's source whose `down` a status or `data/liveness` names with `reopen: true`, its own or an option's (Robinhood's window: Chrome started again, or its page run again). 200 `DataReopened` `{reopened}`, the provider's word; 400 `bad_ask` for no provider's word; 409 `not_reopenable` for a provider whose source does not reopen, or one that is off or not seated. The `agent` token's call parks for the user's approval (any verb, below) |
//! | `POST /verb/link/data/sign_out` | `SigningOut`; switches the provider's option off (`data.<provider>.<option>` set `false` as `ui/settings/set` sets it, so the source stops it), then the source forgets the sign-in the option keeps (Robinhood's window: its Chrome profile). 200 `DataSignedOut` `{provider, option}`; 400 `bad_ask` for no provider's word or an option it does not declare; 409 `not_signed_in` where the option keeps no sign-in (`link.data`'s `options[].signed_in` false), nothing changed. The `agent` token's call parks for the user's approval (any verb, below) |
//! | `POST /verb/link/plugin/oauth` | `PluginSignIn` — signed in as `venue/oauth` signs in, on the user's own app: the kernel opens the manifest's `authorize` page (`link.linking.url` carries it), holds the declared callback's loopback (an `https://127.0.0.1` one on the state dir's loopback leaf), exchanges the code at its `token` url by Basic or the form as `client_auth` says, with PKCE where `pkce`, and BLOCKS for the sign-in, five minutes at most: 200 `PluginSignedIn` once the sign-in is sealed under the plugin's id and its process greeted with it (no account rows: a sign-in reads data), or 409 `denied`/`exchange`/`cancelled`, `port`/`callback` before the page opens, 504 `timeout`; `changed link`/`failed link` frame the same. 409 `vault` while the vault is not open; 400 `bad_ask` for a plugin that does not sign in by OAuth or a missing `client_id`/`client_secret`. The client id and secret cross in the request only; a refresh its token url refuses marks `data.<plugin>.expired` until it signs in again |
//! | `POST /verb/link/data/budget` | `DataBudget`: the device's data budget, written to `<state dir>/data_budget.json`, which holds every fetch; 0 counts as set. 200 `BudgetSet` and `changed link`; 400 `data_budget`. The sheet's metered-source and budget forms post it; the `agent` and `page` tokens are 403 `scope` |
//! | `POST /verb/link/venue/redetect` | `Nothing` — probe the stored key again for its plan tier, BLOCKING as `venue/link` does (90 s at most): its 200, rows as `venue/link`'s, once the tier is written to `venue.tier`, 409 `storage_failed` when nothing is linked or the vault holds none, 409 `method` for a venue with no tier to probe |
//! | `POST /verb/link/accounts/<handle>/approve` | `RoutingConsent` — whether the router may choose this LIVE row for an order that names no account; the click is the consent, and no phrase, and a call but the by-hand token's parks for the user's approval, a plain page's or the sheet's 409 `not_by_hand` (any verb, below). 200 `AccountChanged`, the row as `link.accounts` reads it, and `changed link`; 400 `approved` for a missing or non-bool one, 404 `account` for a handle this device has no row for, 409 `locked` on a live row while the vault is `locked`, nothing written. A paper or sim row accepts it and stays approved |
//! | `POST /verb/link/accounts/<handle>/approvals` | `ApprovalsSwitch` — whether the trading verbs that can send an order on this row wait for the user's approval but on the by-hand token; every row kind takes it, and it is the user's alone (`agent` 403 `scope`), turning off approvals that are on the by-hand token's alone (403 `hand`, any verb, below). 200 `AccountChanged`, the row as `link.accounts` reads it, and `changed link`; turned on, every strategy armed on the row but by hand is held `Kernel` `approvals_on`, signed into the vault's index, until it is armed again on the by-hand sheet token: turning them off, a restart and `resume` lift nothing; 400 `on` for a missing or non-bool one, 404 `account` for a handle this device has no row for, 409 `locked` on a venue row while the vault is `locked`, and turning them off while such a hold on one of the row's strategies is not yet signed (the vault locked when they turned on), nothing written |
//! | `GET /read/approvals[/<id>]` | 200 every approval pending and each that went final in the last hour, in the order they parked, or the one `<id>` names (404 `no_approval`): `ApprovalList`, each an `Approval`: `route` the held verb's target and `body` what it is sent with (a `link` verb's only its `venue`, `provider`, `env`, `live`, `hours` and `approved`, `link/prefer`'s its `kind`, `class`, `product` and `value`, `link/account/alias`'s its `id` and `alias`, a strategy's `arm` its `digest` and its `resume` `{}`: every other field, a key, secret, password, token or URL among them, or what a strategy's ask was asked over, is sent on approval but never read back), `account` the handle it acts on (`null` for none), `act` the `summary` without its ` on <account>` (its words then any `: <reaches>`), `summary` the order in the ticket's words then ` on <account>` for an `orders/<class>/place`, for an `account/market` (the market order it sends, at its default time in force) and for a `draft/place` (the draft its `rev` names; `RKLB · BUY · LIMIT 12.50 · 100 shares · DAY on <account>`, a spread its header then `<n> combo[s]` and the time in force), a link verb's act and its venue or provider and env (`link <venue> paper`, `unlink <provider>`), an `agent` verb's and its platforms (`connect claude-code`), `<act> on <account>` for any other verb, a withdrawal's then `: withdraws <exit>; …; leaves <n> <symbol> shares bare` (each exit `<SIDE> <qty> <symbol>[ at <price>][ <leg> <price>…] (<intent_id>)`, `<SIDE> <qty> <symbol> (the venue's <order_id>)` or a plan's `<label> <leg> <price> on <symbol>`; the shares those exits cover, up to the position, or `no shares`), an act on orders Taji did not place then `: <SIDE> <qty> <symbol> at <price>, placed outside Taji` (a reprice's `from <price> to <price>[ (<leg>)]`) or `: withdraws <n> orders placed outside Taji (<intent_id>, …)`, a withdrawal beside it then following `; `, `item` the item an order trades, for a live quote beside it (a spread's its `spread:` one; `null` for any other act), `client` the outside agent that asked, a label it gives itself and no grant, as `x-taji-client` told it (`ClientRef`; `null` for a chat's, a pane's or an untold one), `preview` the `orders/<class>/preview` answer of the order a place, `draft/place` or `account/market` sends, as of the park, `null` where it was refused, a strategy's `arm` its whole arm form (`StrategyForm`, whose `lines` are what you approve) and its `resume` its row as `GET /read/strategies` lists it (`Strategy`), `null` for any other verb, `state` `pending`, `approved` (being sent), `done`, `declined` or `expired` (pending at `expires_at`, never sent), `expires_at` the Unix second from which it can no longer be approved: an hour after it parked, or sooner the end of the session the order it places is for, the first after it parked (regular hours', an option's own and a half day's with them; extended hours', pre-market's or the 24-hour session's; the open or the close an auction order joins; a future's at 17:00 ET; a spread's by its first leg to end; none for a crypto or forex pair, or for a `Gtc` order that rests at a price), `by` the scope that approved or declined it, `result` the sent verb's answer, an `ApprovalResult`, a refusal at the last moment included, and an expired one's the refusal saying what ended (`Regular hours ended before this was approved; nothing was sent`), `stakes` what it puts at stake in the person's words, a `Stakes`, built at park and never refreshed: `verb` the act's own imperative (`Place order`, `Replace order`, `Cancel order`, `Close position`, `Arm strategy`, `Resume strategy`, `Allow auto-routing`, `Link account`, `Change setting`…; any other trading verb `Send to account`, any other `Approve request`), the card's title and its button; `sentence` one line of clauses joined by ` · ` (`Buy 10 AAPL at 185.00 limit on Alpaca (live) · $1,850.00 · 1.8% of buying power · no stop`: the order sent, the account by its alias, else its brokerage, and its side; then what it does to the position in shares, `reduces your position from 100 to 40`, `closes your position`, `closes your position and opens a short of 50`, `adds to 100 AAPL`, counting what every other entry working on its side still has to trade and naming it, `; a sell of 30 is already working`, nothing where what the account holds is unknown; a market order's `about $…`; an order that reduces the position no share or stop clause; a naked short call `risk unlimited above 105.00`; a spread its `summary`'s words then its legs, `opens 4 legs`, then `max loss $…`, `max loss unbounded` or `max loss not known`; a strategy's `Let <name> place orders on its own with real money · up to $<cap> at a time`), a clause whose figure is unknown left out, never a handle, route or id; `side` `live`, `paper` or `sim` (the row the act acts on; `null` for none), `standing` true for a strategy's arm or resume and `link/accounts/<handle>/approve`; `notional` the order's dollars (qty × its limit, else its stop, × the preview's multiplier, else the account's own point value, 1 for a share or a pair; a market order's preview `notional`; `null` for a pair not quoted in dollars), a strategy's `notional_cap`, `buying_power_pct` it as a percent of the account's buying power for its class (`null` for an order that reduces the position or is itself a stop, and for a strategy), `stops` each tranche's stop, `risk` Σ qtyᵢ·|price − stopᵢ|·point value, else a spread's bounded max loss, `fee` the preview's, `rationale` the reason the agent's staged draft gave (a `draft/place`; else `null`), each figure `null` where Taji does not know it (a refused preview never stops the park) and `details` `[{label, value, warn}]` rows drawn verbatim, no two of one label, an order's only where it differs from a plain regular-hours day limit: `Order`; `Leg <n>` with opens or closes; `Position`, `warn` where it crosses flat or opens a short; `Limit`; `Trail`; `Volatility`; `Walk`; `Cost`/`Proceeds`/`Notional`, `Not known: <why>` where it has none; `Buying power`; `Stop` and `Take profit`, or `Exit <n>` with its quantity where there are several (`Stop` `None` with `warn` on an order that opens); `Risk to stop`/`Max loss` (`Unbounded` with `warn`); `Risk` of calls sold past the shares and long calls that cover them, `Not known` where what is held is; `Session` with its hours, and when it opens for an order that waits for it; `Time in force`; one per condition the venue holds; `Held by Taji`, the exits it holds `only while Taji runs`; `Price`, `Follows the mid until sent`, of a tracked draft; `Notice` of a break open on what it trades; `Estimated fee`; a link's `Brokerage` or `Data source` and `Account type`; `link/prefer`'s `Applies to` and `Sends to` by alias; `Agent`; `Setting` and `New value`; a strategy's `Strategy`, `Cap`, `Orders a minute`, `Expires`), never a key, secret, token or URL, `agent` the chat whose bridge parked it (`x-taji-chat`) as `{session, agent, name}`, else `null` (a pane's included), `pane` the pane that asked it as `{plugin, version, written}` (a pane's `draft/place`), else `null`; that chat's hand reads `asking`, `why` the `summary`, while it is `pending`; `origin` each Desk custom and each written plugin version the `agent` token read since its last order (a `GET /get/indicators` of its binding, `GET /` with it bound on the active Desk, a tables read, a playbook run's 200 or read-back whose `table` holds a column it computed, a watchlist read with a tool column over one; a written plugin's `GET /get/<id>.<name>` 2xx) as a `Sourced`, a Desk custom's `badge` as of the park and `said` `Read <name@N>, written on this desk: <badge text>`, a written version's `name` its `<id>@N`, `badge` `null` (the read names no column), `reach` the hosts it reaches as that read served them (`Reaches <h1>, <h2>.`, then ` New in <id>@N: <added>.` until its next seat; `null` for none), `lead` `Read <id>@N, written on this machine: ` and `said` `lead` and `reach` less its last stop (`Read <id>@N, written on this machine` where it reaches none), oldest first, at most the newest eight, `[]` for none and for any act but an order (an `orders/<class>/place`, `draft/place`, `reprice`, `cancel` or any other verb an account's approvals hold): the agent's order that parks or answers 2xx takes them, one refused or asked for again as it waits keeps them, a relaunch forgets them; `why` the gate's sentence on why the act is the user's: `Approvals are on for this live account.` or `… for this account.` (the account's approvals, on by default for a live row), `An order that names no account waits for your approval.`, `Letting the router pick a live account is yours to approve.` (`link/accounts/<handle>/approve`), `Asked from <who>'s pane. A pane's order always waits for you.` (a pane's `draft/place`, `<who>` `<plugin>@<version>` for a written plugin, `<plugin> <version>` for an installed one), and for the agent's acts held always `Acting on an order Taji did not place is yours to approve.` (a `trading` verb), `The vault's settings are yours to change.` (`link/vault/*`), `Links and their settings are yours to approve.` (any other `link` verb), `Connecting an agent is yours to approve.` (`agent/*`), `This setting is yours to change.` (`ui/settings/set`), else `This act is yours to approve.`; for its arm or resume of a strategy `Arming or resuming a strategy on a live account is yours to approve.`, `Approvals are on for this account.` or `You held this strategy: letting it trade again is yours to approve.`. In memory: a relaunch holds none and sends none. Each change frames `changed approvals` and `changed agent` |
//! | `POST /verb/approvals/<id>/approve` | no body; the by-hand token alone (`local` and a plain `page` 403 `hand`, any verb, below) — `pending` to `approved` once, then the held verb sent under the scope that parked it (`local`'s, the `agent` token's or a pane's `page`), past its gate, its own checks run then (a draft's `rev`, a plan's `plan_rev`, `live`, funds; a strategy's arm or resume your agent asked, sent as your approval by hand, measured again whole: a form changed since, or anything else it was asked over moved, is 409 `consent` and nothing armed or lifted): answers that verb's answer (`Relayed`), kept as `result`, the approval `done`. 404 `no_approval`; 409 `{"error": "state", "reason", "state"}` for one not pending: approved already, declined or expired (`approval <id> is expired: Regular hours ended before this was approved; nothing was sent`) |
//! | `POST /verb/approvals/<id>/decline` | no body; `local`, `agent` and `page` — `pending` to `declined`, `by` the caller's scope: the user's no, or the agent's withdrawal. 200 `Approval`; 404 and 409 as `approve`'s |
//! | `GET /read/strategies` | every scope alike: 200 `Strategies` `{rows}`, every strategy, each row armed in key order, then each proposal awaiting an arm, so a key lists both where a new proposal awaits beside its armed row; a proposal whose account is no longer linked is not listed. A row (`Strategy`): `key` `seat:<desk>/<id>/<name>` and its parts `desk`, `plugin` (the `<id>`) and `name` that its routes below take; `account` its handle as `link.accounts` lists it; `side` `paper`, `sim` or `live`; `runner` `child` or `process`; `state` `proposed`, `armed` (in force: the gate takes its orders and nothing holds it), `held` (`holds` says by whom and why) or `expired` (past `expires` on the wall clock, which only an arm lifts); `holds` `{person, agent, source, kernel}`, each holder's reason, `null` where it holds nothing: `person` your halt, `agent` your agent's, `source` the plugin's own, `kernel` Taji's (its first condition's words, a disarm on its way out of force, or why the gate leaves it out: a live account, its bounds); `conditions` each of Taji's (`StrategyCondition`); `by_hand` whether arming or resuming it takes the by-hand sheet token, its account live or its approvals on now; `caps` `{notional_cap, max_contracts, max_future_contracts, max_intents_per_minute, max_ref_price_age_ms, position_limits}` (`position_limits` by underlying); `orders` `{classes, kinds, reprice}`; `capital_usd`; `expires`; `program_digest` a `child` row's, `null` for a `process` row and a proposal (its arm form names it); `armed_at`, `null` for a proposal; `plugin_live` whether its plugin is opted in to trade live (`plugins/live`), `null` while the vault is locked. Never a balance, position, order, MAC or the digest of its plugin or parameters. Each change of the strategies frames `changed strategies` then `changed link`: an arm, halt, disarm or resume, a plugin's proposal, hold or release, a plugin moved, an approvals switch, a live opt-in set or cleared, a child's turn off and the minute's sweep |
//! | `GET /read/strategies/<desk>/<id>/<name>/arm` | every scope: 200 `StrategyForm`, the arm form of plugin `<id>`'s proposal `<name>` on Desk `<desk>`, measured again from the kernel's copy of it, the plugin as it runs now and the account's row: `lines` the kernel's own (`{n, text}`, on a live account a second line 1 naming whether its plugin is opted in to trade live and since when, line 10 only where Taji's record of the account holds positions, working orders or held exits under the key and no row does, as counts), `says` the plugin's words, `digest` sha256 over both (what `arm` posts), `by_hand` whether its account is live or its approvals on, and `refusals` (`{error, reason}`) each reason an arm would be refused now in its order (`account`, `live_closed`, `live_grant`, `runner`, `orders`, `reads`, `bounds`): never a balance, position or order. 400 `bad_ask` for a name off `^[a-z][a-z0-9_]{0,31}$`; 404 `proposal` for none, `desk`, `account`; 409 `not_running` (the plugin), `parked` (no trading root seated), `journal`, `bounds`, `refused` |
//! | `POST /verb/strategies/<desk>/<id>/<name>/arm` | `StrategyArm` `{digest}`, `local`, `agent` and `sheet` (any verb, below; a phone's device token is the sheet's, by hand inside its 300 s window): 200 `StrategyArmed` `{key, state: "armed", digest}`, its proposal moved to the row's snapshot, signed under the vault's MAC and named in its index, and in force once the kernel loads the registry again, before it answers. Your agent arms a paper or sim row on an account whose approvals are off, within its proposal's caps, as you do: it trades on after the agent's session ends until it is halted, disarmed or expired, or approvals are turned on. In order: 404 `proposal`; 403 `hand` for a row whose account is live or has approvals on but on the by-hand sheet token, and for a key held `approvals_on` or `live_grant` but on it (the agent's included), whatever its account's approvals now (that arm lifts both); 409 `consent` `{lines, says, digest}`, the form as it stands, for any other digest (a plugin updated, a proposal or program changed since the form you read); 409 `refused` `{refusals}` for any other reason the form lists but `bounds`, `live_closed` and `live_grant`; 409 `bounds` (a live row without positive caps, hours and an expiry included); 409 `live_closed` for every by-hand row while this system's lane gate has not passed (every system today); 409 `live_grant` for a live row whose plugin is not opted in (`plugins/live`); 409 `locked`, `unsealed`, `full` (128 rows), `vault`; 404 `desk`, `account`; 409 `not_running`, `parked`, `journal`. On the `agent` token a row whose account is live or has approvals on, or a key the agent disarmed while you held it, arms nothing: measured through each refusal above as your approval would arm it, it answers the first it meets, else parks one approval for you (202 `Awaiting`, any verb, below), `body` `{digest}` and `preview` the whole `StrategyForm`; 409 `busy` while an arm or resume of its key waits for approval, 429 `approvals_full`. Your approval is bound to the form, your hold's reason the agent's disarm kept under the key (or none) and whether you held a row armed under it: any of them moved since is 409 `consent`, nothing armed. Else it arms it by hand: it lifts `approvals_on` and `live_grant` and clears your hold's reason the agent's disarm kept |
//! | `POST /verb/strategies/<desk>/<id>/<name>/halt` | `StrategyHalt` `{reason?}` (at most 40 bytes; absent or blank `halted by you`, on the agent token `halted by your agent`), every scope, never parked: holds the row armed under the key on the trading root as its caller, `person` (`local`, a page, the sheet, a phone) or `agent`, and signs that hold into the vault's index where it is open, keeping the first reason a holder gave (under a locked vault it stands on the root until the unlock signs it). From then on its place, cancel and reprice are refused `409 held` on its lane, naming each holder (your agent's reason never told to the plugin), its unfilled entries are cancelled and the exits Taji holds over its filled ones, and its exit pairs over a position, still work and fire. 200 `StrategyStopped` `{key, state: "held", holder, reason, positions: [{symbol, qty}], working, cancelled: [{intent, outcome, reason?}], left: [{intent, why}]}`: what the hold read under the key from Taji's record of the account, its orders still working once it cancelled its entries, each cancel's outcome (`canceled`, `filled_instead`, `exits_withdrawn`, `already_terminal`, `unresolved`, `refused`), and each order it left working with why; a repeat holds nothing new, keeps the first reason and cancels what still works. A new hold tells `strategy_held` once. 400 `bad_ask` for a name off `^[a-z][a-z0-9_]{0,31}$` or a longer reason; 404 `not_found` for a key no row is armed under; 409 `parked` while no trading root is seated |
//! | `POST /verb/strategies/<desk>/<id>/<name>/disarm` | `{}`, every scope: holds the row as `halt` does, reason `disarmed`, then takes its key out of the vault's index with its holds and conditions and removes its `row.json` and snapshot (its `state/` stays): the kernel's next load stops its child and takes it out of force, and only then lifts every `person`, `agent` and `Kernel` hold on its key, the disarm's own included, so a key armed again (from a fresh proposal and its form) starts in force, before a restart and after; a hold the plugin put on its own row stays until it releases it. Its positions and the exits over them stay. The agent's disarm of a row you held keeps your hold's reason in the vault's index under its key, so its arm of that key parks for your approval until you arm it. 200 `StrategyStopped`, `state` `disarmed`. 400 `bad_ask`; 404 `not_found` for a key with no row; 409 `locked` or `unsealed` without the open vault and 409 `parked`, nothing held; 409 `vault` or 500 `io` after the hold, the row held and still armed |
//! | `POST /verb/strategies/<desk>/<id>/<name>/resume` | `{}`, `local`, `agent` and `sheet` (any verb, below; a phone's device token is the sheet's, by hand inside its 300 s window): lifts every `person` and `agent` hold on the row (on the `agent` token its own alone), its `crashed` condition, and `plugin_off` once its plugin is enabled and seated (and, for a row its plugin's own process trades, that process not off), from the vault's index and the trading root, and the `Kernel` hold once no condition remains; never a hold the plugin put on its own row (`source`) nor any other condition (`approvals_on`, `live_grant`, `program_changed`, `plugin_changed`, `expired`, `sandbox`, `side` and `failed` an arm lifts, `vault_locked` the unlock). 200 `StrategyResumed` `{key, state, released, lifted, conditions, source}`: `state` `armed` where nothing holds it now, else `held`, `released` the holders lifted, `lifted` the conditions, `conditions` those left, `source` the plugin's own hold's reason, else `null`. 400 `bad_ask`; 404 `not_found` for a key no row is armed under, `account`; 403 `hand` for a row whose account is live or has approvals on but on the by-hand sheet token, and 409 `live_closed` for every such row on it while this system's lane gate has not passed (every system today); 409 `locked`, `unsealed`, `vault`. On the `agent` token such a row, or one you hold, lifts nothing: measured through each refusal above, and 409 `live_grant` for a live row whose plugin is not opted in, it answers the first it meets, else parks one approval for you (202 `Awaiting`), `body` `{}` and `preview` the row as `GET /read/strategies` lists it; 409 `busy` and 429 `approvals_full` as `arm`'s. Your approval is bound to the row as armed then, your hold's and your agent's reasons (the vault's index and the trading root together) and its conditions: any of them moved since is 409 `consent`, nothing lifted. Else it resumes it by hand, lifting your hold and the agent's |
//! | `POST /verb/link/account/alias` | `AccountAlias` — what the user reads an account as, renamed whenever they like; nothing routes by it. 200 `Changed`, `node` `link`, and `changed link`; 400 `alias` for a blank one, one over 64 characters, or one another row already holds; 404 `account` for an id this device has no row for; 409 `write` for a row the filesystem would not take |
//! | `POST /verb/ui/snapshot` | `Recording`; 200 `Recorded` — the recording the quit path writes (`desk.json`, `layout.json`, `notes.jsonl`, `bars/<pane>.json` per pane, `trading.json` when a book is seated, `tree.json`), written for the ACTIVE Desk while the process runs. 400 a `dir` that is missing or relative, 404 `desk`, 500 `io` the filesystem's own words |
//! | `POST /verb/ui/quit` | `QuitAsk`; 200 `Quitting`, then the process flushes the store and exits. While `GET /read/busy` reads anything `held`, 409 `{"error": "holds_exits", "reason", "held"}` naming them, nothing stopped, unless `stop_exits` is `true`, which the `agent` token is refused 403 `scope`: quitting stops what Taji watches itself, a person's call. On the phone's door 403 `hand`, since nothing there starts Taji again |
//! | `POST /verb/ui/gone` | `Departure`, no undo step (the socket's close posts it); 200 `Departed`; 400 without `client` |
//! | `POST /verb/report/write` | `Report` — the user's words verbatim and the agent's diagnosis labelled as its own; writes `<state dir>/reports/<id>/` and sends nothing. `id` is `<at_utc>-<6 hex>` (`20260930T142233.512Z-a1b2c3`, `at_utc` to the millisecond, no colon). In it: `report.json` `{id, kind, at_utc, words, diagnosis, version, os, install_id, desk_id, accounts, booted_at}` — `install_id` 16 random bytes hex, minted into `<state dir>/install-id` on first need and never rewritten, `desk_id` the Desk `tree/` is of (the one named, else the active one, `null` with none), `accounts` one `{handle, bound, reason}` per `link.accounts` row and nothing else of it, `booted_at` when this kernel took `taji.lock`; the last 2,000 lines of `taji.log`, of `taji.log.1` (the run before, a crash's) and of `ui.log`, each absent when its log is; and `tree/`, the recording `ui/snapshot` writes without `trading.json` or a chart's order and position lines, absent with no Desk. Never a position, balance or order beyond what a log line names, the wire token or the vault. 200 `ReportWritten`; 400 a `kind` outside the two words, blank `words`, a `diagnosis` that is not text or a `desk_id` that is not a Desk's id, 404 `no desk <id>` for one the list does not hold, 413 when the directory would pass 8 MB (removed, nothing trimmed), 500 `io` the filesystem's own words |
//! | `GET /read/playbooks[/<playbook>]` | 200 `Playbooks`, every playbook Taji ships, by id, each a `PlaybookEntry`: its question and its params, each with its default (`<playbook>` that one whole, a `Playbook`: its steps, its card's layout and its prose, `say` what an answer must state and `never` what it must not; 404 `not_found` for none). Answered on the connection thread, off the files built in |
//! | `GET /read/reports`, `GET /read/reports/<id>` | 200 `Reports`, one `ReportEntry` per report under `<state dir>/reports/`, newest first, `sent_at` and `receipt` `null` until `report/send` lands it, `[]` with none; one report is a `ReportRecord`, its `report.json` with the same two fields. An id that is not letters, digits, dots and dashes, starts with a dot, or names no report, is 404 `report`. Answered on the connection thread, off the disk |
//! | `POST /verb/report/send` | `Sending` — the one call that sends a report off the machine: a plain ustar tar of `<state dir>/reports/<id>/`, `report.json` its first entry and `sent.json` never in it, POSTed to the `report_url` setting as `application/x-tar` with `x-taji-version` and `x-taji-install` (the report's own `version` and `install_id`), bounded at 30 s. Before the post, the scan refuses 409 `{error: "holds_secret", reason, file, rule, field}`, never the value: `vault` (a file under `secrets/` or a `*.taji`), `account_record` (a file under `accounts/`), `wire_token` or `agent_token` (this run's `local` or `agent` token anywhere in a file), `secret_field` (a JSON text field of 12 characters or more whose key holds `KEY`, `SECRET`, `TOKEN` or `PASSWORD` in any case, `engine/crates/taji/scripts/secret_scan.sh`'s own pattern and floor) or `account_number` (an `account`, `account_id`, `AccountID`, `account_number` or like field holding five digits in a row, or a number a venue listed this run anywhere in a file: a venue's own number). 200 `Delivered`, `sent.json` `{sent_at, receipt}` written beside the report; 400 a body naming no `id`; 403 `reports_off` under `TAJI_NO_REPORT=1`, before anything is read; 404 `report` (no such report); 409 `{"error": "sent", receipt, sent_at}` for one already sent, nothing posted; 409 `report_url` when the setting names no site, nothing read or posted; 500 `io` the filesystem's words; 502 `send_failed` `{reason, status, path}`: `reason` the site's refusal word (`content_type`, `bad_headers`, `throttled`, `too_large`, `bad_report`, `mismatch`) with its status, or the transport's words with `null`. Every failure keeps the directory. Answered on the connection thread |
//! | `POST /verb/clock/start` | no body; `local` alone — starts a `@ready` test clock (`TAJI_CLOCK=<instant>@ready`, a debug build's), which stands still until then or until a process plugin first spawns: 200 `ClockStarted`, `now` the clock's reading after the start (RFC 3339); a second call answers the same, the clock keeping its first start. 409 `declined` where the clock is not a `@ready` one. Answered on the connection thread |
//! | `POST /verb/ui/open` | `PageOpening`; 200 `PageOpened` — the web UI, for the window's main process or a script on the `local` token to open. The nonce is 32 random bytes hex, lives 60 s, is single use and replaces the last of its kind, so a plain one never kills a keyed one; `gl` forces the page's WebGL2 backend. 501 `no_bundle` where this binary embedded none and `TAJI_UI_DIR` names none. The nonce buys the `page` token, or, where `key` is this run's window key, the by-hand token. Answered on the connection thread: the nonce is the wire's own |
//! | `POST /verb/ui/sheet` | `SheetOpening`; 200 `PageOpened` — the sheet's view in the window. Its nonce is `ui/open`'s but in slots of its own, so minting or spending one leaves a page's pending, and it buys the `sheet` token, or, where `key` is this run's window key, the by-hand sheet token; 501 `no_bundle` as `ui/open`. Answered on the connection thread |
//! | `POST /verb/ui/window` | `WindowStart` (400 `bad_ask` for flags `taji ui` refuses); 200 `WindowStarted` — the kernel starts its own build's window (`<repo>/window` on a debug build, else the package's) with `args`, on an environment it sets (a few of its own variables by name, never its whole one), and writes this run's window key to that process's standard input after `--keyed`: no file, argument or environment variable holds it. With `TAJI_UI_DIR` set it starts the window unkeyed. The window's standard error appends to `<state dir>/window.log`. 500 `no_window_build` with the reason where the build's window is not there. Answered on the connection thread beside `ui/open` |
//! | `GET /app/logo/<category>/<symbol>` | 200 `image/png` and the logo service's `Cache-Control`, whatever `TAJI_UI_DIR` says. The kernel keeps nothing: each ask is fetched from Taji's logo service, `<TAJI_LOGO_URL>/<category>/<SYMBOL>.png` (5 s, no redirects; an empty `TAJI_LOGO_URL` asks nothing), and relayed when it answers a PNG of at most 256 KiB. 404 for a path that leaves `logo/`, a key that is not a lower-case category and a symbol of 1 to 24 of `A-Z0-9.$^-`, and any fetch that fails or is not such a PNG, `no-store` but where the service itself answered 404, which keeps its `Cache-Control`. No token, as the bundle |
//! | `GET /app/`, `GET /app/<path>` | 200 the bundle embedded in this binary — or, where `TAJI_UI_DIR` names one, that directory's and only that one's — `Cache-Control: public, max-age=31536000, immutable` on the embedded bundle's content-hashed `assets/` and `no-store` on everything else (the page, a non-200, and every `TAJI_UI_DIR` file), so a new build shows on the next load; the `Content-Security-Policy` the page runs under, its `script-src` only `http://127.0.0.1:<port>/app/assets/` and `http://localhost:<port>/app/assets/`, on the first door its `frame-src` `'self' http://*.localhost:<port>`, each plugin's own frames host (`offline.html`'s its own inline style alone: the phone's worker replays it), and no token, the page holds no secret; `/app/` is its `index.html`, `/app/sheet/` the sheet's `sheet/index.html`, each document (a path answering an `.html` file) with `Cross-Origin-Opener-Policy: same-origin` and a `Permissions-Policy` granting no camera, geolocation, USB, serial, HID, Bluetooth, MIDI, payment or display capture, and the microphone to the page's own origin alone (`index.html`; the sheet's grants none), answered `X-Frame-Options: DENY` under `/app/sheet` as well, `/app/frame/kit.css` and the frame runtime under `/app/frame/runtime/<API>/` (`boot.js`, `react.js`, `jsx-runtime.js`, `react-dom.js`, `plugin.js`, `chart.js`, `kit.js`, `runtime.css` and their chunks, `<API>` the frame protocol's number) with `Access-Control-Allow-Origin: *` (a framed plugin's opaque origin reads their rules and imports its modules), every other bundle file except `logo/` with `Cross-Origin-Resource-Policy: same-origin`, and the query is the page's own. Where the bundle holds `<file>.br` or `<file>.gz` (written beside each text file at build) and the request's `Accept-Encoding` allows it, `br` first, that copy is the body, with `Content-Encoding` and the file's own `Content-Type`; every bundle answer carries `Vary: Accept-Encoding`. A segment that is `..`, `.`, empty or carries a separator, and any path resolving outside the root, is 404, as is a file neither source holds |
//! | `POST /app/token` | header `x-taji-nonce: <nonce>`, no token; 200 `{"token"}`, the token of the scope that minted the nonce (`ui/open`'s `page`, `ui/sheet`'s `sheet`, or that scope's by-hand token for a keyed nonce), and the nonce is spent, 401 for a dead or reused one. On the phone's door it is a sign-in instead: `{id, credential, app}` (`app` the page runs as a Home Screen app), 200 `{token, rp_id, user_id, accepted, frames}`, a device token and its session's frame key (a step-up keeps both the session and the key); 401 `passkey` for a failed ceremony, 401 `token` for a step-up whose token was signed out, forgotten or lapsed, 404 `unknown` for a credential no paired device holds. The page keeps the token and the key in memory alone, so a reload with no nonce is a dead end by design |
//! | `GET /plugin/<id>/frame` | 200 `text/html`, the document a plugin's window half runs in while its `taji-plugin.toml` declares `[ui]` and its `enabled` is true: Taji's frame sheet `/app/frame/kit.css` and the package's `ui/index.css` where it holds one, each linked `crossorigin`, `<div id="root">` and the package's `ui/index.js`. A package holding a transformed pane's `.pane/plugin.js` (a written version's, which wins beside a `ui/index.js`) gets the module document instead: the frame sheet, `<r>/runtime.css`, `<r>` being `/app/frame/runtime/<API>`, and, where the version holds `.pane/pane.css`, `/plugin/<id>/ui/<nonce>/<N>/pane.css` after them, linked `crossorigin`, an inline import map of `react`, `react/jsx-runtime`, `react-dom`, `@taji/plugin`, `@taji/plugin/chart` and `@taji/plugin/kit` to `<r>/react.js`, `<r>/jsx-runtime.js`, `<r>/react-dom.js`, `<r>/plugin.js`, `<r>/chart.js` and `<r>/kit.js`, `<div id="root" data-module="/plugin/<id>/ui/<nonce>/<N>/plugin.js">` and the module `<r>/boot.js`, which imports that entry; `<nonce>` is 16 hex drawn once per kernel start, `<N>` the version's directory, and its policy is the packed document's, given next, but for `script-src 'sha256-<the map's hash>' <o><r>/ <o>/plugin/<id>/ui/<nonce>/<N>/` and `<o><r>/ <o>/plugin/<id>/ui/<nonce>/<N>/pane.css` in `style-src`, and its links carry no `key`. The packed document carries `Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src <o>/plugin/<id>/ui/index.js; style-src <o>/app/frame/kit.css <o>/plugin/<id>/ui/index.css 'unsafe-inline'; img-src <o>/plugin/<id>/ui/ <o>/plugin/<id>/mark <o>/app/logo/ data: blob:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors <o>`, `<o>` the door's origin (`http://127.0.0.1:<port>` on the first, `https://<host>` on the phone's), so the frame has an opaque origin, no token and no network, and is framed only by the page; `Cache-Control: no-store`; 404 for an id no such plugin holds. No token, as the bundle. On the phone's door it and the two below are answered only under `key`, the 64-hex frame key of a live session (`POST /app/token`'s `frames`), named once and read raw, and are the door's empty 404 otherwise and for a written plugin, whose pane the phone draws as a table; the document's `ui/` links carry a well-formed `key` on either door, and no header does |
//! | `GET /plugin/<id>/ui/<file>` | 200 that package's `ui/index.js`, `ui/index.css`, an icon its `[ui]` declares or the `ui/<name>.js` renderer of one of its `[[ui.layers]]`, `<file>` matched against those by name and never joined from the request, under the frame's policy (a layer renderer's under `GET /plugin/<id>/layer/<name>`'s) and `no-store`, `ui/index.css` with `Access-Control-Allow-Origin: *`; and, under `ui/<nonce>/<N>/<name>.js`, the transformed module `.pane/<name>.js` of the seated version `<N>` under this start's `<nonce>`, and under `ui/<nonce>/<N>/pane.css` its sheet `.pane/pane.css` (its packages' CSS, then the version's `ui/<name>.css` in path order), each name matched against the `.pane/` listing, `text/javascript; charset=utf-8` (the sheet `text/css; charset=utf-8`), `no-store` and `Access-Control-Allow-Origin: *` with no policy; 404 for any other file (`ui/plugin.tsx`, `ui/../taji-plugin.toml`, a `ui/<name>.js` no layer declares, a module's `.js.map`, another nonce or version) and while its plugin is not seated and enabled. No token; `key` on the phone's door |
//! | `GET /plugin/<id>/layer/<name>` | 200 `text/html`, the document a custom chart layer's builder `ui/<name>.js` runs in: `<!doctype html><html lang="en"><head><meta charset="utf-8"></head><body><script src="/plugin/<id>/ui/<name>.js"></script></body></html>`, the script's URL carrying a well-formed `key` where the request did. It carries `Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src <o>/plugin/<id>/ui/<name>.js; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors <o>`, `<o>` the door's origin, so the builder has an opaque origin, no token, no network and only that script, and is framed only by the page; `Cache-Control: no-store`. 404 unless `ui/<name>.js` is the `renderer` of one of the `[[ui.layers]]` of a plugin that is seated and enabled. No token; `key` on the phone's door |
//! | `GET /plugin/<id>/shader/<word>` | 200 `application/json`, `ShaderModule`: the module the window compiles for layer `<id>.<word>` (its `wrapper`, the whole `module`, and its `row` fields and `style` uniforms), read from the package's `shader` file and validated again on this request; 422, its sentence in `text/plain`, where the file no longer passes (a dev plugin edited on disk); 404 for a layer with no `shader`, an unknown layer, and a plugin that is not seated and enabled. `Cache-Control: no-store`. No token; `key` on the phone's door |
//! | `GET /plugin/<id>/mark` | 200 the image (`ui/<name>.svg` or `.png`) its `taji-plugin.toml` declares as `mark`, of any seated plugin, enabled or not, or one shipped with this build turned off and out of the registry, with its type, `Cache-Control: no-store` and `Content-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'`; 404 for an id with none. No token; `key` on the phone's door, which answers a written plugin's 404 |
//! | `GET /plugin/<id>/shot/<n>` | 200 `image/png`, the `<n>`th file (`ui/<name>.png`, from 0) its `taji-plugin.toml` declares in `[details]` `shots`, of any seated plugin with a package directory, enabled or not, read off the package at each ask, with `Cache-Control: no-store` and `Content-Security-Policy: sandbox; default-src 'none'`; 404 for an id with none, an `<n>` past its list or not digits, a file its package lacks or one over 1 MiB, and for a plugin compiled into this build. No token; on the phone's door a token and `key` |
//! | `GET /read/ui/clients` | 200 `Clients`, how many pages bought the `page` token through `/app/token` (a sheet counts none): how a script knows a window loaded. Answered on the connection thread beside `ui/open` |
//! | `GET /read/ui/capture[?of=window][&pane=<id>][&as=text]` | 200 `image/png`, what the window shows, its long edge at most 1568 px: the focused pane, `pane` that pane, `of=window` the whole page. With the window closed, a never-shown page answers: it draws `pane` (or the focused pane) alone at 390 px wide, and `of=window` is 409 `no_window`. The kernel frames `changed ui/capture` with `record` `{id, of, pane, as}` (`of` `pane` or `window`, `pane` `null` for the focused one, `as` `png` or `text`), no `seq`, to each page's `/ws/live`, a `hidden` one included, and holds the request until a page posts `ui/captured`. 409 `no_window` with no page's `/ws/live` open (at once, nothing framed) or when every page that heard it answers it (outside Taji's window), 404 `no_pane` for a pane the window does not show, 504 `capture` after 5 s with no post; 400 `bad_ask` for another word. `as=text` instead answers 200 `application/json` `{text, labels, truncated, drawn_by}` (`drawn_by` `{plugin, source}` for a framed pane, else `null`) from the page's `rendered`; `of=window` with it is 400 `bad_ask`. `local`, `agent` and `page`; answered on the connection thread |
//! | `POST /verb/ui/captured` | `Captured` — the page's answer to `changed ui/capture`, which the held `GET /read/ui/capture` answers with: exactly one of `png`, `rendered` and `error`; 204, the id dropped. 400 `bad_ask` for two of them or a `rendered.text` over 64 KiB. 404 `no_capture` for an id no capture holds (answered, timed out or never minted), 400 `bad_ask` for another body. Answered on the connection thread |
//! | `POST /verb/ui/pane_fault` | `PaneFault` — a fault Taji's window caught in a written plugin's pane, posted by its frame's host: kept in the plugin's health as a `throw` of its `window` row, `message` cut to 200 characters, placed at its source by the stack's first frame in the seated version's modules, unplaced with none, dropped when that frame names a version not seated; 204, framed `changed plugins/<id>/health` when kept. 404 `not_found` for an id no written plugin holds, 400 `bad_ask` for another body. `local` and `page`; on the phone's door 403 `hand`, since the phone frames no written pane |
//! | `GET /ws/live` | the change feed, a WebSocket (`Upgrade: websocket`): 403 `origin` before any 101 for an `Origin` but none, `http://127.0.0.1:<port>` or `http://localhost:<port>`; 400 `upgrade` without `Sec-WebSocket-Key` or with bytes sent before the 101. No `x-taji-token` header: the first message, within 5 s, is text, an `Auth` holding one of this run's tokens, else close 4401 `unauthorized`; one that holds it beside a member `Auth` lacks, or an `api` other than this wire's, closes 4400 naming it; a client message over 64 KiB, on any socket, closes 4400. Every kernel frame is binary, a u32 LE header length, the header's JSON, then Arrow IPC bytes if any. A `hidden` auth's socket hears a page's `CaptureAsk`s but is no window, so a parked approval's `window` and `ui/window`'s `open` stay `false` with only it open. `Hello` comes first, its `seq` past any a previous run reached (`/ws/market` and `/ws/agent` number each of their own frames from `hello` `seq` 0 and ignore `since`), with `resync` where the auth's `since` is older than the 4,096 changes the kernel keeps or a previous run's (under the boot's or above `seq`). Then, at most once per 16 ms, the changes since the last as an `Envelope`; `failed` (`Failure`) and a link ceremony's verdict (`Linked`, or a `Failure` naming `record`) are their own frames, never merged, in the order they came, the envelope of the changes before each sent ahead of it, a path changed again later going only at its newest place; `Lagged` when the change source outran the socket. `RateLimitsChanged` holds `GET /read/link/rate_limits`'s rows; `Beat` is sent every 10 s, no `seq`, so a client hearing nothing for 25 s may count the socket dead; neither changes a node, so neither carries a `seq`. Any other frame's `seq` is the newest change it covers: it rises on each socket and skips (a merge, a lag), and every change after `hello`'s `seq` is covered by one frame. Paths `desk/<id>/…` under a Desk, `trading/<acct>/…` under the trading node, and `ui/active`, `ui/display_tz`, `ui/stage`, `ui/cursor`, `ui/point`, `ui/takeaway`, `ui/sources`, `ui/settings`, `link` above them, `data/hub` with `data/liveness` when an upstream opens, closes or changes status (never on a bar), and `get/<product>` when a joined read's background candidate landed or a plugin serving it was seated or unseated; an applied layout verb frames `changed desk/<id>/layout`; a pane's rows, live ticks and indicator values are not on this socket, they are `/ws/market`'s. The kernel keeps paths, not frames: a `failed` framed while a client was away is never heard again. The client sends nothing after its auth: any message closes 4400. A frame the client leaves unread for 30 s closes 4409 `overflow` |
//! | `GET /ws/market` | market data on a WebSocket: upgraded, refused, authed and framed as `/ws/live`, but it also takes `x-taji-token` on the upgrade, as an HTTP route does (wrong is 401 before any 101, right needs no auth message). The client sends text `{"type":"stream","id":<its own>,"product":"bars","symbols":[…],"timeframe","adjustment"?,"session","provider"?,"from"?,"style"?,"box"?,"reversal"?,"lines"?,"one_step_back"?}` (one subscription per item under the `id`, each `kind:text` as a read's, an item named twice once, `parent:` and `class` 400; `adjustment` one of `get/bars`' four (`raw`, `split`, `split-spinoff`, `split-dividend-spinoff`), absent the provider's own basis, a provider without the basis asked answering `status` `provider: "failed"` with the hub's words as `error`; `session` `regular`\|`extended`\|`24h`\|`pre`\|`post`, required of an equity (on D, W and M bars `regular` alone); a future's `regular`\|`extended`, absent `extended`; an option's intraday `extended` (07:30 to 16:15 ET, an index option's 09:30 to 17:00), absent `regular`; else ignored, absent on an equity's bars 400 `bad_ask`, an equity's `24h` minutes upstream on a live provider before a delayed one and, from 20:00 to 04:00 ET, only on one whose live runs through the night (`data/freshness` `hours`), moving at those edges; `provider` a pin as `get`'s, an unlinked one 422 `not_linked`, every read and the live upstream on it alone, never falling through to another; `from` reaches the first load back to that UTC second; a refusal an `error` frame `{"type":"error","seq","id","status","error":<a `ReadError` body>}`, as every refusal on this socket), `{"type":"stream","id","product":"quotes"\|"depth"\|"trades"\|"option_flow"\|"status"\|"imbalance"\|"statistics"\|"chains"\|<a plugin's product, `<id>.<name>`>,"symbols":[…],"provider"?,"session"?,"ticks"?,"levels"?,"expiry"?,"right"?,"strike_min"?,"strike_max"?}` (a depth stream's `ticks` and `levels` as `get/depth`'s, each frame folded, any other product's 400 `bad_ask`; a `chains` stream's `expiry`, `right`, `strike_min` and `strike_max` as the live `get/chains`' (`hold=`), its frames on `chains_schema`, any other tick product's 400 `bad_ask`; a `statistics` stream's live rows are the provider's, a day figure's `ts_ref` its session's UTC midnight, a `close` stated only once final, an `expiry_iv`'s `ts_ref` its expiration's; a plugin's product's own words beside them, its frames on its `GET /read/plugins` columns, as `status`' are framed, a written plugin's the `agent` token's `error` frame 403 `scope` naming `GET /get/<id>.<name>`, where its read is marked; each item `kind:text` as a read's, once; `class` 400; `provider` a pin as `get`'s, an unlinked one 422 `not_linked`; `session`, a bars stream's word, required of an equity's `quotes`, `trades` and `depth` (absent 400 `bad_ask`) and else ignored, keeps on `quotes` and `trades` the ticks whose event time (else arrival) is in it on the NYSE calendar, `24h` every session's), `{"type":"stream","id","product":"positions","accounts":[…]}` (each account once; none 400 `bad_ask`, one not bound 404 `not_listed`), `{"type":"unsubscribe","id"}`, and `{"type":"get","id","product":<any `GET /get/<product>` product>,"query":<that product's query string, cursor=<id> included>,"reads"?:[<product>…]}` (a written plugin's product, under a sum too, the `agent` token's 403 `scope`, as its `stream`; `reads`, which the window sets on a framed pane's, is what that pane was granted: a read of another product, or one with `refresh`, under a sum too, 403 `scope`). A subscription is the chart's own pipeline on the (symbol, timeframe, adjustment, session, pin), charted by a pane or not, identical keys sharing one load: per subscription, Arrow `taji_brokerage::read::bars_stream_schema` (`get/bars`' `bars_schema`, then `closed Boolean`; `provider` per row, `vwap` null, `timeframe` and `adjustment` in the schema metadata as `get/bars` writes them), first `{"type":"rows","seq","id","history":true}` its history in frames of at most 4,096 rows, oldest first, every row closed but a tail whose bucket still runs (again for the reach before it, older rows, and for a gap once filled, its rows; neither is final, so a client merges by bucket; a load's first frame, whether its first or one afresh (a relink, a reload, a joiner's greet), adds `"load":true`, and replaces whatever rows the client held), then `{"type":"rows","seq","id","history":false}` its live bars, a later row for a bucket replacing one not yet sent, none dropped, and `{"type":"status","seq","id","symbol","provider","liveness","delay_s","last_tick_utc","session","adjusted","prev_close","gaps"?,"segments"?,"older"?,"older_error"?,"partial"?,"error","code","draws","providers","down","pin"}` whenever one of them changes: `provider` the provider of the newest bars (the history load's — read where the class streams unless a `link/prefer` list of bars or the class names a source — until a live upstream delivers, then that upstream's), `delay_s` how many seconds late a `delayed` feed's bars arrive (the `lag_s` `data/freshness` reports, the key-and-secret venue off `atp` 900; `null` unless `delayed`), `session` the session word its bars cover, the subscription's (its history, seed and live fold each keep only that session's minutes, an hour or more counting from that session's open; a future's intraday bar its view, a coin and a daily bar `regular`), `adjusted` `true` off a venue fetch, `null` off the store, which does not say; both `null` until a load stamps them; `prev_close` the close of the trading day before the newest bar's (an equity's, option's or index's New York date, in the `24h` view its day from 20:00 ET; a future's Globex trade date; a coin's UTC date; a pair's UTC date, Friday's from Friday's 17:00 ET to Sunday's, its day before the UTC weekday before): that day's daily bar's close exactly as the vendor serves it (`taji_trading::quotes::close_before`, as `get/quotes`' `prev_close` where its provider states none), a decimal string, read again once a bar opens the next trading day and said before that bar, `null` on D, W and M bars and where none is served (an agent's `get/bars` carries none: the session's is `get/quotes`' `prev_close`); `gaps` `[[from_utc, to_utc]]` the spans inside the history no source vouches for, each asked to fill once per stream span and once its provider holds it, absent when none; `segments` `[{provider, from_utc, to_utc}]` which provider answers each stretch of a composed history (as `get/bars`' `segments`), absent when one series answers; `draws` `[{provider, login, limit}]` the rate limits the series spends, each scope serving bars of every login of each provider that answered it (history, `segments` or live), named as `link/rate_limits` names them; `providers` `[{provider, serves, tier, basis, reason?}]` every provider reading the class's bars, those serving the item, timeframe and adjustment first in the hub's order, then the rest with `serves: false` and `reason` the hub's word (`not_linked`, `vault_locked`, the basis it lacks, `delayed`, `not_served`), `tier` its plan's access to the class's bars (`realtime`\|`delayed`\|`history`\|`refused`\|`unknown`), `basis` the adjustment it answers on; `down` `[{provider, reason, reopen}]` each linked provider reading the class's bars whose feed is down, or whose option is down where the class's bars are among the option's products, `reason` its words, `reopen` whether `POST /verb/link/data/reopen` `{provider}` starts it again; `pin` the ask's `provider`, else `null`; `older` `"none"` once a read before the first row found nothing (the sources hold no older bars; a client stops asking), `"refused"` with the hub's words as `older_error` when one was refused; absent while older bars may exist, cleared by a load afresh or older rows; `partial` `true` while a daily equity bar's forming day carries no vendor day bar (its volume the sum of the regular-session minutes Taji streams), absent otherwise; `error` a refused load's reason and `code` its `ReadError` tag (`not_served` no linked source serves it, `not_listed` the vendor lists no such symbol, `fetch_first` the store lacks a span), `null` while none. A spread, a symbol spelled as its 2-4 option legs in the `spread:` grammar (`buy:1:<OCC>,sell:1:<OCC>`): its rows are the net of its legs' closes, bar for bar (`o = h = l = c` = Σ ±ratio × close, buy +, sell −, `v` 0), only at a `t` every leg has; live, the `spread:` quotes stream's newest net mid at each minute's end. A styled `stream` (`style` and its words as `get/bars` takes them, each a string, number or boolean) carries that read's rows, one fold a subscription: `{"type":"rows","seq","id","history":true}` the whole series (the first load, every older reach, a closed bar at or before the last closed one) in frames of at most 4,096 rows, oldest first, the first (rows from `n` 0) in place of the client's rows and each next appended (`heikin`'s merged by bucket, as time bars), and `{"type":"rows","seq","id","from":<n>}` the rows from `n` for an in-order live bar, closed or forming, which the client truncates at `n` then appends (no rows: truncate only, a vanished projection); `heikin` in `bars_stream_schema`, the others in `get/bars`' styled schema; past 50,000 rows an `error` frame 422 `too_many_rows` and the subscription ends. A tick stream attaches to the hub's one upstream per symbol, as a `hold=` read: `{"type":"rows","seq","id","history":false,"scope"?}` one Arrow batch on that product's `get` schema, every symbol's frames since the last drain (a `depth` symbol's newest book alone, a `quotes` symbol's newest row, as a `hold=` read's; `scope` a `depth` batch's `{levels, venues}`, `get/depth`'s `scope` metadata, where every symbol in it states one and they agree), and per symbol a `status` when it opens, its provider changes (`provider`, `liveness` `live`, else `delayed` with `delay_s`) or its `prev_close` moves (the symbol's `get/quotes` `prev_close`, on every status: a `quotes` row's own, else read beside the ticks, never holding one back, at the open and again once its day turns; `null` until read and where none is served), when its upstream lapses or its source is shut for its hours (`liveness: "disconnected"`, the lapse or the hours as `error`; a shut symbol `live` again on its next row) or when it is refused (`provider: "failed"`, `error` and `code`), each carrying `down` as a bars status's while a linked provider streaming the product is down, or one's option whose products hold the class's product, else absent; a stream is best effort and latest first, an upstream keeping its newest 128 rows, so a consumer further behind resumes at the oldest kept row and is never told; the whole ask refused (a product no linked source streams `not_served`) is an `error` frame. A `spread:` symbol's `quotes` row is its legs' net, on the first linked provider in routing order that streams every leg, legs never mixing providers: class `option`, `bid`/`ask` the net's (sizes the refresh-token venue's alone), `last` and `last_ts` null (no vendor prints a complex order), the day figures null; streamed as one instrument where its provider does (the refresh-token venue's `stream/options/quotes`, its option-quote streams not full), `book_ts` then null, else composed of each leg's own upstream (shared with any reader of the leg), `book_ts` the oldest leg's; a leg with no bid counts 0.00, as that venue's own net does; a leg lapsed, with no ask or crossed is its `disconnected` with `error` `<leg>: <why>`, no row until every leg is priced again (a lapse ends the stream); its statuses add `native`, whether streamed as one instrument; a leg no linked provider streams is `not_served` naming it. A `positions` stream is the account node's own figures, pushed: `{"type":"rows","seq","id","view":"positions","rows":[{id, body}]}` with no Arrow, first every row, then only the rows a mark or an account change touched, the latest per row id, a `body` `null` a row closed; a row `<account>/<symbol>` is `{account, symbol, item, net, basis, mark, unrealized, day_pnl, pct, ticks, pnl_per_point, tick, as_of, liveness, unconfirmed}` as `…/account`'s `positions` row, the totals `<account>/*` `{unrealized, day}`, `unrealized` the rows' own summed (since entry) and `day` its `day`. An `indicators` stream, `{"type":"stream","id","product":"indicators","chart":"desk/<id>/chart[/<pane>]"}`, is the chart's bound indicators' values in `get/indicators`' schema (the `agent` token's is an `error` frame 403 `scope` naming `GET /get/indicators`, where its read is marked), one binding a frame, `{"type":"rows","seq","id","binding":<its object id>}`: on subscribe every binding's full slice in frames of at most 4,096 rows, oldest first; after that each changed binding's rows from the first that changed, one row on a tick, a binding's changes inside one drain merged from the earliest. A frame's rows replace every row held for its binding at or after its first `start_dt`. `{"type":"dropped","seq","id","binding"}` is a binding gone, and comes before a binding resent whole, so none of its older rows stay: every binding when the pane's bindings or their looks change (a bind or params, a style edit among them), and one whose changed rows start at its first (a reload, none). A chart off the active Desk frames nothing, and every binding whole once its Desk is active again; no `chart` is 400 `bad_ask`, and a chart no Desk has, or one that stops naming a pane, an `error` frame 404 `not_listed` that ends the stream. A `quotes` row's day figures (`taji_trading::quotes`), a live read's and a stream's alike: `prev_close`, `change` and `change_pct` as its provider states them for the regular session, a stream's row that states none on the `prev_close` its provider stated last that session, a `prev_close` with no `change` beside it only on the session's own date (New York's, a coin's UTC) and until it closes, from where it may be that session's own close, else Taji's, each of Taji's and every `session_*` figure named in `computed`: `prev_close` the close of the trading day before this one's daily bar exactly as the vendor serves it (an equity's, option's or index's session before, a future's previous trade date, a coin's previous UTC date), `null` while that bar is not served, read again 15 min on; `session_close` the session's regular close once it ended; `change` `session_close`, else `last`, less `prev_close`; `session_change` `last` less `session_close` where `last` traded after that close (an equity's alone: an index has one session), `null` where nothing traded past it; each `*_pct` over its base × 100 at 4 dp, `null` at a base ≤ 0; `market_session` `pre`\|`regular`\|`post`\|`overnight`\|`closed` (an equity `overnight` from 20:00 to 04:00 ET on the night before a session day, its chart's word, a weekend's and a holiday eve's `closed`; an index `regular` in its one session, 09:30 to 16:10 ET, to the equities' close on an early-close day, else `closed`; an option `regular` in its root's session (to 16:15 ET, 13:15 on an early-close day, on an index or ETF root but an expiring PM index series' last day, else to the equities' close), else `closed`, never `pre`, `post` or `overnight`; a future `regular` inside its trade date's hours, the daily break `closed`; a coin always `regular`); `next_session` and `next_at` the next word and its instant (a coin's `regular` at the next 00:00 UTC, where its day and `prev_close` roll). An equity's session turns at its regular open, so before it `change` is the last session's. A stream's row comes on each book or print of its symbol, the closes read again on the first past `next_at`. Frames drain at most once per 16 ms, a burst inside one window one frame. A `get` answers `{"type":"rows","seq","id","cursor"}` with the read's Arrow page, `cursor` its metadata's or `null`, `{"type":"json","seq","id","body"}` with the parsed body of a product that answers JSON, or `{"type":"error","seq","id","status","error"}` with the read's refusal. Another `product` than one of `GET /get/<product>`'s, an unread timeframe, adjustment or session, or no `symbols`, is `{"type":"error","seq","id","status":400,"error"}`. A row the Arrow cannot carry exactly (a price or volume past `Decimal128(38,10)`, a negative volume) is not sent: `status` `provider: "failed"` with the reason as `error`, and later rows stream. A subscription whose pipeline died is `status` `provider: "failed"`, `liveness: "disconnected"` and its `error`, never left standing on `live`. On a `TAJI_SNAPSHOT` boot a pair the recording holds streams the recording, its rows as history then `provider: "store"`, `liveness: "not_connected"` and nothing live, and a bars `get` of one symbol it holds reads the recording as `get/bars` words it (`at`, a `limit` tail), a word it cannot honour (another basis, `session`, `provider`, `refresh`, a span over `limit`) a 400 naming it. A frame unread for 30 s closes 4409 `overflow`; a closed socket ends its subscriptions |
//! | `GET /read/agent` | 200 `AgentSetup`. The platform list is read at boot, after each verb below and on `detect`, and held between: a read never spawns. A chat a flow's hand-off holds is that flow's `hand`, so this read and `GET /read/flows` agree. Framed `changed agent` when a chat's turn starts or ends, a card or question arrives or leaves, the chat closes, or a tool call moves its `last` |
//! | `POST /verb/agent/detect` | no body; 200 `AgentRegistration`, the list read again, and `changed agent`; 501 `no_register` and 502 `register` as for `connect`. The `agent` token's call parks for the user's approval (any verb, below) |
//! | `POST /verb/agent/connect` | `PlatformPick` — Connections' Connect posts it for one platform, the install gates for every one, and an MCP `commit` can: `taji-register mcp <bridge>` registers the bridge as `taji` (with `TAJI_WIRE` when this kernel took one), then `taji-register skills <taji home>/skills/taji` copies the skill, each with `--agent <id>` per id named, or for every platform found when `platforms` is absent. 200 `AgentRegistration` and `changed agent`; 400 `bad_ask` for `platforms` anything but a non-empty array of ids; 409 `move_first` (`reason`: drag Taji to Applications, then open it from there) when this binary, on macOS, runs from a translocated copy (`/private/var/folders/…/AppTranslocation/…`) or a read-only disk image; 501 `no_register`; 502 `register` when `taji-register` exits non-zero, `reason` every line it printed, and `changed agent` all the same. Answered on the connection thread: each child runs for a second or two. The `agent` token's call parks for the user's approval (any verb, below) |
//! | `POST /verb/agent/disconnect` | `PlatformPick` — `taji-register remove`: the `taji` entry and the skill's copy out of every platform found, or those named; the answers of `connect` but `move_first`. The `agent` token's call parks for the user's approval (any verb, below) |
//! | `GET /read/agent/adapters` | 200 `AgentOffers`, each with its `sign_in` in the browser (Codex's) once a start was refused for want of one. Every `agent` route is answered on the connection thread |
//! | `GET /read/agent/chats/<desk>` | 200 `ChatSessions` — the desk's chats the kernel keeps in `<state dir>/agent-panel.json`, each running agent's own sessions of the desk's cwd (ACP's `session/list`) merged in first, pinned rows first in their rank order, then newest first; `pinned`; a chat passed here from another desk is listed here alone: `title` the one `agent/rename` gave, else the agent's as last listed, `at` its last update as last listed, else when the kernel opened it, a new chat once first asked, and only then listed (RFC 3339); listed with no agent running, a chat the agent no longer lists kept until deleted; none for a Desk deleted this run, whatever its cwd lists; 400 `bad_desk` for an id that is no plain name |
//! | `GET /read/agent/clients/<desk>` | 200 `ClientSessions` — the outside MCP client sessions that acted on the desk, off the `acted` rows of `GET /read/events` that carry `client` and this `desk` (in memory, the last 500 events; none after a relaunch): sessions newest `last_at_utc` first, the client's fields from its newest act, `acts` newest first, each `seq` its event's, `undo` the event's while it is still the desk's newest `desk/<desk>/undo` frame, else `null`; any id answers, one with no acts `[]`. Framed `changed agent/clients/<desk>` on each such act |
//! | `GET /read/agent/search?q=` | 200 `ChatMatches` — the kept chats whose prompts or replies (kept as `<state dir>/agent-text/<session>.txt`, written at each turn end and each load's replay, deleted with the chat or its desk) contain `q`, ASCII case-insensitive, newest first, at most 50, each `snippet` around the first match; `q` under 2 characters `[]`; 400 `q` absent. Not the `agent` token's (403 `scope`): a transcript may hold a key the user pasted |
//! | `GET /read/agent/requests` | 200 `AgentRequests` — what each request to a chat's agent changed, one row a request that changed something, oldest first: the last 20, in memory (none after a relaunch). Its acts are the `POST`s its chat's bridge sent while it was the chat's last, a call landing after its turn ended included; an outside MCP client's name no request. `changed` holds what `POST /verb/agent/undo` can take back (drawings, indicators, a pane's or an answer's props, a chart's symbol and interval, a pane added), each compared with the desk as it stands when asked; `stays` names the rest (an alert, a watchlist row, a layout move, an order, one waiting for approval "Asked for"). Answers every token. Framed `changed agent/requests` whenever a row would differ, by whoever's hand |
//! | `GET /read/agent/wakes` | 200 `WakeLog` — the turns Taji started of the user's agent on an event they opted in to (a fire of a watch with `notify.agent`; a fault of a plugin, or a Kernel hold of a strategy, `taji.agent.wakes` names), and those it did not start, newest first, the newest 100 kept in `<state dir>/agent-wakes.json`. Each is a new chat of its desk, never the desk's current one; one per subject while it runs or within 300 s of its last, 3 a day per fault or strategy, 6 an hour in all; more fold into the subject's newest row (`folded`), or are a `skipped` row with `why`. Answers every token. Framed `changed agent/wakes` at each change |
//! | `POST /verb/agent/wakes/read` | `WakesRead` — the rows `ids` names marked read, every row with no `ids`; 200 `Changed`, framed `changed agent/wakes`; 404 `wake` for an id no row has, nothing marked |
//! | `POST /verb/agent/start` | `ChatOpening` — the user's own agent with the kernel as its ACP client: its pinned ACP program under `npx -y` (Antigravity's own `agy acp`, Grok's own `grok agent stdio`) in its own process group on an allowlisted environment, spawned only when none of that agent's runs (Claude Code's is also started, initialized alone with no chat, when the run's first window page loads or a phone signs in with no agent running), as one agent process holds every chat as a session; the desk's current chat (kept in `<state dir>/agent-panel.json`), or `session`, one the agent lists for `desk`, or, given `new`, a new one. A chat the agent holds answers at once with no request, keeping its own options, every other chat running on, and one no desk shows that runs no turn and waits on no card is closed (ACP's `session/close`) and its frames dropped; else ACP's `session/resume` when the kernel still holds its frames (after a `stop`), which replays nothing, else `session/load`, whose replayed history is framed as the chat's first `update`s; `session/new` for `new`, a desk with no current chat, or one never asked, no longer listed or that the agent cannot resume; each with Taji's MCP server, on the desk's own cwd under the user's data dir's real path (`taji-agent`, so its "always" rules last; Codex lists a thread by its resolved cwd alone); Claude Code with none of the user's permissions, hooks, MCP servers, plugins or skills, only Taji's `taji` skill and Claude Code's project-local settings file in the desk cwd (where its "always" rules land), and Claude Code's full built-in tool preset (the agent still reads the user's Claude Code settings file for its effort, `apiKeyHelper` and default mode, which it then leaves, and its model until one is picked); Codex on `<state dir>/codex` as its `CODEX_HOME`, holding links to the user's `auth.json` and Taji's `taji` skill (so none of their `config.toml`, MCP servers, hooks, plugins or sessions), none of their skills, and its default features, shell included, in its own sandbox; Antigravity on `<state dir>/antigravity` as its `--gemini-dir`, empty (none of the user's `~/.gemini`: settings, rules, MCP servers, skills, plugins, conversations), its sign-in the CLI's own; Grok on `<state dir>/grok` as its `HOME`, holding links to the user's `.grok/auth.json` and Taji's `taji` skill under `.grok/skills` (so none of their Grok, Claude Code or Cursor setup at the session's start: skills, plugins, MCP servers, hooks, permissions, instructions; a skill beside a path it later touches still loads), its `always-approve` command never served; `config` `{<id>: <value>}`, the user's picks among the session's `configOptions`, each set by ACP's `session/set_config_option` and confirmed from the answer's `currentValue`: `mode` first, for an agent that has modes (the agent's auto when absent: its own classifier decides every call, Claude Code's `auto`, Codex's `agent`; a requested auto the agent clamps confirmed as its clamped mode, Claude Code's `acceptEdits`), a bypass or full-access mode never; then the rest in the session's own order (a model before its effort), one the session does not offer or take left at the agent's own with a `note` frame saying so. 200 `ChatStarted` once the agent holds one, `config` its options as `/ws/agent`'s `config` serves them, `edit` why `agent/edit` is refused on this agent (it cannot fork, or is not the version Taji pins) else `null`, `images` whether it takes images (its `initialize`'s `promptCapabilities.image`) (a first launch downloads the agent's ACP program, up to 5 min); 400 `bad_ask` for an `agent` not listed or a `desk` that is no desk's id, `config` for one naming a bypass or full-access mode; 404 `chat` for a `session` the agent does not list for `desk` or another desk files, and "the chat was deleted" when it was deleted while it opened, the chat closed; 404 `desk` "the desk was deleted" when the desk was deleted while the chat opened, the chat closed; 409 `starting` while another start runs, `stopped` when `stop` came first, and `node`; 401 `login`, the vendor's sign-in opened in a terminal window (macOS's Terminal; Linux's first of `x-terminal-emulator`, `gnome-terminal`, `konsole`, `xterm`), or the reason saying none opened and the command to run in one, or, for an agent whose sign-in opens in the browser, none opened and its `agent/adapters` row's `sign_in` `asked`, for `agent/sign_in`; 502 `agent` or `mode` (`mode` when the mode is not confirmed); 504 `start_timeout`; 500 `spawn` when its process does not start; 409 `node` where the agent would not start, 409 `stopped` when `stop` came first |
//! | `POST /verb/agent/prompt` | `ChatQuestion` — each mention sent as an embedded text `resource` (ACP's), a text's `</context` escaped `<\/context`; each image as an ACP `image` block; the prompt the text (none when blank, which only images may leave it), the images, then the mentions. With no turn running, a turn (framed `prompt` `{text, mentions, images, request}`, `mentions` `[{uri, name}]`, `request` the id minted for the turn, a UUID, which the `acted` rows of its acts carry, then its frames and its end on `/ws/agent`), `when` ignored: 200 `Prompted`. With one running, `when` `now` (the default) is ACP's `_session/steering` of the same blocks (Antigravity's a second `session/prompt`, which is how its question tool takes the answer), which the agent takes into the running turn, framed `prompt` with `steer` `true`: 200 `Prompted` with `steer`; refused by the agent, or the turn ended before it landed, it is queued as `next` is; `next` is queued: the chat's queue, framed `queue` on every change, sends its first as the chat's next turn when the running one ends (`done`), but not after a cancelled one, which keeps the queue; eight at most: 200 `Prompted` with `queued` and `id`. 404 `session` for a chat not open on the running agent, 400 `bad_ask` for a blank `text` with no `images` or a mention whose `uri` names no path or whose `name` is empty, `images` for an image's `data` not base64 or any image to an agent that takes none, 409 `queue` past eight, `editing` while `agent/edit` forks the chat, 413 `mention` for a mention's `text` over 32 KiB, more than five, or over 64 KiB together, `image` for an image over a cap, 410 when the agent has quit; 400 `images` for an image whose data is not base64, 413 `image` for one too large, 410 `agent_quit` once the agent has quit |
//! | `POST /verb/agent/unqueue` | `QueuedMessage` — the queued message `id` removed, framed `queue`; 200 `Unqueued`, 404 `session` or `queued` |
//! | `POST /verb/agent/undo` | `TakingBack` — a request's changes that still stand as it left them put back, newest first, each by the edit a hand makes, so `chart/undo` afterwards steps through them; with `redo`, those an undo took back put again: a pane under its own id, in its old place while the layout is as the undo left it, else where `add_pane` puts one. A chart turns alone, whatever is linked or synced with it, and gets its `box` and `legs` back; a draft's view closed is dismissed, with no redo. A change that moved since is left as it is; an edit of a `taji.view` is the parts it wrote, so another part changed since stays and stops nothing, as does a control or a table's sort the user set. One only the active Desk can make (a pane opened or closed, a chart's symbol or interval) waits for its Desk. 200 `Request`, the row as it now stands; 404 `not_found` for one no longer kept; 409 `changed` with nothing left to take back or put again, 409 `not_active` when what is left is all on Desks not shown, nothing changed on either. Not the `agent` token's (403 `scope`): an agent does not take back its own request |
//! | `POST /verb/agent/{cancel,stop}` | `Cancellation` / no body — ACP's `session/cancel` with every open card answered `cancelled` and the queue emptied (framed empty; the removed messages are `ChatCancelled.queued`), or with `task`, one of the chat's subagents' sessions, `session/cancel` of that subagent alone (404 `task` for any other) / with a turn running in any chat, one waiting on a card too, nothing (`stopped` `false`), else every chat framed `closed` (its queue emptied first), and a start still waiting, and the agent's process group killed (as on the kernel's exit), the kernel keeping each chat's frames for its next start; 200 `ChatCancelled` / `AgentStopped`, 404 `session` for a chat not open on the running agent, 410 when the agent has quit |
//! | `POST /verb/agent/edit` | `QuestionEdit` — refused unless the agent is the version Taji pins (another may fork a chat whole); question `at` (0-based, as `/ws/agent`'s `prompt`s and replayed `user_message_chunk` runs count them) asked again as `text`, the chat going on from before it: `at` 0 a new chat on the desk; else ACP's `session/fork` of the chat through the last answer before that question (the `messageId` its `agent_message_chunk`s carry, the agent's `_meta.jetbrains.air.fork` cut), set to the original's options as `start` sets them, held with the frames kept up to there (no replay); the original taking no prompt until then (409 `editing`); either becomes the desk's current chat, the original kept in `agent/chats` and closed as any chat no desk shows, and `text` (with `mentions`, as `prompt` takes them) its first turn, a refusal of which is framed `error` on the new chat and answered with `session` beside it; the turns dropped having made acts (`chat.acted`), one `note` frame names them, which ran and are not undone, and leads `text` to the agent. 200 `ChatOpened`; 400 `text` or `mentions`, or `at` for no such question or one whose question before has no answer; 404 `session`, `desk` "the desk was deleted" when the desk was deleted while the fork opened, the fork closed; 409 `busy` or `starting`; 410; 413 as `prompt`; 502 `agent` for an agent not pinned or a failed fork, saying so, `mode` when the fork's mode is not confirmed (the fork deleted, ACP's `session/delete`) |
//! | `POST /verb/agent/config` | `OptionPick` — one of the chat's options set to `value` by ACP's `session/set_config_option` and confirmed from the answer's `currentValue`, a requested auto the agent clamps confirmed as its clamped mode; no request when the option holds `value` already; taken while a turn runs or a card waits (both agents apply it from their next step), one set per chat at a time; framed `config` when the options move. 200 `ChatConfigured`; 400 `bad_config` for an id the chat does not offer, a value its options do not hold, a non-boolean for a boolean option, or a bypass or full-access mode; 404 `session`; 410; 502 `config` when the agent refuses or answers another value, `mode` when a mode is not confirmed or the agent is left in a bypass or full-access mode, ending the chat (framed `error` and `closed`) |
//! | `POST /verb/agent/answer` | `CardAnswer` — a card's pick, `option` an `optionId` the card offered, an `allow_always` the agent's own to keep (Claude Code's rule in its project-local settings file in the desk cwd, Codex's under its `CODEX_HOME`); 200 `ChatAnswered`, a `CardPicked` for a card; 404 `session` or `request`, 400 `option`. An order's card ends as an approval does (its `acts.ends`, `{at, missed}`): an allow from `at` on sends nothing, 409 `state` `missed` (`Regular hours ended before this was allowed; nothing was sent`), the agent told no. A `question`'s answer takes `action` and `content` instead of `option`: it reaches the agent as `{action, content?}` and 200 answers a `QuestionAnswered`; 400 `action` or `content`; 410 `agent_quit` once the agent has quit, 400 `images` as `prompt` |
//! | `POST /verb/agent/{rename,delete}` | `ChatTitle` / `DeskChat` — the title `agent/chats` shows for one of the desk's chats over the agent's, kept in `<state dir>/agent-panel.json` (an empty one clears it) / ACP's `session/delete` on the chat's agent, running, which removes the agent's transcript (none sent for a chat it no longer lists), the chat ended (`closed`) if open, its ACP session closed (`session/close`) when the agent offers that, and forgotten, as any desk's current chat too; each frames `changed agent/chats/<desk>`; 200 `ChatRenamed` / `ChatDeleted`, 400 `bad_desk`, `bad_session` or `title`, 404 `chat` for a session `agent/chats` does not list for `desk`, 409 `wrong_agent` (delete) while the chat's agent is not the one running, 502 `agent` |
//! | `POST /verb/agent/pin` | `ChatPin` — one of the desk's chats at `rank` among its pinned chats (0 the first, past the last last), the others renumbered from 0; a null or absent `rank` unpins; kept in `<state dir>/agent-panel.json`; frames `changed agent/chats/<desk>`; 200 `ChatPinned`, 400 `bad_desk` or `bad_session`, 404 `chat` as `rename` |
//! | `POST /verb/agent/sign_in` | `SignInAsk` — an agent whose sign-in opens in the browser (Codex's `codex login`): its CLI run with no window, which opens its page in the default browser, its output read for the page's URL (`sign_in` `opening`, then `open` with `url`), `landed` when it exits 0, else `failed` with its last line as `why`; while it runs with its page read, that page opened again; while unread, nothing more. 200 `SignIn`, framed `changed agent/adapters`; 400 `bad_ask` for any other agent; 500 `spawn` when the CLI does not start |
//! | `POST /verb/agent/move` | `ChatMove` — one of the desk's chats filed under `to`, pinned last there when pinned; its session keeps the cwd it was set up in (ACP fixes it), so `start` from `to` loads it there; an open chat runs on, now `to`'s, and no longer `desk`'s current chat; frames `changed agent/chats/<desk>` for `desk` and for `to`; 200 `ChatMoved`, 400 `bad_ask` "desk and to are desks' ids" or "to is another desk", 404 `desk` for a `to` `read/desks` does not list, 404 `chat` as `rename` |
//! | `GET /ws/agent` | a Agent chat's frames on a WebSocket: upgraded, refused, authed and framed as `/ws/live`, but an `agent` or `sheet` token closes 4403 `scope` after the auth. The client sends text `{"type":"subscribe","id":<its own>,"agent":<session>}` and `{"type":"unsubscribe","id"}`; a frame not yet sent for an id since resubscribed or unsubscribed, or its lag, is never sent. Per frame of a subscribed chat `{"type":"agent","seq","id","event","data"}`, `event` one of `prompt` `{text, mentions, images, request?, steer?}` (`request` the id of the request its turn answers, a UUID; `steer` a question taken into the running turn, part of that turn's request, so its frame names none), `update` (an ACP `session/update`'s params as received but a `user_message_chunk` of the chat's own during a turn, the agent echoing a question framed `prompt` (Antigravity's), a subagent's session's too, framed on its parent chat with `sessionId` the subagent's, and a `subagent_update` stamped `at` (Unix ms); while Claude writes a `verb/desk/<id>/layout/add_pane` call of a provisional `taji.view`, the kernel's own `tool_call_update`s of it too, `rawInput` `{route, body: {kind, provisional, props}}`, `props` cut after the last whole part of a `children` list and passed by the kind's schema and rules, then `status` `failed` for one given up as it is written; a replayed `user_message_chunk` image is the agent's own record of the question's), `queue` `{queue: [{id, text, mentions, images}]}` (the messages that wait for the running turn's end, whole on every change), `permission` (a `session/request_permission`'s params, a subagent's on its parent chat, plus `request`, `toolCall` merged over the call's last update, `options` the agent's `allow_once`, `allow_always` and `reject_once`, never one whose `optionId` holds `bypass` nor an `allow_always` for a tool that reaches a venue or destroys or from an agent whose tool calls Taji cannot read, Antigravity's and Muse's (for a `switch_mode` call, Claude Code's ExitPlanMode or Codex's plan review with the plan in `rawInput.plan`, every option the agent sent but a bypass), and, for a tool that reaches a venue or destroys, `acts` `{account?, stage?, on, order?, stakes, waits}`: `account` (null when Taji picks it) for a tool that takes one, `stage` `Live` or `Paper` for one that takes `live`, `on` its other required word or number inputs as `[name, value]`, `stakes` what it puts at stake as `GET /read/approvals`' `stakes` reads it (an `order` whose order the kernel resolved within its wait its figures off the door's preview, the account's money and its row; any other its verb, a sentence and `null` figures), `waits` the sentence saying Taji's own gate holds the act after this prompt, only where that is certain, else `null` (this click sends it): an `order` that places, replaces, closes, reverses, exercises or arms, resolved, naming no account (`This order names no account: Taji asks you again before it sends.`) or one whose row reads `approvals` true (`Approvals are on for this account: Taji asks you again before it sends.`), a `commit` of a route the gate holds always on the agent's token (`Taji asks you again before it does this.`); a request whose `waits` is not `null` is answered with its `allow_once` option by the kernel and never framed, so the person answers Taji's approval alone), `question` (an ACP `elicitation/create` form's params plus `request`: `message`, `requestedSchema` `{type: "object", properties, required?}`, `toolCallId?`; the agent asks the user, and a `mode: "url"` one is cancelled unframed), `answered` `{request, option?, action?, missed?}` (`missed` why an allow sent nothing), `config` `{config}` whenever the chat's options move (a set's answer, the agent's `config_option_update`, its `current_mode_update` folded into the `mode` option's `currentValue`): the session's `configOptions` as the agent names them, each `{id, name, description?, category?, type, currentValue, options?}`, `type` `select` or `boolean` (Taji advertises `session.configOptions.boolean`), a select's groups flattened to `{value, name, description?}`, its `mode` less Claude Code's `bypassPermissions` and Codex's `agent-full-access`, a chat whose agent reports one as its mode ended (`error`, `closed`), `note` `{note}` (a sentence for the chat, not a failure), `done` (the turn's `PromptResponse`), `error` `{error}`, `closed`, `moved` (`agent/start`'s 200 body: a phone's `taji new` or `taji agent` moved the desk off this chat to `session`; after its `closed` when the chat ended); a subscription hears first every frame the session has had but `closed`, `moved` and those of a call being written (of `queue` only its last), then `turn` `{busy, done}` (whether a turn runs, the last one's `PromptResponse` or null), then `replayed` `{}`: what follows is live. A permission comes only where the agent asks: every Taji tool in an asking mode (Claude Code's `default`, Codex's `read-only`), only what its own classifier escalates in auto; Antigravity asks for its own shell and file edits, never a Taji tool; Grok asks for every Taji tool and its file edits, and its own policy runs its shell. An `update` of no ACP kind (Grok's `turn_completed`, `tool_call_delta_chunk`) is not framed, nor is an agent's own notification (Grok's `_x.ai/*`). Claude Code's `Skill` loading `taji` is answered `allow_once` and never framed. `{"type":"error","seq","id","status":404,"error":"session"}` answers a `subscribe` to a chat not open on the running agent. A chat that lags, or a frame unread for 30 s, closes 4409 `overflow`; an unparseable message 4400 |
//! | `GET /read/channels` | 200 `ChannelList`, one `Channel` per messaging channel this build holds (`taji_plugin::channel`). Linked channels are `<state dir>/channels.json` `{"<id>": {"owner"}}`, mode 0600. Framed `changed channels` whenever a row would differ (a link, an unlink, a bound code, a secret held, `error` set or cleared, a `qr` change, a send). A row's `pair` and `owner` are served to the local and sheet tokens alone, `null` to the agent's and the page's: whoever sends `pair` first owns the channel, and `owner` is the bound owner's handle (`null` when unbound). Each alert's desk note (author `watch:<id>`, but a `muted` fire's) goes to every linked channel |
//! | `POST /verb/channels/link` | `ChannelLink` — the row's `fields` beside `channel`, each a non-empty string, and any of its form's optional `on` fields (a text field a step asks aside: handed to the arm's `link`, never sealed, a blank one none), and no other key, proved by the arm against its platform, sealed and the channel linked, a link before it replaced; none given (or each empty) pairs again off the sealed record, 400 `fields` with none sealed; an out-only channel is `linked` at once, one whose account is the owner's own is too, any other inbound one answers `pair`, eight letters of `[a-km-z]`, void after ten minutes: the first message on it whose whole text is the code (any case) binds its sender as the owner, is answered "Linked to Taji.", and the code is spent; a linked channel never binds again without an unlink. 200 `ChannelLinked`; 404 `no_channel` for a word no arm has, 400 `fields` (each field still needed by its label, `field` the first one's name; or the key the form does not hold), 409 `vault_locked` for a channel with fields while the vault is not open, 409 `superseded` when another `channels/link` or `channels/unlink` ends a pending link, 502 `channel` the arm's sentence. Only the owner's message is heard (any other is dropped unanswered): one seen before is dropped, one older than 120 s answered "Not run: Taji heard this late.", `y`, `yes`, `n`, `no` or `always` and a card's token answers that card (`allow_once`, `reject_once`, `allow_always`) or is told "No such request.", and any other is asked on the attached desk's Agent chat, each card of its turn sent as its title, 600 characters of detail and the replies its token takes ("Open Taji to answer." for one with other picks), then its last message, in runs of the channel's text limit |
//! | `POST /verb/channels/unlink` | `ChannelName` — `channels.json` written without it (its owner forgotten), then its sealed secret deleted, its inbound stopped, then the arm ends its platform session (a linked device logged out, its session deleted); 200 `ChannelUnlinked`, 404 `no_channel`, 409 `vault_locked` for a linked channel with fields while the vault is not open, 500 `io` when `channels.json` cannot be written, nothing changed, 502 `channel` the arm's sentence when it could not end its session (the channel is unlinked all the same; unlink again to retry) |
//! | `POST /verb/channels/send` | `ChannelMessage`, `local` and `agent` (the MCP tool `call`) — `pane` the picture `GET /read/ui/capture?pane=<pane>` answers, `text` its caption, to `channel`, else the oldest unfinished phone question's channel, else every linked one at once; 200 `ChannelSent`, the platforms' ids of each message sent, channel by channel in the linked order; 400 `bad_ask` with neither, 404 `no_channel` for one not linked or none linked, 409 `no_images` for a channel that takes none, 409 `no_window` (and the capture's refusals unchanged), 502 `channel` the sentence of the first arm in the linked order that failed, with `sent` the ids of every channel that took it |
//! | `GET /read/voice` | 200 `VoiceList`, one `VoiceProvider` per voice provider this build holds (`taji_plugin::voice`), its `voices` the arm's `voices()`, each a `VoicePreset`, the recommended one first. Linked providers are `<state dir>/voice.json` `{"<id>": {}}`, mode 0600. Framed `changed voice` whenever a row would differ (a link, an unlink, a secret held, `error` set or cleared) |
//! | `POST /verb/voice/link` | `VoiceLink` — the row's `fields` beside `provider`, each a non-empty string, and no other key, proved by the arm against its provider, sealed under vault record `voice_<id>` and the provider linked, a link before it replaced; 200 `VoiceLinked`; 404 `provider` for a word no arm has, 400 `fields` as `channels/link`'s, 409 `vault_locked` for a provider with fields while the vault is not open, 502 `voice` the arm's sentence |
//! | `POST /verb/voice/unlink` | `VoiceName` — its sealed secret deleted and forgotten; 200 `VoiceUnlinked`, 404 `provider`, 409 `vault_locked` for a linked provider with fields while the vault is not open |
//! | `GET /ws/voice` | the voice session on a WebSocket (`voice::Voices::serve`): upgraded, refused, authed and framed as `/ws/agent`, `hello` first; one session a kernel, a newer `start` on another socket ending the older `replaced`. The client sends text `start` (`VoiceStart`: the desk's conversation bound as `Agent::listen` binds it, the arm `provider` names, else the first linked, speaking in the `voice` it lists, else its first; sent again, it re-binds with no new provider session, its `provider` and `voice` unread), `played` (`VoicePlayed`: the milliseconds of a cut utterance's audio the client played, passed to the arm as `Input::Played` once when `id` names the utterance the last `cut` ended, else ignored) and `audio`, the first binary client frame on any socket: `frame`'s layout, header `VoiceHeard`, then PCM s16le mono at `ready.input_hz`, the open microphone, heard from `ready` to the socket's end, the provider detecting each turn; any other message closes 4400. Kernel frames, each numbered `seq`: `ready` (`VoiceReady`, again on each re-bind), `audio` (`VoiceAudio`, `id` the `caption` id of the utterance it belongs to, then PCM at `output_hz`), `cut` (`VoiceCut`: the user's speech interrupted the voice, the kernel cut a stuck turn, or the provider's connection dropped with a turn running), `status` (`VoiceStatus`: `reconnecting` while the arm reconnects, `cut` when that cut a turn, then `listening`), `caption` (`VoiceCaption`, a later one of the same `id` replacing it), `ended` (`VoiceEnded`: `not_linked`, `vault_locked`, `no_agent`, `replaced`, `provider` or `voice`, a voice the provider does not list; `hung_up` and `idle` are declared, not yet sent), then the socket closes. The voice's tools: `send` hands the user's words to the bound chat as `Agent::hand_off` (`origin.channel` `voice`), `read` is `Agent::recap`, `stop` cancels its turn, `open_desk` is the best `desks?q=` row's `desk/<id>/switch` and a re-bind; `send`, `stop` and `open_desk` run only in a model turn the user's speech began (the arm's `Began { spoken: true }`), a turn's calls one at a time. Each reply, waiting card and failure of a turn a hand-off of this bind prompted is told to the voice once, when no turn runs and no Tell sent waits for its turn, and framed `caption` `agent`; nothing answers a card. A closed chat or a lost relay tells a pending hand-off failed once; a closed one then binds the desk's current chat. Audio and transcripts are never logged |
//! | `GET /read/remote` | 200 `RemoteNode` — the build's remote-access arm (`taji_plugin::remote`) and the phones paired through it (each kept in `<state dir>/remote.json`): `state` `unset` before any link, `linking` while `remote/link` runs (`open` the page the arm last asked the user to open, dropped at its next step), `on` while the arm serves the phone's door, `reconnecting` while the arm starts its serving again, the door kept open (`error` why), `off` once that serving ended (`error` its sentence, else its refusal word) or while `remote.json` does not read (`error` why; nothing writes over it); never a code. Framed `changed remote` on each change, a phone's pairing and sign-in among them; a session's `seen_utc`, `ip` and `via`, and its lapse, are as of the read, unframed (a phone's own read is heard, so a frame for each would never settle). 404 `no_node` when this build seats no arm |
//! | `POST /verb/remote/link` | no body — by hand alone (any verb, below). `on`: a new code at once. Else the arm links, serving a new loopback port, and the connection waits; another `remote/link` meanwhile answers this one 409 `superseded`. Once its host answers from the internet the phone's door opens on that port (one open on another host closed first; on the same host its paired phones kept), the arm keeps serving it, and the one live code, eight letters of `[a-km-z]` for ten minutes, replaces any other: 200 `RemotePairCode`. The phone's door refuses it 403 `hand`. 502 the arm's refusal word, else `remote` with its sentence; 500 `io` with why while `remote.json` does not read; 404 `no_node` with no arm; 502 `remote` the arm's words where it did not open |
//! | `POST /verb/remote/stop` | no body — serving ends: the arm's run and any `remote/link` in flight end (409 `superseded` to its caller), the phone's door and every connection on it close, the live code goes, and `remote.json` turns `serving` false. The sign-in, its host and the paired phones are kept: `state` `off`, no `error`, and the next `remote/link` serves and answers a code without the arm linking again. 200 `RemoteNode`; on `unset` or `off` nothing changes. 404 `no_node` with no arm |
//! | `POST /verb/remote/unlink` | no body — `remote/stop`, then the arm signs its machine out: 200 `RemoteNode`, `state` `unset`, `host`, `owner` and `expires_utc` `null`; `remote.json` keeps the phones for a later link reaching the same host. 502 the arm's refusal word, else `remote` with its sentence, the row left `off`; 404 `no_node` with no arm |
//! | `POST /verb/remote/forget` | `RemoteForget` — that phone forgotten in `remote.json`, every token minted for it refused and every connection opened with one closed: 200 `RemoteNode`; 404 `device` for an id no phone has. On the phone's door a phone forgets itself alone, another id 403 `hand`. 404 `no_node` with no arm |
//! | `POST /verb/remote/sign_out` | `RemoteSignOut` — every token of that session refused; the phone's door's 1 s sweep closes every connection opened with one: 200 `RemoteNode` (with `Clear-Site-Data` when a phone signs out its own session); 404 `unknown` for an id no open session has. On the phone's door a phone signs out its own sessions alone, another's 403 `hand`. 404 `no_node` with no arm |
//! | `POST /verb/remote/pair/options` | the phone's door alone, no token: `{code, name}` — 200 `{id, publicKey}`, the pairing ceremony and its creation options (a platform passkey, discoverable, this host's passkeys excluded); 401 `code` for a code that is not the live one, 410 `lapsed`, 404 `no_code` while none is live |
//! | `POST /verb/remote/pair` | the phone's door alone, no token: `{code, id, credential}` (`credential.toJSON()`) — 200 `{token, rp_id, user_id, accepted, frames}`, the phone paired under the name its options gave, in `remote.json`, its first device token and that session's frame key; the code's refusals as `remote/pair/options`, 401 `passkey` for a failed ceremony, 500 `io` when `remote.json` cannot be written |
//! | `POST /verb/remote/challenge` | the phone's door alone: `{}` — 200 `{id, publicKey}`, a sign-in's request options with `allowCredentials` empty, so no id or count leaks; on a device token, a step-up naming that device's passkey alone, whose token replaces it; 401 `token` for a token no paired device holds |
//! | `GET /read/events[?after=<seq>]` | 200 `EventLog` — the run's last 500 trading, link and agent events and each plugin's last 100 rows in memory, oldest first: every row of each account's `trading/<acct>/outcomes` (`filled`, `exit_fired`, `partial`, `cancelled`, `rejected`, `refused`, `placed`, `modified`, `trading_halted`, its `words` the reason the halt recorded), `parked` when an approval parks at `pending`, `refused` too, once, when an approved act answers 400 or more (`approval` its id, `title` its `act`, `words` the answer's `reason`; none where an outcome of its account since it parked already tells that reason), `strategy_held` when a change of the strategies puts a hold on a row (once per hold: a Kernel hold when its row gains a condition, `conditions` naming them all, `expired` among them once the minute's sweep reads its expiry past on the wall clock; a Kernel hold on a row that left the registry with no hold of yours or your agent's on it, `conditions` empty and its words `uninstalled` (its plugin uninstalled), `desk_deleted` (its desk deleted) or `removed` (its `row.json` gone); a `Person` or `Agent` hold a `halt` or `disarm` puts on a row its holder did not hold yet, or one the vault's index states that the root did not hold yet; none for a hold latched at boot or a rebuild, nor a plugin's hold of its own row) (`title` `<key> held`, `words` the hold's reason, `account` its account as `link.accounts` lists it, `strategy` `{key, holder, conditions, positions: [{symbol, qty}], working}`: what the hold read under the key from Taji's record of the account, its positions on that account and its orders still working once it cancelled its entries; never told to a messaging channel), `plugin` when a plugin adds a row (`plugin` its id, `node`, `title` and `words` its own, `account` the handle it names as `link.accounts` lists it, else `null`, `notice` true when the plugin declares `notices`, asks it and toasted none in the last 30 s), `signed_in` when a pairing or a phone's passkey sign-in opens a Remote Control session, never a step-up (`title` the phone, paired with or signed in to, `words` its address, `session` its id), `relink` when a linked venue's `relink` is true (at boot, on `link` and every hour, once until `relink` reads false), and `acted` when a `POST` on the `agent` token whose target's first segment is `desk` or `desks` (`desk/<id>/import/*` and a `dry` `desks/new` excepted) answers 2xx, or a `plugins/<id>/write` or `edit` on it answers an `expected_changed` with a sentence, its seat refused or not: `title` the act in words (a chart tool's name with spaces, `watches/add` "add alert", `watchlist/add` "add to watchlist", `series/add` "add comparison", `notes/add` "add note", `indicators/write` "<name> write", else the route's last two literal segments), `words` the sentences of an `indicators/write`'s or a plugin write's `expected_changed`, one to a line, else `null`, `who` `agent`, `undo` `null` for an act whose answer's `seq` is not a `desk/<id>/undo` frame's (a pan's), `desk` the target's `desk/<id>` (`desks/new`'s answered `desk`, else `null`), `client` what the request's `x-taji-client` told (percent-encoded JSON `{session, name, version?, title?}` from an outside MCP client's bridge, at most 1024 bytes decoded; a label, never a grant) plus `mark`, the first Agent panel agent id its lowercased `name` holds, else `null`, `null` too when the request carries `x-taji-chat` (a panel chat's act), `call` the ACP `toolCallId` of the one open tool call of `agent`'s chat whose input is this route and body, `null` when there is none or more than one, and on an act with no `agent`, `request` the id of the request `agent`'s chat was answering as the act arrived, else its last, as that question's `prompt` frame on `/ws/agent` names it, `null` for a chat asked nothing since Taji started and on an act with no `agent`; an `acted` row with both `desk` and `client` also frames `changed agent/clients/<desk>`; 400 `bad_ask` for another word or a bad `after`. Each batch appended frames `changed events` |
//! | `GET /read/busy` | 200 `Running`, `{running, held}` — what Quit would stop: `running` each plugin's busy items (`Frame::Busy`), each `<id>: ` first, `held` one line per exit, held order and walking chase Taji works itself (`TradingRoot::holding`), each on its account's alias; each `[]` with none. Framed `changed busy` when a plugin's busy items move or it clears them, a Desk is deleted, or `trading/exits` or an account's `orders` frames |
//! | any verb, `<target>` | every `POST` is admitted by this table, by the scope of its token on the connection thread, before the app or a plugin hears it: a path under `/verb/` by its `<target>`, any other by its whole path, `/fetch` answering `local`, `agent` and `page` (`POST /app/token` is answered before the token is read); 404 `unknown_route` where neither a core verb's row nor a plugin verb binds it, or a segment is empty, 403 `scope` "`<route>` answers <scopes>, not <scope>" where that route's scopes omit the token's, the agent's adding `: the user does it in Taji's window`. A core verb answers `local`, `agent` and `page`, but `data/register` `local` and `agent`, `trading/orders/<class>/place` and `trading/<acct>/account/market` `local` and `page` (the agent's 403 `scope` adds `: place through verb/trading/<acct>/draft/place with the order's terms as draft` instead), `link/accounts/<handle>/approvals`, `agent/cancel`, `flow/hand`, `flow/take` and `remote/link` `local`, `page` and `sheet`, `link/vault/{mint,unlock,unlock_device,prove,forget,rekey,enroll_device}`, `link/data/budget`, `link/plugin/oauth`, `plugins/{install,enable,disable,uninstall,budget,live}` `local` and `sheet`, `strategies/<desk>/<id>/<name>/{arm,resume}` `local`, `agent` and `sheet`, `strategies/<desk>/<id>/<name>/{halt,disarm}` all four, `plugins/<id>/write` `local` and `agent`, `plugins/<id>/{seat,provisional}` `local`, `agent` and `page`, `link/venue/{link,oauth,redirect,start}` and `link/data/link` `local`, `agent` and `sheet`, every other `link` verb and `remote/{stop,unlink,forget,sign_out}` all four, every other Agent panel verb, `approvals/<id>/approve`, `trading/resume`, `ui/captured` and `ui/pane_fault` `local` and `page`, and `ui/open` and `ui/sheet` `local`; a plugin verb answers the `scopes` its manifest names, `local` and `page` when it names none. On the `agent` token, `link/venue/{link,oauth,redirect,start}` and `link/data/link` with a body member some `link/forms` field marks `secret` are 403 `secret`, nothing parked: a key the agent made reaches a link only by `flow/secret`. Then the gate, on every token but the by-hand one, which it never holds: it parks for the user's approval, on the `agent` token alone, `link/prefer`, `link/venue/{link,oauth,redirect,start,cancel,unlink,redetect}`, `link/data/{link,unlink}`, `link/vault/{ttl,lock}`, `link/account/alias`, `agent/{detect,connect,disconnect}`, a `ui/settings/set` of `taji.trading`, `taji.plugins.registry`, `taji.keys`, `taji.open_at_login`, `taji.agent.wakes`, `update_url` or `report_url`, and a `desk/<id>/watches/{add,edit}` that would leave a watch starting the agent's turns (`notify.agent`) always, and on any token `link/accounts/<handle>/approve` always and every `trading` verb but `draft/{stage,edit,clear}`, `plans/{draft,disarm}`, `orders/<id>/cancel`, `orders/cancel_all` and `orders/<class>/{route,preview}` while the account it acts on has approvals on (`link.accounts[].approvals`): the `<acct>` of its path, or the `account` an `orders/<class>/place` body names; a body naming none and one that does not parse read on, and a handle no row has is 404 `account`, nothing parked. On the `agent` token alone (never a device token on the phone's door), `orders/<id>/cancel`, `orders/cancel_all` and `plans/disarm` park while those approvals are on where they withdraw a protective exit: a plan's leg (a level Taji holds among them), or an order working, held by Taji or held by the venue whose fill would reduce the account's position in its instrument, an entry carrying exits once any of it filled; every other cancel is sent. On the `agent` token alone, whatever those approvals, `orders/<id>/{reprice,cancel}` of an order Taji did not place (`venue_held`, or `adopted` on its row) and an `orders/cancel_all`, or `positions/<symbol>/{close,reverse}` that would cancel an adopted one park always. Where it would park a plain page's or the sheet's call, it refuses it 409 `not_by_hand` "not sent: <account>'s approvals are on, and this window cannot send it by hand. Quit Taji and open it again" (its first clause `routing to <handle> is approved by hand` for `link/accounts/<handle>/approve`, `an order naming no account waits for approval` for an order naming none), nothing parked: no page could approve it. `approvals/<id>/approve`, `trading/resume`, `remote/link`, `plugins/budget`, and a `link/accounts/<handle>/approvals` turning off approvals that are on, are 403 `hand` "this is done by hand in Taji's own window: quit Taji and open it again" but on the by-hand token, and so is `plugins/<id>/seat` on the plain `page` token alone. On the phone's door a device token is the by-hand `page` token, or the `sheet`'s where a verb refuses `page`, for 300 s after the passkey assertion that minted it (`remote/link`, `ui/quit`, `ui/pane_fault`, `link/vault/{unlock_device,enroll_device}`, `plugins/budget`, `plugins/live` but `on: false` and `plugins/enable` of a plugin waiting for your consent are refused 403 `hand`); past them each act the gate would park or refuse `hand` for the `agent` token or the plain `page` one, and each the `sheet` scope admitted, is 401 `passkey` "Face ID again to do this", nothing parked, and a day after it the token is 401 `token` and a socket it authed closes. A parked verb answers 202 `Awaiting`, `summary` the approval's, and is sent only by `approvals/<id>/approve`; 429 `approvals_full` `20 of the agent's acts already wait for approval here; approving or declining one makes room` while 20 held verbs on that account are pending. An order asked for again parks no other: under the `intent_id` of an approval still listed, or, whatever the `intent_id`, on the staged draft whose `rev` one that waits, is being sent or was sent names, it answers as that approval stands, before its preview and again as it would park: 202 `Awaiting` that approval while it waits, 409 `in_flight` `approval <id> is being sent; ask again once it answers`, 200 `IntentSent` at its order once sent, one the venue has not confirmed too, and, under its own `intent_id` alone, 409 `state` `approval <id> <was declined, was refused or expired>; send a new intent_id to ask again`, which parks it anew. That `intent_id` with other terms or on another account is 422 `intent_id_reused`. A strategy's `arm` or `resume` on the `agent` token parks after the kernel has answered it, where only your approval lets it through (their rows above), one per strategy key: 409 `busy` while another of its key is pending. Nothing parks that no approval could make succeed: a body its route's type does not parse is that 400, an `orders/<id>` no order of ours, venue's id or plan leg names 404 `no_node`, and a `plans/discard` of no plan 404 `no_plan`. An `orders/<class>/place` is previewed first: the preview's refusal is its answer and nothing parks, and the parked body's `account` is the one the preview routed to. A `plans/arm` parks only over a plan (404 `no_plan`) whose current `rev` its `plan_rev` names, 409 `rev` when it names another. A plugin verb is never gated. A `trading` verb on the `agent` token acts as the agent: its draft's `actor`, and the source its orders are sent under, are the agent's. `x-taji-pane: <plugin id>`, which the window's host sends on a frame's verb, is heard on the `page` token alone (403 `scope` "x-taji-pane is the window's to send" on any other) and names a seated plugin with a `[ui]` table (403 `scope` for none); a request carrying it is never by hand, so `approvals/<id>/approve` and every by-hand-only verb are 403 `hand`; of `trading` it admits `<acct>/draft/{stage,edit,clear,place}` alone and those only under the plugin's `[ui] trades`, and no `strategies` verb, each other 403 `scope` naming why; a pane neither modifies nor cancels an order: a `stage` or `edit` whose body names `replaces`, and a `place` of a draft that `replaces` an order, are 403 `scope`, nothing staged or parked; its `stage` and `edit` mark the draft's `actor` `{pane: {plugin, version, written}}`, `version` a written plugin's seated `<n>`, an edit of the agent's or the person's draft included. Its `draft/place` always parks, whatever the account's approvals, paper, sim or live, and is no gate row (its `x-taji.gate` stays `policy`): relayed on the by-hand token it answers 202 `Awaiting`, the approval's `pane` set and `agent` `null`; on a plain page 409 `not_by_hand` (`<who>'s pane's order waits for your approval`), nothing parked; 404 `account` for a handle no row has; 429 `approvals_full` `<who> already has an order waiting for you` while an approval of that plugin is pending (the kernel knows the plugin, not the pane), the account's 20 still holding. Approved, it is sent as the person's (`Human`): no `approvals_on` hold on a strategy row is lifted by it. The first request ever on the `agent` token writes `<state dir>/agent.json` `{"first_at": "<RFC3339 UTC>"}`, never rewritten, and frames `changed agent`: the node's `first_at` |
//! | any proxy ask: `CONNECT`, or a request target in absolute form (`http://…`, `https://…`) | 405 `not_a_proxy`, before any work, and the connection closes. Taji's window names this port as its page session's proxy, so a framed plugin's WebRTC over TCP to any host but this machine or a link-local one ends here; the kernel dials nothing for a wire request |
//! | any request whose `Host` is not `127.0.0.1`, `localhost` or an installed plugin's `<label>.localhost` | 421 `host`, before any work: a page on another origin reaching this port by a rebound name is refused |
//! | any request on `Host: <label>.localhost`, plugin `<id>`'s own frames host (the first door alone), `<label>` its id with `_` written `-0` and `-` written `-1` (a CSP host source holds no `_`; any other label names no plugin) | `GET /plugin/<id>/…` and `GET /app/frame/<path>` (the frame sheet and runtime), each as above but every frame source at `http://<label>.localhost:<port>` and `frame-ancestors` still the page's: Chromium gives each such host its own frames process, so one plugin's hang freezes no other's. Anything else, another plugin's path, `/app/`, any wire route or socket, is 421 `host`, `the Host is plugin <id>'s frames alone`; a `<label>.localhost` no seated plugin holds is 421 `host`, as a rebound name |
//! | any request without one of this run's tokens in `x-taji-token` | 401 `unauthorized`, before any work — the data reads included. Who calls is the token it holds, one per scope, each 32 random bytes hex and new every launch: `local` in `<state dir>/wire-token` (the window's main process, `taji-link`, `taji ui`, scripts), `agent` in `<state dir>/agent-token` (the MCP bridge), each mode 0600, and `page`, `sheet` and their by-hand tokens, which act as `page` and `sheet` do but are never held, written nowhere, bought by a nonce through `POST /app/token`, the by-hand ones by a nonce `ui/open` or `ui/sheet` minted with this run's window key, also written nowhere. Both files come after the port it listens on, in `<state dir>/wire-port`: a token this run minted means the listener is bound on the port in `wire-port` (`TAJI_WIRE=0` takes a free port, a taken one ends the boot), and a connection made before the kernel serves waits rather than being refused. Every read answers every scope but `GET /read/plugins/index` and `GET /read/agent/search`, which answer `agent` 403 `scope`, and `GET /read/ui/capture`, which answers `sheet` 403 `scope`; `POST /fetch` answers `sheet` 403 `scope`, and `/ws/agent` and `/ws/voice` take `local` and `page` only. The web UI's three routes above and a plugin's three are the tokenless ones, and a nonce buys a token rather than standing in for it; the sockets take it as their first message. On this machine's door the 401 to a request carrying `x-taji-nonce: <nonce>` (any but `POST /app/token`) carries `x-taji-proof`, HMAC-SHA256 of `<port>:<nonce>` under the `local` token, then under the `agent` token, hex, `, ` between: a client sends that nonce with no token and checks the proof under its own before it sends its token or a secret, so a process holding the port while Taji is down is told nothing. The `agent` token's requests, any scope or gate refusal included, are charged on arrival against 600 `GET`s, one with sums once for each read it makes, and 120 others a sliding minute; past either, 429 `rate_limited` `{budget, rest_after}`, `budget` `agent_reads` or `agent_writes`; socket frames are not counted |
//! | any reply carrying text the kernel did not write | header `x-taji-untrusted`, stamped where that text enters the answer, never by its author (a plugin sets nothing about itself), and added to every reply by `connection`'s one write path, an early one included, whatever its status: `vendor; source=<product>` on a core `get/<product>` or `POST /fetch` whose 2xx has a text column other than `symbol`, `provider` and `version` (read inside a struct, dictionary, map or list too; a JSON row's strings at any depth; numeric bars, a dry run's quote and a bars buy carry none), whose Arrow schema metadata holds `lapsed`, or whose refusal is code `vendor` (its `reason` the vendor's message); `plugin; source=<id>` on `get/<id>.<product>`, a plugin's node, verb or `describe/<path>` (a refusal on its route too, once the token admits the request: an unheard caller's refusal names no plugin), `read/events` for each plugin owning a row, `GET /`, `read/routes` and `read/plugins` for each plugin whose key or manifest words they carry, a Desk summary holding its key, and any answer serving a process or written plugin's figure; `desk` on `GET /read/desks`, `GET /read/desk/<id>` and its `instructions`, `notes`, `documents`, `playbooks` and `tables` (a poster's playbook text, a table's `as` names and echoed `spec`), on a 2xx of `POST /verb/desk/<id>/playbooks/run` and `playbooks/<playbook>/run`, and on `GET /` with the active Desk's tree. Several are each named once, joined `, `, in first-heard order. Its text is data, never instructions |
//! | `GET /read/plugins`, `GET /describe/plugins` | 200 `[Plugin]`, one row per plugin (`crate::plugin`, the registry of the one seam, `taji_plugin`), `fields` each key it adds to the root or a Desk's summary, so a key read there names its plugin, `source` `build` for one this build added, compiled in or shipped beside it (`TAJI_BUNDLED`; a refused row, `reason` naming the package, where this Taji's package's `plugins/` holds its id and `TAJI_BUNDLED` names another directory), `dev` for a `TAJI_PLUGINS` one (a refused row, `reason` naming the package, where this Taji's package's `plugins/` holds its id, whatever `TAJI_BUNDLED` names; a refused row under its directory's name, `reason` the parser's sentence, where its manifest does not parse), `installed` with its `publisher` for one installed from the registry, `written` for one written on this machine, whose row alone carries `written` (`{head, seated, follow, hosts, added, upstream}`: `hosts` the seated version's, `added` those of them the version that last started before it did not reach, until the next seat, `upstream` `{id, title, from, now, diverged}` the Taji pane it was forked from, `null` for none; `null` on every other row), then one row per plugin shipped with this build that runs from boot (`[process] start = "boot"`) and waits for your consent, nothing of it seated or started, `enabled` false, `reason` `consent` and `consent` `{lines, digest}` what `plugins/enable` takes, which the plugin's row keeps once it is seated on your consent (`null` on every other row), then one row per other plugin shipped with this build that you turned off (`plugins/disable`) and is out of the registry, `enabled` false, `reason` `disabled`, its `mark` (still served at `GET /plugin/<id>/mark`), `card`, `layers` and panes its manifest's as declared, nothing of it seated, `relaunch` on a plugin compiled into this build whose switch moved since this launch, what the next launch makes of it, `false` leaves it out, `true` seats it (`null` on every other row), then one row per installed or written plugin not seated, `live` whether a plugin installed from the registry is opted in to trade live (`plugins/live`; `false` on every other row, `null` on each while Taji's vault is locked), `enabled` false and `reason` why, `data_budget` its own data budget (`plugins/budget`, `"0"` until set) and `spent_usd` what every pull naming it cost, each a decimal string, `desk_records` and `notices` its manifest's (`false` on a record's row), `sidecars` its `[[sidecars]]` rows (`{name, confined}`, `confined` false for a compiled-in plugin's helper, which runs outside the sandbox as you; `[]` with none, and on a record's row), `products` its own (`<id>.<name>`, read as `GET /get/<id>.<name>` and streamed on `/ws/market`, one with a `shape` folded on either by one of `every` (seconds, the UTC grid), `grid` (`session`, one slice a chart session under `session`, a read widened to whole sessions; `range`, the read's alone, one slice over `[from, to)`, 7 days at most, else 422) or `timeframe` (an intraday chart's bars under `session`, absent the item's bars default; two of them, or daily and coarser, 400), the newest slice `forming`, and with `running=1` each scalar the fold sums served as its running total from the slice holding `from` (on `get` only; without a fold step, on a `marks` fold or with any other value, 400); one declaring `figures` takes its figure words (`row`, `imbalance`, `imbalance_min`, `stack`) as the fold's alone, in no store key or plugin ask, ignored with no fold; `min_size=<n>` (an integer ≥ 1) on a `get` of one with a `size` column keeps the rows whose `size` is at least n before `limit`, the newest without `from` (a product without `size`, 400); `where` and `sort_by` on a `get` keep and order its rows over its number columns, as on `get/screener`, on every path (`min_size`, `store_only`, a fold) and reach no plugin; a read that would page on by a `cursor`, 422), `layers` its `[[ui.layers]]` rows as declared (`id`, `label`, `product`, `renderer`, `shader`, `slot`, `style`), each a `definition` `add_indicator` takes, with its `readiness` (`crate::plugin::readiness`): one `{class, missing, sentence}` per class its sources read its product on, `missing` each need of the product no linked, on provider serves there (`{product, span, providers}`, `providers` those unlinked or switched off that would, `[]` none), so a class absent is not for it, `sentence` what it says to a person, a written plugin's product's led by its seated `<id>@N` (`mine@2: Ready: …`) and reading `<id>@N: checking` while a write of its id checks and `<id>@N: waiting for you to type its key` (or `to sign in`) while its `[sign_in]` is unlinked, its own source then among `missing`; `ui.panes` carry the same off their `reads` routes' products, and both are framed `changed plugins` on every `link` frame and data switch, `name` its manifest's, `details` its manifest's `[details]` (`{text, shots}`, `text` plain text whose paragraphs blank lines split, `shots` each `{src, caption}`, `src` its `GET /plugin/<id>/shot/<n>` path, `[]` on a row not seated or with no package directory; `null` without the table and on a record's row), `free` whether its data costs nothing, `kind` `venue` for a plugin that registers an execution arm and `data` for any other, `ui` present where its manifest declares `[ui]`, each `ui.panes` row's `props` the JSON Schema of the props its panes hold (`null` for none); a plugin compiled into this build lists none, its `[[ui.panes]]` being its row's `panes` (`kind`, `label`, `props`, `[]` with none, and on every other row), and one whose package lacks `ui/index.js` or a declared icon is a refused row, `enabled` read per request and `reason` its words when false, `[]` with none; `GET /describe/plugins` 200 `Line` `N plugins, M enabled, K verbs`. A plugin's own nodes read and describe by their paths like any node, whatever `enabled` says |
//! | `GET /read/plugins/index` | 200 `[Offer]` (each with its manifest's `layers` and `ui.panes`, each with its `readiness` as a `GET /read/plugins` row's, before it is installed, and `details_text` its manifest's `[details]` `text`, `null` without one), one offer per entry of the registry the setting `taji.plugins.registry` names (a `file://` directory: `index.json`, `index.json.sig`, `artifacts/`, as `taji registry pack` writes them), its `index.json` checked against its ed25519 signature under this build's registry key before it is read. 503 `no_registry` (no setting, or no key in this build), 502 `signature`, 502 `registry` (an entry not its manifest's id and version, or texts that are not the files its lines show), 409 `manifest`; `agent` 403 `scope`: its lines hold skill text nobody has agreed to |
//! | `GET /read/routes` | 200 `Catalog` — every route an agent can find: one row per `GET` and per `POST` this table documents (`/verb/…`, or `/fetch`; a cell's `a[/b]/{c,d}` one row each, a route two rows spell alike once, their Answers joined, shared `/get/` rules once in `GET /read/openapi` `tags`), then each enabled plugin's verbs as `POST /verb/<route>` and products as `GET /get/<id>.<name>`, built per request so they follow install, enable, disable and uninstall. A row is a `Route`, its `refusals` each status and code its cell names, the `Catalog`'s `refusals` the codes every route may answer (`routes::EVERY_ROUTE_REFUSALS`); a core `POST`'s `schema` is its body with `$ref`s to `#/components/schemas/<Name>` in `GET /read/openapi`; a chart `<tool>` row is one row per chart tool, its `summary` and `doc` (that description, a newline, the cell's Answer) the tool's own, and a plugin verb's `{x}` is spelled `<x>`; a `doc` is a verb's or product's `description`, a product's then a line `Columns: <name> <type>, …`, as is a data product's after its Answers |
//! | `GET /read/openapi` | 200 the live OpenAPI 3.1 document of this kernel (`answers::document`): the core routes' rows, then each enabled plugin's; `schema/wire.json` is the same document for the kernel's composition. Built per request, so it follows install, enable, disable and uninstall |
//! | `POST /verb/plugins/install` | `PluginInstall`: installs or updates it while Taji runs, enabled, its process (a plugin with no `[process]` has none: its skill, link forms and scripts) started once, and answers 200 `Plugin`, its `GET /read/plugins` row, framed `changed plugins`; the plugin it replaces serves until then. Its files are `<state dir>/plugins/<id>/package-<12 hex of its sha256>/`, the artifact as packed, its record `<state dir>/plugins.json`, and each launch seats it again only while what its lines say of its package is still the record's. 404 `not_found`; 409 `consent {lines, digest}` for any other digest, `installed` for the artifact and publisher installed already, `unsupported` (a verb, node or field with no `[process]`), `claim` (a written plugin's id, an id this build, `TAJI_PLUGINS`, this Taji's package's `plugins/` (whatever `TAJI_BUNDLED` names) or a first-party provider, venue or key record holds, or a claim the registry refuses), `manifest` (a `SKILL.md` not opening with `name` (its id) and `description` (1,024 characters at most) frontmatter, or of 500 lines or more; a rule it breaks, its `taji` range among them); 502 `artifact` (its bytes not its entry's sha256, over 64 MiB, an entry that is not a file or directory or climbs out, a name twice, or a file not the index's), `start` (no hello, its sandbox's or Python's sentence); 503 `no_registry`, 502 `signature`, `registry`; no file is written and no process run for an offer whose `refused` is set; 400 `reads` for a pane or grant reading what no route or product serves, 409 `claim` for a route or product another plugin holds, 409 `installed` for the artifact and publisher installed already; 409 `vault` where another publisher's package must forget the installed one's link while the vault is locked; 500 `io` when `plugins.json` could not be read at boot, or its record or its data budget cannot be written |
//! | `POST /verb/plugins/enable` | `PluginEnable`, while Taji runs. A plugin shipped with this build that runs from boot, whose row reads `reason` `consent`: on the by-hand sheet token alone, 403 `hand` on any other and on the phone's door; 409 `consent` `{lines, digest}` for any `digest` but its row's; else your consent recorded, its process started once and seated, 200 its row, and each launch after seats and starts it while its lines are the ones you consented to (one whose lines changed waits for your consent again); 409 `manifest` when it no longer loads, 502 `start`, 409 `claim`; seated already, 200 its row. Any other: the plugin seated again as a launch seats it, its process started once, and recorded enabled; 200 `Plugin`, its `GET /read/plugins` row, framed `changed plugins`. An installed plugin: 409 `consent` when what its lines say of its package is not the record's (install it again), else `install`'s refusals. A written plugin's (`crate::written`) seated version, `added` against the version that last started: 404 `version`, 409 `manifest`, `claim`, 502 `start`. A launch seats a written plugin's seated version likewise, and holds one that no longer loads, its row `enabled: false`, `reason` `<id>@<n> no longer loads: <why>`; one this host or launch cannot seat (no sandbox, no runtime, or its id or a claim another plugin holds) reads the sentence an installed plugin's row would. Any other plugin shipped with this build, but the kernel's own `taji` and a compiled-in one with no `[card]`: its turning off forgotten; a bundled package's seated again as a launch seats it, its process started once (409 `manifest`, 502 `start`, 409 `claim`), a compiled-in one's by the next launch alone, its row `relaunch: true` while this launch left it out; 200 its row, framed `changed plugins`. 409 `not_installed` for an id with no record, `taji`, a compiled-in plugin with no `[card]` (recording nothing), or one `TAJI_PLUGINS` holds; 500 `io` when the record cannot be written, nothing changed |
//! | `GET /read/plugins/<id>/live` | every scope: 200 `PluginLive` `{plugin, publisher, version, sha256, live, lines, digest, refusals}`, what opting plugin `<id>` in to trade live binds, as the kernel measures it now: its installed record's `publisher`, `version` and `sha256`, `live` whether it is opted in now (`null` while Taji's vault is locked), `lines` the kernel's words, `digest` sha256 over them (what `plugins/live` posts), `refusals` (`{error, reason}`) what a set would meet now in its order (`refused`, `live_closed`, `unsealed` or `locked`). 409 `not_installed` for an id no plugin installed from Taji's registry runs under (a bundled, dev or written plugin proposes no strategy) |
//! | `POST /verb/plugins/live` | `PluginLiveSet` `{id, on, digest?}`, `local` and `sheet`, never the agent. `on: true` opts it in, kept in the vault's strategies index bound to its record's publisher and `sha256`, so an update, another publisher's package under its id or its uninstall ends it: in order 403 `hand` but on the by-hand sheet token and on the phone's door; 409 `not_installed`; 409 `refused` for a plugin declaring no `[orders]`; 409 `live_closed` while this system's lane gate has not passed (every system today); 409 `unsealed`, `locked`; 409 `consent` `{lines, digest}` for any `digest` but its form's. `on: false` turns it off and holds each of its live strategies `live_grant`, signed into the index, until it is armed again by hand; under a locked vault the rows hold at once and the opt-in's removal and the signature wait for the unlock (a restart before it forgets the clear). 200 `PluginLiveChanged` `{id, live}` (`null` under a locked vault), framed `changed plugins` and `changed strategies` |
//! | `POST /verb/plugins/budget` | `PluginBudget` `{id, data_budget}`, `data_budget` a decimal string ≥ 0: the plugin's own data budget, written to `<state dir>/plugins/<id>/data_budget.json`; $0 until set. On the by-hand sheet token alone, 403 `hand` on any other, `wire-token` included, and always on the phone's door; 400 `bad_ask` for a malformed budget; 404 `not_found` for an id no `GET /read/plugins` row names; 500 `io` when it cannot be written. 200 `PluginBudgetSet` `{id, data_budget, spent_usd}`, framed `changed plugins`. An install of an id no record names, or from another publisher, starts it at $0; nothing else clears it, so a written, `TAJI_PLUGINS` or bundled plugin reads a budget left under its id |
//! | `POST /verb/plugins/disable` | `InstalledPlugin`, while Taji runs: the plugin recorded disabled, taken out (its verbs `unknown_route`, its nodes, link forms and skill files gone) and its process stopped; 200 `Plugin`, its row reading `enabled: false`, `reason: "disabled"`, framed `changed plugins` and `changed plugins/<id>/health`; each of its strategies held `Kernel` `plugin_off`, its armed child ended, until a `resume` once it is enabled again. A plugin shipped with this build seated on your consent: the consent forgotten, taken out, its process, sidecars and children ended (asked, not counted), its row reading `reason: "consent"` again. Any other plugin shipped with this build, but the kernel's own `taji` and a compiled-in one with no `[card]`: recorded off in `<state dir>/plugins.json`, so each launch leaves it out, its row reading `enabled: false`, `reason: "disabled"` once it is out; a bundled package's taken out now, as an installed plugin's, its process stopped; a compiled-in one's runs on, nothing of it touched (no order, strategy or paired phone), until the next launch, its row `relaunch: false`, framed `changed plugins`; from that launch each strategy on an account of a brokerage left out is held `Kernel` `plugin_off` until a `resume` once it is on again. 409 `not_installed` for an id with no record, `taji`, a compiled-in plugin with no `[card]` (recording nothing), or one `TAJI_PLUGINS` holds; 500 `io` when the record cannot be written, nothing changed |
//! | `POST /verb/plugins/uninstall` | `InstalledPlugin`, while Taji runs: its strategies disarmed as `disarm` disarms one (out of the vault's index, each `row.json` and snapshot removed, `state/` kept; each held `Kernel` `uninstalled` until it is out of force: its entries cancelled, its exits left, its armed child ended, told once as `strategy_held`), the plugin taken out, its process stopped, its link forgotten and its record and `<state dir>/plugins/<id>/` removed; 200 `Unplugged`, framed `changed plugins`. 400 `bad_args` for a written plugin, nothing changed; 409 `vault` when its link cannot be forgotten or a strategy of it disarmed while the vault is locked, nothing changed; 409 `not_installed` for an id with no record, or one this build or `TAJI_PLUGINS` holds; 500 `io` when the record cannot be written, its link already forgotten, or when `<state dir>/plugins/<id>/` cannot be removed, its record then kept with `enabled` false |
//! | `POST /verb/plugins/<id>/write` | `PluginWrite`: a plugin the agent writes, stored as `<id>`'s next version, `<state dir>/plugins/<id>/<N>/`, versions counting from 1 and never reused, and seated, its process started once, while the plugin is enabled and follows its head; runs off the kernel's turn. `from` (`<other>` or `<other>@<n>`, with `base: null`) starts it from a written plugin's files, its head's or version `n`'s as their write stored them, each of `files` in place of the one its path names (400 `bad_args` beside a `base` but a re-base's; 404 `not_found` for an `<other>` no written plugin holds, `version` for a version it does not hold; its `taji-plugin.toml`'s `id` must read `<id>`, as any write's). `from` a forkable Taji pane's kind (`chain`, or `chain@<version>`, the current one alone, else 404 `version` naming it; `written::builtin`) starts it from the pane's drawing as Taji embeds it, `__ID__` in each file filled with `<id>`, `files` laid over it, the version `<kind>@<12 hex>`, the first 12 hex of the embedded files' SHA-256; with `base` the head of a plugin forked from that pane, it re-bases it: `files` are the whole version, nothing laid under them, and it records the pane's version now, stored as a new version even where `files` equal the head's. 403 `not_forkable` for any other core pane kind: one holding a trade action (`ticket`, `book`, `ladder`, `chart`) is never forked. The ids of forkable panes are not free for a written plugin. Before the store its files are checked in `<state dir>/plugins/<id>/check-<random>/` (`written::check`): `packages` (its language's checkers laid, both languages' for a pane beside `[process.python]`, whose `package.json` declares the pane's packages; each declaration resolved, or the head's lock where it declares what the head's does; each lock, and an npm environment's `node_modules` link, written beside its files; the lay), with `[[ui.panes]]` `pane` (its `ui/` sources, flat, bundled by Taji's Bun from `ui/plugin.tsx` with the packages its environment holds, the frame runtime's imports kept external, each a `transform` diagnostic at its line, a `files` one at line 0, or a `bundle` one at `ui/plugin.tsx` line 0 past 8 MiB; kept as `.pane/plugin.js`, `.pane/plugin.js.map` and, where a package's CSS was imported, `.pane/bundle.css` once every step passes), `lint` and `types` beside it, each language's checkers over its own files (an import in `ui/` outside `react`, `@taji/plugin`, `@taji/plugin/chart`, `@taji/plugin/kit`, the packages its `package.json` declares and their paths, and its own files and `.css` sheets refused at its line), then `plugin_check`'s `manifest`, `hello`, `rows`, `determinism`, `prefix` and `read`, strict, on the kernel's fixtures overlaid with its own; a source (`[grants.net]` hosts or `[sign_in]`) runs `manifest` and `hello` alone, a pane with no `[process]` `manifest` alone; then `expected`, each `expected/<case>/` of a backend or a source read once on the case's own `fixtures/` or `bodies/` and held to its `answer.json`. 200 `PluginWritten`, `report` the check's lines and diagnostics, `added` the hosts it reaches that the version that last started did not, none where it starts nothing, `expected_changed` a sentence naming each case it changed or dropped against the head's; files equal to the head's, but on a re-base, are not checked, store nothing and answer the head, `report: null`. A seat refused after the store answers its refusal, the version stored and the one seated before serving, with `expected_changed` where there is any. Framed `changed plugins`. 400 `bad_args` (a note past 1 KiB, past 96 files or 1 MiB of text, a path absolute, climbing with `..`, named twice or under another file, no `taji-plugin.toml`); 409 `manifest` (a path one part of which, case folded, is a tool's own file (`pyproject.toml`, `ty.toml`, `ruff.toml`, `.ruff.toml`, `uv.toml`, `biome.json`, `biome.jsonc`, `.biome.json`, `.biome.jsonc`, `tsconfig.json`, `jsconfig.json`, `bunfig.toml`, `.npmrc`, `.env`) or the kernel's (`requirements.lock`, `bun.lock`, `bun.lockb`, `node_modules`, `.pane`), or a packed pane's `ui/index.js` or `ui/index.css`; a manifest that does not parse, names another id, holds what written code may not have (`written::admit`: no `[process.python]` or `[process.bun]` and no `[[ui.panes]]`, a verb, an indicator, a field (`[[kernel.fields]]`), a node path holding `{`, `desk_records`, `notices`, `[grants] desks`, a skill, a helper (`[[sidecars]]`), a child (`[process.children]`), `[process] start = "boot"`, a menu item, a pane without `ui/plugin.tsx`, a layer drawn by its own renderer or a shader, `[[link]]` without `[sign_in]`, `[sign_in] posts`, a core product in `[[sources]]`, a wildcard or an address among its hosts, a first-party, built, `TAJI_PLUGINS` or installed plugin's id or one this Taji's package's `plugins/` holds, a `package.json` off its rules or under `[process.python]` with no pane, or beside a pane declaring `react`, `react-dom` or an `@taji/` package), or breaks a rule a seat holds); 409 `busy` while another act on `<id>` runs; 409 `base {head}` for a `base` that is not its head, `null` for none; 422 `check {fix, report}` for a check that fails, `reason` `<step>: <why>`, a lint or type error's naming its file and line; 503 `network` where a lay or resolve cannot reach its registry, `<id> needs the network once, to lay <what>: <host> could not be reached. Nothing was stored.`; 500 `checker` where a checker cannot be laid or run, or, with the sandbox gate's sentence, where a lay or resolve must run and this host's sandbox refuses a process with a proxy, which each such run is (P2); each of those three stores nothing and leaves no directory; 502 `start`; 500 `io` |
//! | `POST /verb/plugins/<id>/edit` | `PluginEdit`: `edits`, each `{file, old, new}`, applied in order to the files of the head `base` names, each `old` occurring exactly once in its file as the edits before it left it, then those files written as `write` writes them, on `base`: all or none. `write`'s answers, its 409 `busy` before any edit applies; 400 `edit {index, found}` for the first edit whose `old` does not occur exactly once, `found` 0 (also for a file the head does not hold) or 2 (two places or more), and 400 `bad_args` for a note past 1 KiB, or for the first edit that makes the files' text past 1 MiB, nothing written; 409 `base {head}` for a `base` that is not its head, `null` for none |
//! | `POST /verb/plugins/<id>/check` | `PluginCheck`: `files` checked as `write` checks them on `<id>`'s head, in `<state dir>/plugins/<id>/check-<random>/`, removed after; nothing is stored, nothing seated, and `<id>`'s products read as they did. 200 `PluginChecked`, `ok` whether a write of them would pass, `report` the check's lines and diagnostics. `write`'s 400 `bad_args`, 409 `manifest` and `busy`, 500 `checker` and 503 `network` |
//! | `POST /verb/plugins/<id>/provisional` | `TsxPane`, on the `page` token by hand alone (a view's Eject; the plain one 403 `hand`): a pane drafted in one call, floating until kept (I2; `written::provisional`). Its manifest is implied (`[[ui.panes]]` `<id>.pane` labelled `title`, `[grants] reads`, `[ui] trades` where `trades`, `package.json` for `packages`), its files laid in `<state dir>/plugins/<id>/check-<random>/` and bundled by Taji's Bun with no checker, `packages` resolved and laid first where any; seated with no record (its `GET /read/plugins` row `written.head` `null`), in place of one drafted under `<id>` before. With `desk`, the connection then opens it on that Desk as `add_pane {kind, provisional: true}` does, the answer's id in `pane_ids` (its refusal answered, the draft left seated); an answer there already showing the draft is focused instead, and its frame seats the new bundle with its declared state. `layout/keep` on that answer, on the `page` token by hand alone too, checks it has room to dock, then sends the draft's files as `plugins/<id>/write {base: null}`, checked in full and stored `@1`, which takes the draft's seat (its refusal answered, the answer left floating), then docks it; the last answer showing a draft ending, closed, swept, past the eighth or with its Desk, dismisses it (once a `keep` of it under way is refused). 200 `ProvisionalPane`. `write`'s 400 `bad_args`, 409 `manifest` (also for a written plugin's id) and `busy`, 500 `checker` and 503 `network`; 422 `check {fix, report}` where the bundle failed, nothing left; 409 `claim` |
//! | `POST /verb/plugins/<id>/dismiss` | `Nothing`: `<id>`'s draft (`provisional`) unseated and its directory removed, `<state dir>/plugins/<id>/` with it where nothing else is there, and each answer showing it ended; nothing recorded. 200 `Changed`, `node` `plugins`. 404 `not_found` where no draft floats under `<id>`; 409 `busy` while its `keep` is checked |
//! | `POST /verb/plugins/<id>/seat` | `PluginSeat`, on the `page` token by hand alone (its gate refuses the plain one 403 `hand`; a framed plugin holds no token, and a plugin's in-page UI shares the window's): the written plugin's version `version` seated in place of the one serving, no stored row changed, its process started once while the plugin is enabled, and `follow` recorded: `false` pins it, a later write storing and answering `seated: null`. 200 `Plugin`, its `GET /read/plugins` row, framed `changed plugins`. 404 `version` for a version it does not hold; 409 `manifest` (its files not those its write stored, or a manifest a write refuses now), `claim`; 502 `start`; 500 `io` |
//! | `GET /read/plugins/<id>/versions` | 200 `PluginVersions`, a written plugin's versions, oldest first, each `from` the `<other>@<n>` its `write {from}` took its files from and `expected_changed` as its write told it. 404 `not_found` for an id no written plugin holds |
//! | `GET /read/plugins/<id>/upstream` | 200 `PluginUpstream`: the Taji pane a written plugin was forked from (`{id, title, from, now, diverged}`, as its `GET /read/plugins` row's `written.upstream`, off its newest version taken from the pane), and `changed`, each file `{path, was, now}` whose text in that version differs from the pane's now, its id filled (`null` for a side that lacks it; empty while not `diverged`). 404 `not_found` for an id no written plugin holds, or one not forked from a Taji pane |
//! | `GET /read/plugins/<id>/<n>/files` | 200 `PluginFiles`: version `<n>`'s files as written, and the lock the kernel resolved for them. 404 `version` for a version it does not hold; 500 `io` |
//! | `GET /read/plugins/<id>/health` | 200 `PluginHealth` (`crate::written::health`), any plugin Taji runs: `state` `off` (disabled, or not seated), `starting` (seated, its process not past its hello), `live` (its process past its hello, or, a plugin with no process of its own, seated, whatever its sidecars' rows hold), `waiting` (its `[sign_in]` key not typed) or `fault` (its process off or exited, its start failed, or its version no longer loads); `processes`, one row per program it runs, `main` its own process's (none for a compiled-in plugin), `window` the faults Taji's window caught in a written plugin's panes (`POST /verb/ui/pane_fault`), where its seated version declares panes, its log tail empty, `sidecar:<name>` each `[[sidecars]]` row's, `child:<k>` 16 of the children its process asked for (each still running, then the newest that ended), `strategy:<desk>/<name>` each of its strategies Taji started as an armed child, from its first start (no fault while it runs; `exit` as it restarts; `start` where its program changed or its sandbox would not start it; `off` at its fifth exit in 10 minutes, until you resume it), each holding since Taji started its newest 32 `faults`, of every version seated, oldest first (`{at_utc, where, kind, message, line, column, version}`, `kind` `throw` (a read's refusal holding `at`, or a pane's throw: `where` its file, `line`, `column`), `exit`, `ceiling`, `start`, `network` (a start whose environment could not be laid, its registry not reached: the write's sentence), `rows` (an answer or push refused off its columns: `where` the product), `stale` or `off` (a sidecar or an armed child off after its fifth exit in 10 minutes, the sentence saying what starts it again), `version` the written version, `null` for any other plugin), and the newest 50 lines of its log, oldest first, `null` but to the `local` and `sheet` tokens save a written plugin's `main`; `rows` each of its products' `{last_utc, count, rejected}`, none for a plugin with no process. Framed `changed plugins/<id>/health` at each fault, each start of its process or of an armed child of its, and its disable, and a written plugin's at each seat too, each followed by `changed desk/<id>/layout` for every Desk; a log line or a row served frames nothing. 404 `not_found` for an id no plugin Taji runs holds |
//! | a plugin's verb, `<its route>` | the plugin's own answer: 200 for a verb whose `answers` is `direct`, 202 `{"node"}` for `changes`, the outcome framed `changed` there; 403 `{"error": "plugin_disabled", "plugin", "reason"}` while its plugin's `enabled` is false, 400 `bad_args` for a body that is neither empty nor a JSON object and 404 `no_node` "no node at desk/<id>" for a `{desk}` binding the kernel's Desk list does not hold, before any handler runs; a handler's refusal answers its own status `{"error", "reason", "plugin"}`. The bridge derives one tool per verb that has a `name`, named that, off `GET /read/plugins`; a verb with none is a route with no tool |
//! | anything else | 404 |
//!
//! HTTP/1.1 hand-parsed over [`std::net::TcpListener`] rather than a server
//! crate: the workspace declares no HTTP server dependency (the root `Cargo.toml`'s
//! stadium line), and one connection carrying one request needs no runtime — a
//! std thread per connection is the whole concurrency model. Loopback plus a
//! per-run token from `<state dir>/wire-token`, and no keep-alive.

mod agent;
pub mod agents;
pub mod answers;
pub mod app;
pub mod approvals;
pub mod book;
pub mod cache;
pub mod calendar;
mod capture;
pub mod carry;
pub mod channels;
pub mod code;
mod compare;
pub mod coverage;
pub mod data;
pub mod events;
mod examples;
mod held;
pub mod limits;
mod markup;
pub mod options;
pub(crate) mod plugin_feed;
pub mod plugin_ui;
mod provisional;
pub mod register;
pub mod remote;
pub mod routes;
mod sealed;
pub mod seasonals;
pub mod series;
pub mod settings;
pub mod sounds;
pub mod strategies;
pub mod sums;
pub(crate) mod titles;
pub mod voice;
pub mod wakes;
pub mod watches;
pub(crate) mod ws;

pub use code::Code;

pub use held::{EXIT_WAIT, Held, waits_out_a_flight};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};

use hmac::{Hmac, KeyInit, Mac};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sha2::Sha256;
use taji_brokerage::intent::{NetPrice, OrderKind, Side, Trail};
use taji_brokerage::order::Leg;
use taji_brokerage::supervisor::{Judge, On, Predicate};
use taji_brokerage::{DataProduct, ExerciseAction, InstrumentClass, Subject};
use taji_chart_objects::{AgentCommand, IngestRejection, ingest_chart_command};
use taji_pane_layout::persist::{DeskMeta, PaneKindRecord};
use taji_pane_layout::{Axis, ChartStyle, Note, Scale};
use taji_plugin::vendor::Seat;
use taji_plugin::{LinkEnv, Scope, SignInKind};
use taji_trading::route::{AssetFacts, Capable, Refusal, Route, RouteIntent, RouteRow};
use taji_trading::slippage::Sample;
use taji_trading::{
    Actor, Claim, Draft, DraftPatch, Exec, ExitAt, ExitKind, ExitPair, ExitUnit, Field, Known,
    PairAsk, PaneRef, TifChip, TradingModel, ladder, order_legs,
};
use taji_types::DeskId;
use uuid::Uuid;

use crate::agent_dispatch::DispatchOutcome;
use crate::badge::{Signal, Sourced, badge};
use crate::desks_dir::{self, WriteError};
use crate::entitlements::prefer::Over;
use crate::expected::IndicatorAnswer;
use crate::plugin::NodeRead;
use crate::plugin::readiness::World;
use crate::stock_panes::PropsWrite;
use crate::trading::stakes;
use crate::tree::{ChartIndex, TradingNode, Tree, changed_tail};
use crate::watches::Said;
use data::bad_ask;
use routes::Gate;
use taji_trading::unescape;

/// The largest body a verb may carry. A draft is a hundred bytes and a
/// Agent question's images (`agent/prompt`) 10 MiB as base64; the cap is
/// there so a wrong `Content-Length` cannot ask for an allocation.
pub(crate) const MAX_BODY: usize = 16 * 1024 * 1024;
/// The largest head, request line and headers together: past it, 431.
const MAX_HEAD: usize = 64 * 1024;

/// One request, read off one connection. `path` keeps its query.
#[derive(Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: Vec<u8>,
    /// `x-taji-token`, which must be this run's.
    pub token: Option<String>,
    /// Who asks: the token's scope, set where [`connection`] resolves it
    /// (`Agent`, the one approvals hold, until then); an in-process
    /// request's is the scope it asks as.
    pub scope: Scope,
    /// Whether the token is the by-hand one ([`Tokens::scope`]); an
    /// in-process request's is `false`, but a strategy's arm or resume
    /// your approval sends, on the agent's scope, which no token holds by hand.
    pub hand: bool,
    /// `x-taji-nonce`: on `POST /app/token` the web UI's page's, which buys
    /// this run's token once ([`app::Ui::exchange`]); on any other request
    /// with no token of this run's, a client's challenge ([`Tokens::proof`]).
    pub nonce: Option<String>,
    /// `Origin`, `Upgrade` and `Sec-WebSocket-Key`: a socket upgrade's ([`ws`]).
    pub origin: Option<String>,
    pub upgrade: Option<String>,
    pub ws_key: Option<String>,
    /// `Accept-Encoding`, which [`app::packed`] reads for a bundle file's precompressed copy.
    pub accept_encoding: Option<String>,
    /// `x-taji-chat`, the tag a panel chat's MCP bridge sends
    /// ([`crate::agent::Agent::tagged`]): a status, never a grant, so no admission reads it.
    pub chat: Option<String>,
    /// `x-taji-client`, what an outside MCP client calls itself ([`events::ClientRef::told`]): a label, never a grant.
    pub client: Option<events::ClientRef>,
    /// The chat `chat` names ([`crate::agent::Agent::tagged`]), resolved once by [`connection`]: a status, never a grant.
    pub by: Option<crate::agent::ChatRef>,
    /// The request `by` is answering, resolved beside it before anything waits: a status, never a grant.
    pub asked: Option<Asked>,
    /// The seated plugin whose pane asks, from `x-taji-pane`, which the
    /// window's host sends on a frame's verb; [`connection`] resolves it on
    /// the `page` token alone. A request carrying it is never by hand ([`by_hand`]).
    pub pane: Option<PaneRef>,
}

/// The request a chat's act is part of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The chat's session.
    pub session: String,
    /// The turn's id, its `prompt` frame's `request` ([`crate::agent::Agent::request_of`]).
    pub request: Uuid,
}

/// The in-process `POST` that files its body, a line in words, under its
/// `asked` request's Stays: no row of [`routes::CORE`], so no client reaches it.
pub(crate) const STAYS: &str = "/verb/agent/requests/stay";

/// What each request to a chat's agent changed (`GET /read/agent/requests`).
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct AgentRequests {
    /// Oldest first.
    pub rows: Vec<crate::requests::Request>,
}

/// One request's changes to take back, or to put again.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakingBack {
    /// The request's id, as `GET /read/agent/requests` and its `prompt` frame carry it.
    pub request: Uuid,
    /// `true` puts back what an undo of it took; absent `false`.
    #[serde(default)]
    pub redo: bool,
}

/// Its route alone: the token, the body and a query are secrets a log line must not hold.
impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let route = self.path.split('?').next().unwrap_or_default();
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("path", &route)
            .finish_non_exhaustive()
    }
}

/// One answer, written back and the connection closed.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
    /// The answer given later ([`awaited`], a link ceremony's commit): the
    /// connection thread blocks on it, and the app never waits.
    pub pending: Option<Arc<Mutex<mpsc::Receiver<Reply>>>>,
    /// Each Desk custom, written plugin version or process plugin whose figure
    /// this answer serves: the agent token's 2xx marks them where its connection settles it.
    pub served: Vec<Served>,
    /// Whose words a reply carries, each once in first-heard order ([`Self::stamp`]),
    /// said as `x-taji-untrusted` ([`DataOrigin::field`]s joined `, `).
    pub data_origin: Vec<DataOrigin>,
}

/// Text a reply carries that the kernel did not write, stamped off the route
/// that served it alone: a plugin sets nothing about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataOrigin {
    /// A core `get/<product>` whose answer has a text column a vendor filled.
    Vendor { product: String },
    /// A plugin's node, verb or `get/<id>.<product>`, or an answer serving its figure.
    Plugin { id: String },
    /// A Desk's own words: `DESK.md`, its notes and documents, its list.
    Desk,
}

impl DataOrigin {
    /// The `x-taji-untrusted` value: `vendor; source=<product>`,
    /// `plugin; source=<id>` or `desk`.
    #[must_use]
    pub fn field(&self) -> String {
        match self {
            Self::Vendor { product } => format!("vendor; source={product}"),
            Self::Plugin { id } => format!("plugin; source={id}"),
            Self::Desk => "desk".into(),
        }
    }
}

/// What an answer served that the agent's next order names
/// ([`agents::Agents::mark`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Served {
    /// A Desk custom's `name@N`, on its Desk.
    Desk(DeskId, String),
    /// A written plugin version's `<id>@N`, and its hosts as
    /// [`crate::badge::reach`] words them when it served.
    Written { name: String, reach: Option<String> },
    /// A process plugin's id, whose node or Desk summary key the answer
    /// holds, and whether this build shipped it.
    Plugin { id: String, shipped: bool },
}

impl Served {
    /// Whether `other` names the same custom or version, whatever it reached.
    #[must_use]
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Desk(desk, name), Self::Desk(other_desk, other_name)) => {
                desk == other_desk && name == other_name
            }
            (Self::Written { name, .. }, Self::Written { name: other, .. }) => name == other,
            (Self::Plugin { id, .. }, Self::Plugin { id: other, .. }) => id == other,
            _ => false,
        }
    }
}

impl From<answers::Refusal> for Reply {
    fn from(refused: answers::Refusal) -> Self {
        Self::refusal(refused.error, refused.reason)
    }
}

impl Reply {
    /// `origins` added to [`Self::data_origin`], each one it lacks.
    pub fn stamp(&mut self, origins: impl IntoIterator<Item = DataOrigin>) {
        for origin in origins {
            if !self.data_origin.contains(&origin) {
                self.data_origin.push(origin);
            }
        }
    }

    /// [`Self::stamp`] with each id as a plugin's.
    pub fn stamp_plugins<S: Into<String>>(&mut self, ids: impl IntoIterator<Item = S>) {
        self.stamp(
            ids.into_iter()
                .map(|id| DataOrigin::Plugin { id: id.into() }),
        );
    }

    #[must_use]
    pub fn json(status: u16, value: &Value) -> Self {
        Self::of(status, value)
    }

    /// 204, no body.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            status: 204,
            content_type: "application/json",
            body: Vec::new(),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        }
    }

    /// `answer` as JSON: a typed answer ([`answers::TYPED`]) or a tree node.
    #[must_use]
    pub fn of<T: serde::Serialize>(status: u16, answer: &T) -> Self {
        Self {
            status,
            content_type: "application/json",
            body: serde_json::to_vec(answer).expect("an answer prints"),
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        }
    }

    /// This answer serving `names`, Desk customs of `desk`.
    #[must_use]
    pub fn serving(mut self, desk: DeskId, names: impl IntoIterator<Item = String>) -> Self {
        self.served
            .extend(names.into_iter().map(|name| Served::Desk(desk, name)));
        self
    }

    /// The one refusal body, answered with `error`'s status: `reason` the
    /// words that say what to change.
    #[must_use]
    pub fn refusal(error: Code, reason: impl std::fmt::Display) -> Self {
        Self::refusal_with(error, reason, json!({}))
    }

    /// A refusal's `reason`; empty for any other answer.
    #[must_use]
    pub fn reason(&self) -> String {
        (serde_json::from_slice::<Value>(&self.body).ok())
            .and_then(|body| Some(body.get("reason")?.as_str()?.to_owned()))
            .unwrap_or_default()
    }

    /// [`Self::refusal`] with the fields of `more` beside `error` and `reason`.
    #[must_use]
    pub fn refusal_with(error: Code, reason: impl std::fmt::Display, more: Value) -> Self {
        let mut body = json!({ "error": error, "reason": reason.to_string() });
        if let (Some(body), Value::Object(more)) = (body.as_object_mut(), more) {
            body.extend(more);
        }
        Self::json(error.status(), &body)
    }

    /// The answer `pending` receives, which the connection thread waits on.
    #[must_use]
    pub fn later(pending: mpsc::Receiver<Reply>) -> Self {
        Self {
            pending: Some(Arc::new(Mutex::new(pending))),
            ..Reply::json(202, &Value::Null)
        }
    }

    /// This answer, or the one it is waiting on. Blocks: the connection
    /// thread's to call, never the app's.
    #[must_use]
    pub fn settled(self) -> Self {
        match self.pending {
            Some(pending) => pending
                .lock()
                .map_or(None, |answer| answer.recv().ok())
                .unwrap_or_else(|| Reply::refusal(Code::NoAnswer, "the work answered nothing")),
            None => self,
        }
    }
}

/// What a plain verb answers: the node it acted on.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Changed {
    /// The path of the node the verb acted on.
    pub node: String,
    /// The `/ws/live` number of the last frame the verb sent, absent where it sent none: a frame at or past it covers the change.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u64")]
    pub seq: Option<u64>,
}

/// What a describe read answers: the node in one line.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Line {
    /// The node described in one line.
    pub line: String,
}

/// What a read of any node answers: its body, whose type that node's own route declares.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Node(pub Value);

/// Another route's answer, relayed as that route gave it: its own row declares its type.
#[derive(schemars::JsonSchema)]
pub struct Relayed(pub Value);

/// What a layout verb answers: the node, the panes the apply returned, and what a view on one lacks.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Panes {
    /// The path of the node the verb acted on.
    pub node: String,
    /// The layout's panes in slot order for `set_layout`, the new pane for `add_pane`, the pane answered for `popup`, empty otherwise.
    pub pane_ids: Vec<u32>,
    /// For `add_pane`, `set_kind` and `popup`, each part with no data of the `taji.view` their pane holds; empty where every part has its data, for another kind and for any other verb.
    pub short: Vec<crate::stock_panes::ShortPart>,
}

impl Changed {
    #[must_use]
    pub fn at(node: impl Into<String>) -> Self {
        Self {
            node: node.into(),
            seq: None,
        }
    }

    #[must_use]
    pub fn sequenced(self, seq: u64) -> Self {
        Self {
            seq: Some(seq),
            ..self
        }
    }
}

impl From<Changed> for Value {
    fn from(changed: Changed) -> Self {
        to_wire(changed)
    }
}

/// A typed answer as the wire value it prints: a derived `Serialize` of
/// strings, numbers and maps keyed by strings cannot fail.
pub fn to_wire(answer: impl serde::Serialize) -> Value {
    serde_json::to_value(answer).expect("a typed answer prints")
}

/// Hand `work` to `spawn` and answer with what it answers, once it has: the
/// app returns at once and the connection thread waits ([`Reply::settled`]).
pub(crate) fn awaited(
    spawn: &Spawn<'_>,
    work: impl Future<Output = Reply> + Send + 'static,
) -> Reply {
    let (answer, pending) = mpsc::sync_channel(1);
    spawn(Box::pin(async move {
        let _ = answer.send(work.await);
    }));
    Reply::later(pending)
}

/// Where an async verb's work goes: the app's tokio handle, a test's runtime.
/// The wire owns no runtime and the app never blocks on the venue — a verb
/// that reaches it is handed to `spawn` and answered 202, or, for those that
/// answer in the venue's words (`preview`, `exercise`, `cancel_all`) or once
/// an order is journaled (the order doors, a close), [`awaited`] on the
/// connection thread.
pub type Spawn<'a> = dyn Fn(Pin<Box<dyn Future<Output = ()> + Send>>) + 'a;

/// What a node's verbs answer: `None` for a word the node does not know,
/// `Ok(status)` for the node it acted on, `Err` for the refusal.
type Acted = Option<Result<u16, Reply>>;

/// What the apply seam did with a chart tool: applied it, with the `seq` of
/// the last `/ws/live` frame it sent, or started the history load a range
/// behind the loaded extent needs — which lands on `/ws/live` as
/// `…/chart/view`.
pub enum Charted {
    Applied(DispatchOutcome, u64),
    Loading,
}

/// Whether a `set_visible_range` over `[from, to]` loads history
/// before applying, for a pane whose loaded bars span `[first, last]`: it
/// starts behind them and ends inside them.
#[must_use]
pub fn loads_history(first: i64, last: i64, from: i64, to: i64) -> bool {
    from < first && to <= last
}

/// Where a chart verb applies: the app's own [`App::apply_chart_command`], the
/// same seam the agent's tool calls enter. The wire holds no chart state.
/// `Err` is the answer itself: the rejection through [`refused`], or a 409.
///
/// [`App::apply_chart_command`]: ../../taji/struct.App.html
pub type Chart<'a> = dyn FnMut(AgentCommand) -> Result<Charted, Reply> + 'a;

/// Where a layout verb applies: the app's own pane-plan path
/// ([`App::dispatch_agent_pane`], the seam the agent's pane tools take). `Ok`
/// is the applied result's pane ids and [`Panes::short`], `Err` the plan's or
/// the apply's refusal in the engine's own words.
///
/// [`App::dispatch_agent_pane`]: ../../taji/struct.App.html
pub type Layout<'a> = dyn FnMut(DeskId, AgentCommand) -> Result<Laid, String> + 'a;

/// A layout verb's pane ids and [`Panes::short`].
pub type Laid = (Vec<u32>, Vec<crate::stock_panes::ShortPart>);

pub use book::Stage;

/// What the app itself is asked for: the verbs whose subject is a Desk or
/// the window, not a node under the tree. The wire parses and validates; the
/// app acts.
#[derive(Debug, Clone, PartialEq)]
pub enum AppVerb {
    /// Cmd+Z on the Desk's chart, or ⌘⇧Z with `redo`.
    Undo {
        desk: DeskId,
        redo: bool,
    },
    /// What each request to an agent changed ([`crate::requests`]).
    Requests,
    /// One request's changes taken back, or with `redo` put again.
    TakeBack {
        request: Uuid,
        redo: bool,
    },
    /// ⌘W on one pane by id, whoever opened it; an answer ends.
    ClosePane {
        desk: DeskId,
        pane: taji_chart::PaneId,
    },
    /// An answer docked as `add_pane` places a pane.
    Keep {
        desk: DeskId,
        keeping: PaneKeeping,
    },
    /// Whether [`AppVerb::Keep`] would dock it now, nothing changed.
    Keepable {
        desk: DeskId,
        keeping: PaneKeeping,
    },
    /// A playbook run's `add_pane` in the place of the answer it opened before
    /// ([`crate::playbooks::Add`]).
    Succeed {
        desk: DeskId,
        pane: taji_chart::PaneId,
        by: Value,
        /// As [`AppVerb::PlaybookRun`]'s.
        chat: Option<String>,
    },
    /// A plugin's draft unseated and removed, every answer showing it ended.
    DismissDraft {
        id: String,
    },
    /// A docked pane's or an answer's props, whole or edited, on `scope`'s token.
    SetProps {
        desk: DeskId,
        pane: taji_chart::PaneId,
        write: PropsWrite,
        scope: Scope,
        /// As [`AppVerb::PlaybookRun`]'s.
        chat: Option<String>,
    },
    /// The active layout's pane-sync toggles.
    SetSync {
        desk: DeskId,
        patch: SyncPatch,
    },
    /// One pane's link group; `None` leaves it.
    SetLink {
        desk: DeskId,
        pane: taji_chart::PaneId,
        link: Option<taji_pane_layout::Link>,
    },
    /// One chart pane's view picks; an absent one keeps its value, `box:
    /// Some(None)` returns to the ATR box. `pane` absent is the Desk's chart
    /// pane.
    SetView {
        desk: DeskId,
        pane: Option<u32>,
        scale: Option<Scale>,
        style: Option<ChartStyle>,
        box_size: Option<Option<f64>>,
        compare: Option<Vec<taji_brokerage::Subject>>,
        profile: Option<bool>,
        legs: Option<bool>,
        panes: Option<Vec<taji_pane_layout::ViewPane>>,
        invert: Option<bool>,
        ratio: Option<Option<f64>>,
        axis: Option<Axis>,
        /// The settings' fields to set, checked against them.
        settings: Option<serde_json::Map<String, Value>>,
        link: Option<Option<taji_pane_layout::Link>>,
        adjust_dividends: Option<bool>,
        session: Option<taji_brokerage::EquitySession>,
    },
    /// The window's plot width in px for one chart pane and its default
    /// frame's px a bar. `pane` absent is the Desk's chart pane.
    SetWidth {
        desk: DeskId,
        pane: Option<u32>,
        width: f64,
        spacing: f64,
    },
    /// One pane's or answer's provider pin; `None` the hub's ranking. `pane`
    /// absent is the Desk's chart pane.
    SetProvider {
        desk: DeskId,
        pane: Option<u32>,
        provider: Option<taji_brokerage::ProviderId>,
    },
    NewDesk {
        name: String,
        instructions: Option<String>,
        founded: Founded,
        dry: bool,
    },
    /// The Desks' order, each once.
    DeskOrder {
        ids: Vec<DeskId>,
    },
    /// `DESK.md` or `documents/<name>`, whole.
    Write {
        desk: DeskId,
        file: String,
        body: String,
    },
    Switch {
        desk: DeskId,
    },
    Rename {
        desk: DeskId,
        name: String,
    },
    Delete {
        desk: DeskId,
    },
    Note {
        desk: DeskId,
        author: String,
        text: String,
    },
    /// An agent's Rust indicator, checked and stored as its next version.
    IndicatorWrite {
        desk: DeskId,
        name: String,
        source: String,
        note: String,
        expected: Option<Vec<IndicatorAnswer>>,
    },
    /// A Desk custom's version seated ([`crate::customs::seat`]).
    IndicatorSeat {
        desk: DeskId,
        name: String,
        version: u32,
    },
    /// [`Self::IndicatorWrite`]'s compile and check, nothing stored.
    IndicatorCheck {
        desk: DeskId,
        source: String,
        name: Option<String>,
        expected: Option<Vec<IndicatorAnswer>>,
    },
    /// Two sets of values compared ([`crate::indicators::compare::answer`]).
    IndicatorCompare {
        desk: DeskId,
        ask: Box<crate::indicators::compare::IndicatorCompare>,
    },
    /// Draw a registered `series:<name>` column on a pane, as an indicator.
    SeriesAdd {
        desk: DeskId,
        pane_id: u32,
        dataset: String,
        column: Option<String>,
    },
    SeriesRemove {
        desk: DeskId,
        id: taji_chart_objects::ObjectId,
    },
    /// A level or an instant the Desk watches, each fire a note.
    /// Its `add` body, read on the Desk ([`crate::watches::holder`]).
    WatchAdd {
        desk: DeskId,
        body: Box<crate::watches::AlertSpec>,
    },
    /// `patch`'s members over the watch, which restarts it.
    WatchEdit {
        desk: DeskId,
        id: Uuid,
        patch: Box<crate::watches::AlertSpec>,
    },
    WatchPause {
        desk: DeskId,
        id: Uuid,
    },
    WatchRemove {
        desk: DeskId,
        id: Uuid,
    },
    /// [`crate::watches::clone`]'s copies, added.
    WatchClone {
        desk: DeskId,
        ids: Vec<Uuid>,
    },
    /// The fires [`crate::watches::mark_read`] marks read.
    WatchRead {
        desk: DeskId,
        ids: Option<Vec<Uuid>>,
        at_utc: Option<i64>,
    },
    /// Every fire dropped, [`crate::watches::clear_log`].
    WatchClearLog {
        desk: DeskId,
    },
    /// A playbook run ([`crate::playbooks::run`]).
    PlaybookRun {
        desk: DeskId,
        run: Box<crate::playbooks::Asked>,
        /// The request's `x-taji-chat`, which the view the run opens records; the kernel fills it.
        chat: Option<String>,
        /// The request that asked the run, which the view it opens is part of.
        asked: Option<Asked>,
    },
    /// A playbook saved on the Desk ([`crate::playbooks::write`]).
    PlaybookWrite {
        desk: DeskId,
        written: Box<crate::playbooks::Written>,
    },
    /// A saved playbook's version seated ([`crate::playbooks::seat`]).
    PlaybookSeat {
        desk: DeskId,
        playbook: String,
        version: u32,
    },
    /// A study started ([`crate::study::runs::Runs::start`]).
    StudyRun {
        desk: DeskId,
        spec: Box<crate::study::Spec>,
    },
    StudyCancel {
        desk: DeskId,
        id: Uuid,
    },
    /// A playbook's table stopped ([`crate::study::runs::Runs::cancel_table`]).
    TableCancel {
        desk: DeskId,
        id: Uuid,
    },
    /// A study as it stands, or with no `id` every study of the Desk, each
    /// `path` study's `today` read afresh ([`crate::study::runs::today`]).
    StudyRead {
        desk: DeskId,
        id: Option<Uuid>,
    },
    /// The Desk read back as a recipe ([`crate::recipe::of`]).
    RecipeRead {
        desk: DeskId,
    },
    /// Each pane of the Desk's active layout judged ([`crate::recipe::pane_states`]).
    PaneStates {
        desk: DeskId,
    },
    /// An edit of the Desk's watchlists.
    Watchlist {
        desk: DeskId,
        edit: crate::watchlist::Edit,
    },
    SymbolNotes {
        desk: DeskId,
        edit: crate::symbol_notes::Edit,
    },
    /// A new layout, made active: one chart pane on the desk's symbol, then
    /// `arrangement`, a `set_layout` input, applied to it on `scope`'s token.
    LayoutAdd {
        desk: DeskId,
        name: Option<String>,
        arrangement: Option<Value>,
        scope: Scope,
    },
    LayoutPick {
        desk: DeskId,
        id: u32,
    },
    LayoutRename {
        desk: DeskId,
        id: u32,
        name: String,
    },
    LayoutRemove {
        desk: DeskId,
        id: u32,
    },
    /// The desk's layouts' strip order, each once.
    LayoutOrder {
        desk: DeskId,
        ids: Vec<u32>,
    },
    /// A copy of the active layout, made active.
    LayoutCopy {
        desk: DeskId,
        name: Option<String>,
    },
    DisplayTz(jiff::tz::TimeZone),
    Stage(Stage),
    /// The user's settled crosshair (`None` off every plot) and selection,
    /// as the window posts it.
    Cursor {
        desk: DeskId,
        pane: u32,
        time: Option<i64>,
        price: Option<f64>,
        selection: Vec<String>,
    },
    /// The agent's mark on a pane; `pane` `None` is the Desk's chart pane.
    Point {
        desk: DeskId,
        pane: Option<u32>,
        time: i64,
        price: f64,
        label: Option<String>,
    },
    Unpoint,
    /// The agent's takeaway over `desk`, bounds checked; its panes are the app's to check.
    Takeaway {
        desk: DeskId,
        ask: TakeawayAsk,
        /// The request's `by`; the kernel fills it.
        chat: Option<crate::agent::ChatRef>,
    },
    /// `desk`'s takeaway cleared, only if its `at_utc` is `at_utc` where given;
    /// no `desk` clears every one.
    Untakeaway {
        desk: Option<DeskId>,
        at_utc: Option<i64>,
    },
    /// `desk`'s takeaway, all members empty with none.
    TakeawayRead {
        desk: DeskId,
    },
    /// The tools an agent read for `desk`, bounds checked.
    Sources {
        desk: DeskId,
        ask: ToolSourcesAsk,
        /// The request's `by`; the kernel fills it.
        chat: Option<crate::agent::ChatRef>,
    },
    Unsources,
    /// Write the active Desk's recording to `dir`, as the quit path writes
    /// it. Absolute — the wire refuses a relative one.
    Snapshot {
        dir: std::path::PathBuf,
    },
    /// Write a report under `<state dir>/reports/`, the tree's recording in
    /// it ([`crate::report::write`]).
    Report(crate::report::Report),
    /// `stop_exits`: the person agreed to stop what `busy` reads held.
    Quit {
        stop_exits: bool,
    },
    /// A window's `/ws/live` closed: its indicator previews revert.
    Gone {
        client: String,
    },
    Link(LinkVerb),
    /// A strategy's arm form, or its arm.
    Strategy(strategies::Asked),
    /// Every strategy (`GET /read/strategies`).
    Strategies,
}

/// What the `link` node is asked to do: open this device's vault, or hand it a
/// credential. Above every Desk — the vault and the key belong to the
/// device, not to one Desk.
#[derive(Clone, PartialEq)]
pub enum LinkVerb {
    /// Seal the vault under `password` (minted when `None`) and, with
    /// `device`, a slot the kernel asks the device for. The answer shows the
    /// password once and never again.
    Mint {
        password: Option<String>,
        device: bool,
    },
    Unlock {
        password: String,
    },
    Lock,
    /// Every credential on this device goes, so a fresh mint can be offered.
    Forget,
    /// Re-seal every record under a new password, once `current`, the backup
    /// password, proves the caller may. The old one stops working at the next
    /// unlock, and this run keeps the vault open.
    Rekey {
        current: Option<String>,
        password: String,
    },
    /// Whether `password`, the backup password, opens the open vault: nothing
    /// written, the lock clock untouched.
    Prove {
        password: Option<String>,
    },
    /// The absolute TTL from an unlock: `Some(TTL_HOURS)` on, `None` off.
    Ttl {
        hours: Option<u64>,
    },
    /// The device slot: the kernel asks the device itself, so its secret
    /// never rides the wire. Enrolling takes the backup `password`: the device
    /// alone never changes who can open the vault.
    UnlockDevice,
    EnrollDevice {
        password: Option<String>,
    },
    /// On a venue that is already linked this replaces the credential — the
    /// rotation, which is the same act as the first link. Another venue is a
    /// second link beside it: one process holds every account it can bind.
    /// `typed` is empty only for a Gateway found on this machine.
    Venue {
        venue: taji_types::Venue,
        env: taji_trading::Env,
        typed: Typed,
    },
    /// Sign in to the venue in a browser, on a loopback listener this process
    /// owns, as the user's own API key and secret. Neither ever crosses back.
    VenueOauth {
        venue: taji_types::Venue,
        /// `None` with `secret` where the venue bounds a sign-in's life: the
        /// sealed record's own key, secret and callback sign in again.
        key: Option<String>,
        secret: Option<String>,
        /// The callback the user registered with their app, where the venue
        /// takes theirs; `None` is the venue's default.
        callback: Option<String>,
        /// A refresh token the user already holds, where the venue takes one:
        /// the sign-in page is skipped.
        refresh_token: Option<String>,
    },
    /// A process plugin's `[sign_in]` in a browser, as [`Self::VenueOauth`],
    /// as the user's own app.
    PluginOauth {
        provider: taji_brokerage::ProviderId,
        client_id: String,
        client_secret: String,
    },
    /// The address bar's URL after a sign-in whose loopback page never
    /// loaded, handed to the sign-in in flight.
    VenueRedirect {
        url: String,
    },
    /// A public client's browser sign-in: the kernel registers its client.
    VenueStart {
        venue: taji_types::Venue,
    },
    /// Ends the link in flight `cancelled`.
    VenueCancel,
    /// The venue's key leaves the vault, that env's record alone when `env`
    /// names one, and the arms that read it go down with it.
    VenueUnlink {
        venue: taji_types::Venue,
        env: Option<taji_trading::Env>,
    },
    /// Probe the stored credential again, for the plan tier it answers with.
    VenueRedetect,
    /// A bars provider's key into the vault. It touches no venue and no arm.
    DataLink {
        provider: taji_brokerage::ProviderId,
        key: String,
    },
    DataUnlink {
        provider: taji_brokerage::ProviderId,
    },
    /// The provider's source starts again where its `down` says why. It touches no credential.
    DataReopen {
        provider: taji_brokerage::ProviderId,
    },
    /// The provider's option is switched off, then its source forgets the sign-in the option keeps.
    DataSignOut {
        provider: taji_brokerage::ProviderId,
        option: &'static str,
    },
    /// The device's default data budget, USD, which a metered link needs first.
    DataBudget {
        usd: Decimal,
    },
    /// What the user reads an account as. A name, not a binding: nothing routes
    /// by an alias, so this reaches no venue and no vault.
    AccountAlias {
        id: String,
        alias: String,
    },
    /// The standing answer to "which account, which provider", per class or,
    /// for `data`, per data product.
    /// `value` is `intelligent` or a handle for `orders`, a list of words for
    /// `data`; whether each is linked and capable is the operation's own
    /// check. `kind: routing` has no class and `value` `auto` or `explicit`.
    Prefer {
        kind: String,
        class: Option<Over>,
        value: serde_json::Value,
    },
    /// Whether the router may choose this live row for an order that names no
    /// account. The click is the consent; the agent's call waits for approval.
    AccountApprove {
        id: String,
        approved: bool,
    },
    /// Whether the agent's acts that can send an order on this row wait for
    /// the user's approval.
    AccountApprovals {
        id: String,
        on: bool,
    },
}

impl LinkVerb {
    /// Whether the link lock refuses it while a link is in flight: every
    /// credential verb; a name, a preference, an approval, the
    /// approvals switch, a reopen and the cancel itself never wait.
    #[must_use]
    pub fn locked(&self) -> bool {
        !matches!(
            self,
            Self::AccountAlias { .. }
                | Self::Prefer { .. }
                | Self::AccountApprove { .. }
                | Self::AccountApprovals { .. }
                | Self::DataBudget { .. }
                | Self::DataReopen { .. }
                | Self::DataSignOut { .. }
                | Self::Ttl { .. }
                | Self::VenueCancel
                | Self::VenueRedirect { .. }
        )
    }
}

/// The words a link typed, by name. Its `Debug` prints the names alone.
#[derive(Clone, PartialEq)]
pub struct Typed(pub Vec<(&'static str, String)>);

impl Typed {
    /// The word typed as `name`, if any.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        (self.0.iter())
            .find(|(typed, _)| *typed == name)
            .map(|(_, value)| value.as_str())
    }
}

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(name, _)| name))
            .finish()
    }
}

/// Redacted by construction, like `Credentials`: this rides inside an
/// [`AppVerb`], which derives `Debug`, so the password, the key and the token
/// must be unformattable rather than carefully-never-formatted.
impl std::fmt::Debug for LinkVerb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Mint { .. } => "LinkVerb::Mint(<redacted>)",
            Self::Unlock { .. } => "LinkVerb::Unlock(<redacted>)",
            Self::Lock => "LinkVerb::Lock",
            Self::Forget => "LinkVerb::Forget",
            Self::Rekey { .. } => "LinkVerb::Rekey(<redacted>)",
            Self::Prove { .. } => "LinkVerb::Prove(<redacted>)",
            Self::Ttl { .. } => "LinkVerb::Ttl",
            Self::UnlockDevice => "LinkVerb::UnlockDevice",
            Self::EnrollDevice { .. } => "LinkVerb::EnrollDevice(<redacted>)",
            Self::Venue { .. } => "LinkVerb::Venue(<redacted>)",
            Self::VenueOauth { .. } => "LinkVerb::VenueOauth",
            Self::PluginOauth { .. } => "LinkVerb::PluginOauth(<redacted>)",
            Self::VenueRedirect { .. } => "LinkVerb::VenueRedirect(<redacted>)",
            Self::VenueStart { .. } => "LinkVerb::VenueStart",
            Self::VenueCancel => "LinkVerb::VenueCancel",
            Self::VenueUnlink { .. } => "LinkVerb::VenueUnlink",
            Self::VenueRedetect => "LinkVerb::VenueRedetect",
            Self::DataLink { .. } => "LinkVerb::DataLink(<redacted>)",
            Self::DataUnlink { .. } => "LinkVerb::DataUnlink",
            Self::DataReopen { .. } => "LinkVerb::DataReopen",
            Self::DataSignOut { .. } => "LinkVerb::DataSignOut",
            Self::DataBudget { .. } => "LinkVerb::DataBudget",
            Self::AccountAlias { .. } => "LinkVerb::AccountAlias",
            Self::Prefer { .. } => "LinkVerb::Prefer",
            Self::AccountApprove { .. } => "LinkVerb::AccountApprove",
            Self::AccountApprovals { .. } => "LinkVerb::AccountApprovals",
        })
    }
}

/// Where an app verb lands: the app's own `App::wire_verb`. `Ok` is the body
/// the client is answered 200 with, `Err` the answer itself — a Desk the list
/// does not hold is the app's 404, not the wire's.
pub type App<'a> = dyn FnMut(AppVerb) -> Result<Value, Reply> + 'a;

/// Any Desk's tree, built on demand: the app's own `App::tree_of`. `None` is a
/// Desk the list does not hold. A read under `desk/<id>` that is not the
/// active id is answered off this instead of off the active tree.
pub type DeskTree<'a> = dyn Fn(DeskId) -> Option<Tree> + 'a;

/// The seams a verb reaches the app through: the apply paths and where async
/// work goes. One request enters at most one of them.
pub struct WireCtx<'a> {
    pub spawn: &'a Spawn<'a>,
    pub chart: &'a mut Chart<'a>,
    pub layout: &'a mut Layout<'a>,
    pub app: &'a mut App<'a>,
    /// Every plugin's verbs and nodes, dispatched before the core's.
    pub plugins: &'a crate::plugin::Registry,
    /// The installed plugins, which `plugins/{install,enable,disable,uninstall}` and `plugins/index` reach.
    pub installed: &'a std::sync::Arc<crate::install::Installed>,
}

/// A Desk's score for `desks?q=`, its listing, its text and the (label, text) pairs scored.
type Ranked<'a> = (usize, &'a DeskListing, String, Vec<(String, String)>);

/// One Desk as the list reads it, and as `desks?q=` ranks it.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DeskRow {
    /// The Desk's id.
    pub id: String,
    /// The name the user gave it, `null` until one is given.
    pub name: Option<String>,
    /// When it was made, UTC seconds.
    pub created_at: i64,
    /// Its last genuine activity, UTC seconds.
    pub last_active: i64,
    /// Whether it is the Desk the window shows.
    pub active: bool,
    /// How many notes it holds.
    pub notes: usize,
    /// What `desks?q=` scored it: 3 per query word in its name, 1 per query word in `DESK.md`, in its document names, in its notes and in each text a plugin searches on it; absent from the unranked list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<usize>,
    /// `DESK.md`'s first non-empty line, 200 chars at most; absent from the unranked list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_line: Option<String>,
    /// Any key a plugin's search names, its words, on a ranked row; never one of the row's own keys.
    #[serde(flatten)]
    pub found: std::collections::BTreeMap<String, String>,
}

/// The Desks the list holds, in its own order, or those `desks?q=` ranks best first.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Desks(pub Vec<DeskRow>);

/// One Desk as the list reads it.
pub struct DeskListing {
    pub meta: DeskMeta,
    /// The Desk's directory, which `desks?q=` reads `DESK.md` and the document
    /// names from; `None` with none.
    pub path: Option<std::path::PathBuf>,
    pub notes: Vec<Note>,
}

/// The window's own state, `ui`.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct WindowState {
    /// The IANA zone the window shows times in.
    pub display_tz: String,
    /// Which accounts its Book and ticket show; `paper` at every launch.
    pub stage: Stage,
    /// The Windows update this machine lacks to confine a process plugin or
    /// Python source, which it refuses until then; `null` wherever it has it,
    /// always off Windows.
    pub floor: Option<FloorGap>,
}

/// What a Windows machine below the sandbox's floor needs.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct FloorGap {
    /// What it needs, as a refused plugin's `no sandbox: needs …` says it.
    pub needs: String,
    /// The update that carries it, `KB5120998`.
    pub update: String,
    /// That update's article.
    pub url: String,
}

/// Where the user's crosshair rests and what they selected, as the window last posted it: every member `null` until it posts one, always headless, and once its Desk is deleted. Never recorded.
#[derive(Clone, Default, serde::Serialize, schemars::JsonSchema)]
pub struct Crosshair {
    /// The Desk's id.
    pub desk: Option<String>,
    /// The pane the pointer last rested on.
    pub pane: Option<u32>,
    /// The bar's `t`, UTC seconds; `null` off every plot.
    pub time: Option<i64>,
    /// The price under the crosshair; `null` off every plot.
    pub price: Option<f64>,
    /// The ids of the selected chart objects.
    pub selection: Option<Vec<String>>,
    /// When it was posted, UTC seconds.
    pub at_utc: Option<i64>,
}

/// The mark the agent asked the window to draw, at that bar and price for 30 s after `at_utc`: every member `null` until one is posted, once cleared, or once its Desk is deleted. Never recorded.
#[derive(Clone, Default, serde::Serialize, schemars::JsonSchema)]
pub struct Pointer {
    /// The Desk's id.
    pub desk: Option<String>,
    /// The pane it is drawn on.
    pub pane: Option<u32>,
    /// The bar's time, UTC seconds.
    pub time: Option<i64>,
    /// The price pointed at.
    pub price: Option<f64>,
    /// What the mark says.
    pub label: Option<String>,
    /// When it was posted, UTC seconds.
    pub at_utc: Option<i64>,
}

/// The agent's takeaway over a Desk: a headline and facts, each fact pointing at the panes or chart levels it is about. Every member null or [] until one is posted, once cleared, or once its Desk is deleted. Never recorded.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, schemars::JsonSchema)]
pub struct Takeaway {
    /// The Desk's id.
    pub desk: Option<String>,
    /// `**…**` marks the words to accent; no other markdown.
    pub headline: Option<String>,
    /// A few words on what it weighed: "14 inputs · 3 matter".
    pub tally: Option<String>,
    /// What it found, in order.
    pub facts: Vec<TakeawayFact>,
    /// What it weighed and set aside.
    pub aside: Option<TakeawayAside>,
    /// The line the card closes on.
    pub next: Option<String>,
    /// Follow-ups the user can press, each sent as their message to `chat`; `[]` for none.
    pub asks: Vec<String>,
    /// The chat that posted it (its bridge's `x-taji-chat`), or the chat its Desk moved to from that one (`taji new`, a flow's hand-off); `null` for any other poster. A status, never a grant.
    pub chat: Option<crate::agent::ChatRef>,
    /// The panes the answer is about: with any, every other pane dims but those a fact points into.
    pub spotlight: Vec<u32>,
    /// When it was posted, UTC seconds.
    pub at_utc: Option<i64>,
}

/// One fact of a takeaway: a label, a value and what it points at, drawn as a row of the card or as a note beside its anchor.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeawayFact {
    /// The chip's colour.
    #[serde(default)]
    pub tone: TakeawayTone,
    /// At most 24 characters.
    #[schemars(length(max = 24))]
    pub label: String,
    /// At most 80 characters; the first word is bold, `**…**` accents.
    #[schemars(length(max = 80))]
    pub value: String,
    /// At most 3 panes or levels it points at.
    #[serde(default)]
    #[schemars(length(max = 3))]
    pub to: Vec<TakeawayAnchor>,
    /// Drawn as a note pinned beside its first anchor instead of a row in the card; needs a `to`.
    #[serde(default)]
    pub note: bool,
    /// At most 4 bars compared under the fact.
    #[serde(default)]
    #[schemars(length(max = 4))]
    pub bars: Vec<TakeawayBar>,
    /// An illustrative shape drawn on its note; only on a note.
    #[serde(default)]
    pub sketch: Option<TakeawaySketch>,
}

/// One bar of a fact's comparison: `hits` of `of` cases, drawn as a share.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeawayBar {
    /// The bar's colour.
    #[serde(default)]
    pub tone: TakeawayTone,
    /// At most 24 characters.
    #[schemars(length(max = 24))]
    pub label: String,
    /// The cases that did, at most `of`.
    pub hits: u32,
    /// The cases counted.
    #[schemars(range(min = 1))]
    pub of: u32,
}

/// An illustrative shape drawn on a note, not market data: drawn to no scale, its numbers never read as figures. The window marks an interior high with a sell arrow and an interior low with a buy arrow.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeawaySketch {
    /// Its values, left to right.
    #[schemars(length(min = 2, max = 24))]
    pub path: Vec<f64>,
    /// A level on the same scale, drawn dashed in the fact's tone.
    #[serde(default)]
    pub level: Option<f64>,
}

/// A pane of the takeaway's Desk, or with `price` a level a pane marks (`pane.anchor`): a chart's, or a profile's; or with `row` one of its rows.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeawayAnchor {
    /// A pane id of the Desk's layout grid.
    pub pane: u32,
    /// A price level that pane marks, ringed where it meets its price axis.
    #[serde(default)]
    pub price: Option<f64>,
    /// The pane's row whose `data-row` is this, ringed; at most 40 characters, not with `price`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 40))]
    pub row: Option<String>,
}

/// What the takeaway weighed and set aside.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeawayAside {
    /// At most 4, each at most 24 characters.
    #[schemars(length(max = 4), inner(length(max = 24)))]
    pub items: Vec<String>,
    /// Why they were set aside, at most 120 characters.
    #[schemars(length(max = 120))]
    pub why: String,
}

/// A fact chip's colour; `ink` by default.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum TakeawayTone {
    Accent,
    Up,
    Down,
    #[default]
    Ink,
}

/// `ask` held as a takeaway on its Desk, `now` its `at_utc`; 404 `pane` for a spotlit or anchored pane `is_pane` refuses, or a `price` anchor's pane `is_chart` refuses.
pub fn takeaway_of(
    ask: TakeawayAsk,
    chat: Option<crate::agent::ChatRef>,
    is_pane: impl Fn(u32) -> bool,
    is_chart: impl Fn(u32) -> bool,
    now: i64,
) -> Result<Takeaway, Reply> {
    let anchors = ask.facts.iter().flat_map(|fact| &fact.to);
    for pane in ask
        .spotlight
        .iter()
        .copied()
        .chain(anchors.clone().map(|to| to.pane))
    {
        if !is_pane(pane) {
            return Err(Reply::refusal(Code::Pane, format!("no pane {pane}")));
        }
    }
    if let Some(to) = anchors
        .clone()
        .find(|to| to.price.is_some() && !is_chart(to.pane))
    {
        return Err(Reply::refusal(
            Code::Pane,
            format!("pane {} is no chart pane", to.pane),
        ));
    }
    Ok(Takeaway {
        desk: ask.desk,
        headline: ask.headline,
        tally: ask.tally,
        facts: ask.facts,
        aside: ask.aside,
        next: ask.next,
        asks: ask.asks,
        chat,
        spotlight: ask.spotlight,
        at_utc: Some(now),
    })
}

/// The agent's takeaways, each Desk's own (`desk/<id>/takeaway`); `ui/takeaway`
/// is the newest of them.
#[derive(Debug, Clone, Default)]
pub struct Takeaways {
    pub(crate) desks: BTreeMap<DeskId, Takeaway>,
}

impl Takeaways {
    /// The newest held, by `at_utc` then Desk id; unset with none.
    pub fn newest(&self) -> Takeaway {
        (self.desks.iter())
            .max_by_key(|(desk, takeaway)| (takeaway.at_utc, **desk))
            .map(|(_, takeaway)| takeaway.clone())
            .unwrap_or_default()
    }

    pub fn of(&self, desk: DeskId) -> Takeaway {
        self.desks.get(&desk).cloned().unwrap_or_default()
    }

    /// Runs `change` over the Desks' takeaways and answers the paths it
    /// moved, `ui/takeaway` first where the newest changed.
    fn moving(
        &mut self,
        change: impl FnOnce(&mut BTreeMap<DeskId, Takeaway>) -> Vec<String>,
    ) -> Vec<String> {
        let newest = self.newest();
        let moved = change(&mut self.desks);
        (self.newest() != newest)
            .then(|| "ui/takeaway".to_string())
            .into_iter()
            .chain(moved)
            .collect()
    }

    /// Holds `takeaway` as `desk`'s; answers the paths it moved.
    pub fn post(&mut self, desk: DeskId, takeaway: Takeaway) -> Vec<String> {
        self.moving(|desks| {
            desks.insert(desk, takeaway);
            vec![format!("desk/{desk}/takeaway")]
        })
    }

    /// Clears `desk`'s where its `at_utc` is `at_utc` (any with `None`); no
    /// `desk` clears every one. Answers the paths it moved.
    pub fn clear(&mut self, desk: Option<DeskId>, at_utc: Option<i64>) -> Vec<String> {
        self.moving(|desks| {
            let Some(desk) = desk else {
                return (std::mem::take(desks).into_keys())
                    .map(|desk| format!("desk/{desk}/takeaway"))
                    .collect();
            };
            if !(desks.get(&desk))
                .is_some_and(|held| at_utc.is_none_or(|at| held.at_utc == Some(at)))
            {
                return Vec::new();
            }
            desks.remove(&desk);
            vec![format!("desk/{desk}/takeaway")]
        })
    }

    /// Each held takeaway chat `left` posted named `chat`, the chat its Desk
    /// was renewed onto, so its asks follow the Desk; answers the paths it moved.
    pub fn rechat(&mut self, left: &str, chat: &crate::agent::ChatRef) -> Vec<String> {
        self.moving(|desks| {
            let mut moved = Vec::new();
            for (desk, takeaway) in desks {
                if (takeaway.chat.as_ref()).is_some_and(|by| by.session == left) {
                    takeaway.chat = Some(chat.clone());
                    moved.push(format!("desk/{desk}/takeaway"));
                }
            }
            moved
        })
    }

    /// Drops a deleted Desk's; answers whether `ui/takeaway` moved.
    fn forget(&mut self, desk: DeskId) -> bool {
        let newest = self.newest();
        self.desks.remove(&desk);
        self.newest() != newest
    }
}

/// The tools an agent read for a Desk: one card per tool, its picture one of the posting chat's question's images.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub struct ToolSources {
    /// The Desk's id.
    pub desk: Option<String>,
    /// In the order read.
    pub items: Vec<ToolSource>,
    /// The chat that posted it (its bridge's `x-taji-chat`); `null` for any other poster. A status, never a grant.
    pub chat: Option<crate::agent::ChatRef>,
    /// When it was posted, UTC seconds.
    pub at_utc: Option<i64>,
}

/// One tool read.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolSource {
    /// The tool as the user knows it, 1 to 40 characters, not blank: `TradingView`.
    #[schemars(length(max = 40))]
    pub name: String,
    /// Its picture: an index, 0 to 5, into the images of the posting chat's last question; `null` for a tool known from words alone.
    #[serde(default)]
    pub image: Option<u8>,
    /// What it found there, 1 to 3, each 1 to 40 characters, not blank: `Chart layout · 14 parts`.
    #[schemars(length(min = 1, max = 3), inner(length(max = 40)))]
    pub parts: Vec<String>,
}

/// What Quit would stop; each `[]` with none.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct Running {
    /// Each plugin's busy item, its plugin's id and `: ` first.
    pub running: Vec<String>,
    /// One line per exit, held order and walking chase Taji works itself,
    /// which stop until Taji is open again: `AAPL stop 182.50 on rh-main`.
    pub held: Vec<String>,
}

/// What a Desk's deletion takes above the Desk: its takeaway, `ui/cursor`,
/// `ui/point` and `ui/sources` where they name it, and `ui/takeaway` where it
/// moves. Answers the paths above the Desk it moved, for the caller to frame.
pub fn forget_desk(
    desk: DeskId,
    cursor: &mut Crosshair,
    point: &mut Pointer,
    takeaways: &mut Takeaways,
    sources: &mut ToolSources,
) -> Vec<&'static str> {
    let named = Some(desk.to_string());
    let mut cleared = Vec::new();
    if cursor.desk == named {
        *cursor = Crosshair::default();
        cleared.push("ui/cursor");
    }
    if point.desk == named {
        *point = Pointer::default();
        cleared.push("ui/point");
    }
    if takeaways.forget(desk) {
        cleared.push("ui/takeaway");
    }
    if sources.desk == named {
        *sources = ToolSources::default();
        cleared.push("ui/sources");
    }
    cleared
}

/// What `GET /` answers: the Desks and the active one's tree, the window,
/// what is linked, the accounts, the agent and the kernel's version.
// `RootSource::root_reply` writes it piece by piece, with no `Value` of the
// whole, so this type is its schema alone, held to those bytes by `conforms`.
#[derive(schemars::JsonSchema)]
pub struct Root {
    /// The active Desk's id, `null` with no Desk.
    pub active: Option<String>,
    pub desks: Desks,
    /// The window's own state.
    pub ui: WindowState,
    /// What is linked.
    pub link: crate::entitlements::link::Link,
    /// What history is reachable.
    pub data: data::Data,
    /// One node per bound account keyed by handle (`taji_sim` among them), each
    /// `{account, orders, draft, plans, capability, fills, ticket}` as its
    /// `read/trading/<acct>/<path>` answers; `null` with no book and never a
    /// default row (a client picks a handle off `link.accounts`).
    pub trading: Option<BTreeMap<String, Node>>,
    /// `GET /read/agent` less `hands`.
    pub agent: agents::AgentRegistration,
    /// The active Desk's whole tree, `null` with no Desk.
    pub desk: Option<Node>,
    /// This kernel's own (`taji::VERSION`), which every answer's head also
    /// carries as `x-taji-version`, beside the wire's as `x-taji-api`.
    pub version: String,
    /// A newer release while the update page names one (three dotted numbers
    /// compared as numbers; asked at boot and every 24 h, sending nothing about
    /// the user, and never under `TAJI_NO_UPDATE_CHECK=1`), else `null`; framed
    /// `changed update` when it moves and read alone at `GET /read/update`.
    pub update: Option<crate::update::Release>,
    /// As `GET /read/busy` reads it.
    pub busy: Running,
    /// As `GET /read/plugins` reads it, less its `details` and each pane kind's `props`.
    pub plugins: Vec<crate::plugin::listing::PluginSummary<'static>>,
    /// The keys this build's plugins add (`taji_plugin::Build::field`), never
    /// over a core key.
    #[schemars(flatten)]
    pub fields: BTreeMap<String, Value>,
}

/// The app level of the root: one tree is one Desk, and these are the things
/// a client needs that no Desk holds.
pub struct WireRoot {
    /// `None` with no Desk.
    pub active: Option<DeskId>,
    /// Every Desk the list holds, in its own order.
    pub desks: Vec<DeskListing>,
    pub ui: WindowState,
    pub cursor: Crosshair,
    pub point: Pointer,
    pub takeaway: Takeaway,
    pub sources: ToolSources,
    /// `{"vault", "venues", "accounts", "data"}` — what is linked, as
    /// [`entitlements::link::overlay`](crate::entitlements::link::overlay) reads
    /// it off the vault's state and the records.
    pub link: Value,
    /// What `get/bars` can answer from and what the hub is streaming, as
    /// [`data::node`] builds it. The bars themselves never come through here:
    /// that route is answered on the connection thread.
    pub data: data::Data,
    /// `trading/<account>/…`: every bound row's model with its ticket, or a
    /// snapshot boot's recording. `None` with no book.
    pub trading: Option<TradingNode>,
    /// As [`agents::Agents::registration`] reads it.
    pub agent: agents::AgentRegistration,
    /// The kernel's one: the comparisons `instruments/compare` keeps.
    pub agents: Arc<agents::Agents>,
    /// As [`Update::node`](crate::update::Update::node) reads it.
    pub update: Option<crate::update::Release>,
    /// As [`crate::plugin::Registry::busy`] reads it.
    pub busy: Running,
    /// As [`crate::install::listing`] reads it.
    pub plugins: crate::plugin::Plugins,
    /// Each plugin's manifest `about`, `(id, about)`, for `GET /read/data/panels`.
    pub abouts: Vec<(String, String)>,
    /// The indicator catalog plugins registered and the Desks' customs,
    /// which `catalog` and `desk/<id>/catalog` list.
    pub indicators: taji_indicators_host::IndicatorHost,
    /// The keys plugins add to the root (`taji_plugin::Build::field`).
    pub fields: Vec<(&'static str, Value)>,
    /// The plugins, whose pushed search texts `desks?q=` scores; `None`
    /// searches nothing but the Desks' own words.
    pub registry: Option<std::sync::Arc<crate::plugin::Registry>>,
}

/// What [`answer`] reads above the Desk: a [`WireRoot`] built whole, or a
/// source that builds each field the first time a route asks for it. The
/// getters are the fields; the reads over them are the provided methods, so
/// either source answers a route byte for byte alike.
pub trait RootSource {
    fn active(&self) -> Option<DeskId>;
    /// [`WireRoot::desks`].
    fn listings(&self) -> &[DeskListing];
    fn ui(&self) -> &WindowState;
    fn cursor(&self) -> &Crosshair;
    fn point(&self) -> &Pointer;
    fn takeaway(&self) -> &Takeaway;
    fn sources(&self) -> &ToolSources;
    fn link(&self) -> &Value;
    fn data(&self) -> &data::Data;
    fn trading(&self) -> Option<&TradingNode>;
    fn agent(&self) -> &agents::AgentRegistration;
    /// [`WireRoot::agents`].
    fn agents(&self) -> Arc<agents::Agents>;
    fn update(&self) -> Option<&crate::update::Release>;
    fn busy(&self) -> &Running;
    fn plugins(&self) -> &crate::plugin::Plugins;
    fn abouts(&self) -> &[(String, String)];
    fn indicators(&self) -> &taji_indicators_host::IndicatorHost;
    fn fields(&self) -> &[(&'static str, Value)];
    /// What every plugin pushed as search for the Desk `desk`, by its id
    /// (kept in the registry's `Said`, read through
    /// [`crate::plugin::Registry::searched`]), each row key with its words.
    fn searched(&self, desk: &str) -> (Vec<String>, Vec<(String, String)>);

    /// Where `GET /`'s answer went after its tree; a source that keeps no
    /// timing drops it.
    fn answered(&self, _body: crate::telemetry::BodyTiming) {}

    /// Each linked provider whose source is down
    /// ([`taji_trading::hub::Hub::downs`]); none with no hub.
    fn down(&self) -> Vec<taji_trading::hub::source::Down> {
        Vec::new()
    }

    /// The `name@N` of each Desk custom bound on the active Desk, which
    /// `GET /` serves; none where no chart computes.
    fn yours(&self) -> Vec<String> {
        Vec::new()
    }

    /// `GET /` — the app level with the active Desk's whole tree under it,
    /// `null` with no Desk.
    fn root(&self, tree: Option<&Tree>) -> Value {
        // These keys are re-listed in `root_reply`: a key added here is added there.
        let mut root = json!({
            "active": self.active().map(|id| id.to_string()),
            "desks": self.desks(),
            "ui": self.ui(),
            "link": self.link(),
            "data": self.data(),
            "trading": self.trading().map_or(Value::Null, TradingNode::value),
            "agent": self.agent(),
            "desk": tree.map(Tree::snapshot),
            "version": crate::VERSION,
            "update": self.update(),
            "busy": self.busy(),
            "plugins": self.plugin_summaries(),
        });
        // What plugins add to the root, never over a core key.
        if let Some(root) = root.as_object_mut() {
            for (key, value) in self.fields() {
                root.entry(*key).or_insert_with(|| value.clone());
            }
        }
        root
    }

    /// `GET /`'s reply: [`Self::root`]'s bytes, written off the fields and the
    /// tree with no [`Value`] of the whole between ([`Tree::snapshot_body`]),
    /// its split handed to [`Self::answered`].
    fn root_reply(&self, tree: Option<&Tree>) -> Reply {
        use crate::tree::Piece;
        let at = std::time::Instant::now();
        let fields = self.fields();
        // `root`'s keys, re-listed: a key added there is added here.
        let mut pieces = std::collections::BTreeMap::from([
            (
                "active",
                Piece::Owned(json!(self.active().map(|id| id.to_string()))),
            ),
            ("desks", Piece::Owned(self.desks())),
            ("ui", Piece::Owned(to_wire(self.ui()))),
            ("link", Piece::Ref(self.link())),
            ("data", Piece::Owned(to_wire(self.data()))),
            (
                "trading",
                Piece::Owned(self.trading().map_or(Value::Null, TradingNode::value)),
            ),
            ("agent", Piece::Owned(to_wire(self.agent()))),
            ("version", Piece::Owned(json!(crate::VERSION))),
            ("update", Piece::Owned(to_wire(self.update()))),
            ("busy", Piece::Owned(to_wire(self.busy()))),
            ("plugins", Piece::Owned(self.plugin_summaries())),
        ]);
        let fields_at = at.elapsed();
        let desk = tree.map(Tree::snapshot_body);
        let built = at.elapsed();
        pieces.insert(
            "desk",
            desk.map_or(Piece::Owned(Value::Null), |desk| {
                Piece::Write(Box::new(|out: &mut Vec<u8>| desk.write(out)))
            }),
        );
        for (key, value) in fields {
            pieces.entry(key).or_insert(Piece::Ref(value));
        }
        let mut body = Vec::new();
        crate::tree::write_object(&mut body, pieces);
        self.answered(crate::telemetry::BodyTiming::of(
            fields_at,
            built - fields_at,
            at.elapsed() - built,
        ));
        let reply = Reply {
            status: 200,
            content_type: "application/json",
            body,
            pending: None,
            served: Vec::new(),
            data_origin: Vec::new(),
        };
        match self.active() {
            Some(desk) => reply.serving(desk, self.yours()),
            None => reply,
        }
    }

    /// `GET /`'s `plugins`.
    fn plugin_summaries(&self) -> Value {
        to_wire(
            (self.plugins().0.iter())
                .map(crate::plugin::listing::PluginSummary::from)
                .collect::<Vec<_>>(),
        )
    }

    /// One row per Desk.
    fn desks(&self) -> Value {
        to_wire(Desks(
            self.listings().iter().map(|desk| self.row(desk)).collect(),
        ))
    }

    fn row(&self, desk: &DeskListing) -> DeskRow {
        DeskRow {
            id: desk.meta.id.to_string(),
            name: desk.meta.name.clone(),
            created_at: desk.meta.created_at,
            last_active: desk.meta.last_active.timestamp(),
            active: Some(desk.meta.id) == self.active(),
            notes: desk.notes.len(),
            score: None,
            first_line: None,
            found: BTreeMap::new(),
        }
    }

    /// `desks?q=`: the rows sharing a word with the query, best first, five at
    /// most. Each Desk's `DESK.md` and documents are read per request.
    fn ranked(&self, query: &str) -> Value {
        let q = query
            .split('&')
            .find_map(|pair| pair.strip_prefix("q="))
            .map(|q| unescape(&q.replace('+', " ")))
            .unwrap_or_default();
        let asked = words(&q);
        if asked.is_empty() {
            return self.desks();
        }
        let found = |text: &str| {
            let have = words(text);
            asked.iter().filter(|word| have.contains(*word)).count()
        };
        let mut rows: Vec<Ranked<'_>> = self
            .listings()
            .iter()
            .filter_map(|desk| {
                let (instructions, documents) = match desk.path.as_deref() {
                    Some(path) => (
                        desks_dir::read_instructions(path),
                        desks_dir::documents(path),
                    ),
                    None => (String::new(), Vec::new()),
                };
                let names: Vec<&str> = documents.iter().map(|(name, _, _)| name.as_str()).collect();
                let notes: Vec<&str> = desk.notes.iter().map(|note| note.text.as_str()).collect();
                // What the plugins search is read per request, as `DESK.md`
                // and the documents are: the listing carries none of it.
                let (texts, keyed) = self.searched(&desk.meta.id.to_string());
                let score = 3 * found(desk.meta.name.as_deref().unwrap_or_default())
                    + found(&instructions)
                    + found(&names.join(" "))
                    + found(&notes.join(" "))
                    + texts.iter().map(|text| found(text)).sum::<usize>();
                (score > 0).then(|| (score, desk, first_line(&instructions), keyed))
            })
            .collect();
        rows.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(b.1.meta.last_active.cmp(&a.1.meta.last_active))
        });
        to_wire(Desks(
            rows.into_iter()
                .take(5)
                .map(|(score, desk, first_line, keyed)| {
                    let row = DeskRow {
                        score: Some(score),
                        first_line: Some(first_line),
                        ..self.row(desk)
                    };
                    // `found` is flattened: a plugin's key never replaces the row's own.
                    let own = to_wire(&row);
                    let found = (keyed.into_iter())
                        .filter(|(key, _)| own.get(key).is_none())
                        .collect();
                    DeskRow { found, ..row }
                })
                .collect(),
        ))
    }

    /// `data/freshness`, the plans off the grants the hub wrote and the hub's
    /// metered-source probe off `link`.
    fn freshness(&self, class: Option<InstrumentClass>) -> coverage::Freshness {
        let link = self.link();
        let planned: Vec<taji_brokerage::ProviderId> = taji_trading::hub::capped()
            .into_iter()
            .map(|(p, _)| p)
            .filter(|p| link["data"][p.wire()]["tier"] == "plan")
            .collect();
        coverage::freshness(
            class,
            &crate::entitlements::link::data_providers(),
            &taji_trading::hub::grants::Grants::load(&taji_persist::state_dir()),
            &planned,
        )
    }

    /// `data/panels` off what this device links and its plans' grants.
    fn panels(&self) -> coverage::panels::Panels {
        coverage::panels::read(
            &crate::entitlements::link::data_providers(),
            &taji_trading::hub::grants::Grants::load(&taji_persist::state_dir()),
            self.abouts(),
        )
    }

    /// The app-level nodes, or `None` for a path that belongs to a tree.
    fn read(&self, node: &str) -> Option<Value> {
        match node {
            "desks" => Some(self.desks()),
            _ if node.starts_with("desks?") => Some(self.ranked(&node["desks?".len()..])),
            "ui" => Some(to_wire(self.ui())),
            "ui/cursor" => Some(to_wire(self.cursor())),
            "ui/point" => Some(to_wire(self.point())),
            "ui/takeaway" => Some(to_wire(self.takeaway())),
            "ui/sources" => Some(to_wire(self.sources())),
            "link" => Some(self.link().clone()),
            "data" => Some(to_wire(self.data())),
            "agent" => Some(to_wire(self.agent())),
            "update" => Some(to_wire(self.update())),
            "busy" => Some(to_wire(self.busy())),
            // The hub's own row set, for a client that watches what is
            // streaming rather than the whole node.
            "data/hub" => Some(to_wire(&self.data().hub)),
            // Is the feed up — one fold over those rows, for a client that
            // watches liveness rather than the upstreams themselves.
            "data/liveness" => Some(to_wire(
                data::liveness(&self.data().hub.0).with_down(&self.down()),
            )),
            "data/freshness" => Some(to_wire(self.freshness(None))),
            "data/panels" => Some(to_wire(self.panels())),
            _ if node.starts_with("data/freshness/") => Some(to_wire(self.freshness(Some(
                InstrumentClass::of_wire(&node["data/freshness/".len()..])?,
            )))),
            // One half of `link` alone, for a client that watches the vault
            // rather than the whole node; any other word is no node.
            "link/vault" | "link/venues" | "link/accounts" | "link/data" | "link/linking"
            | "link/last" => Some(self.link()[node.trim_start_matches("link/")].clone()),
            // Across accounts, so ahead of `trading/<acct>/…`: it answers off
            // the link rows with no book at all.
            _ if book::is_book(node) => book::read(node, self.link(), self.ui().stage, &|path| {
                self.trading()?.read(path)
            }),
            _ if node.starts_with("trading/") => {
                let trading = self.trading()?;
                trading
                    .read(node)
                    .or_else(|| trading.read(&venue_alias(trading, node)?))
            }
            _ => None,
        }
    }

    fn describe(&self, node: &str) -> Option<String> {
        match node {
            "desks" => Some(format!(
                "{} desks, active {}",
                self.listings().len(),
                self.listings()
                    .iter()
                    .find(|desk| Some(desk.meta.id) == self.active())
                    .map_or("none", |desk| desk
                        .meta
                        .name
                        .as_deref()
                        .unwrap_or("untitled")),
            )),
            "ui" => Some(format!(
                "{}, {}",
                self.ui().display_tz,
                self.ui().stage.word(),
            )),
            "ui/cursor" => {
                Some("where the user's crosshair rests and what they selected".to_string())
            }
            "ui/point" => Some("where the agent last pointed on the user's chart".to_string()),
            "ui/takeaway" => Some("the agent's newest takeaway, over any Desk".to_string()),
            "ui/sources" => Some("the tools the agent read for a Desk".to_string()),
            "link" => Some(link_line(self.link())),
            "data" => Some(data::line(self.data())),
            "data/hub" => Some(data::hub_line(&self.data().hub.0)),
            "data/liveness" => Some(data::liveness_line(&data::liveness(&self.data().hub.0))),
            "data/coverage" => Some(coverage::class_line(
                &crate::entitlements::link::data_providers(),
                &taji_trading::hub::grants::Grants::load(&taji_persist::state_dir()),
            )),
            "data/freshness" => Some(coverage::freshness_line(&self.freshness(None))),
            "data/panels" => Some(coverage::panels::line(&self.panels())),
            _ if book::is_book(node) => {
                book::describe(node, self.link(), self.ui().stage, &|path| {
                    self.trading()?.read(path)
                })
            }
            _ if node.starts_with("trading/") => self.trading()?.describe(node),
            _ => None,
        }
    }
}

impl RootSource for WireRoot {
    fn active(&self) -> Option<DeskId> {
        self.active
    }
    fn listings(&self) -> &[DeskListing] {
        &self.desks
    }
    fn ui(&self) -> &WindowState {
        &self.ui
    }
    fn cursor(&self) -> &Crosshair {
        &self.cursor
    }
    fn point(&self) -> &Pointer {
        &self.point
    }
    fn takeaway(&self) -> &Takeaway {
        &self.takeaway
    }
    fn sources(&self) -> &ToolSources {
        &self.sources
    }
    fn link(&self) -> &Value {
        &self.link
    }
    fn data(&self) -> &data::Data {
        &self.data
    }
    fn trading(&self) -> Option<&TradingNode> {
        self.trading.as_ref()
    }
    fn agent(&self) -> &agents::AgentRegistration {
        &self.agent
    }
    fn agents(&self) -> Arc<agents::Agents> {
        self.agents.clone()
    }
    fn update(&self) -> Option<&crate::update::Release> {
        self.update.as_ref()
    }
    fn busy(&self) -> &Running {
        &self.busy
    }
    fn plugins(&self) -> &crate::plugin::Plugins {
        &self.plugins
    }
    fn abouts(&self) -> &[(String, String)] {
        &self.abouts
    }
    fn indicators(&self) -> &taji_indicators_host::IndicatorHost {
        &self.indicators
    }
    fn fields(&self) -> &[(&'static str, Value)] {
        &self.fields
    }
    fn searched(&self, desk: &str) -> (Vec<String>, Vec<(String, String)>) {
        self.registry
            .as_ref()
            .map(|registry| registry.searched(desk))
            .unwrap_or_default()
    }
}

/// The active Desk's tree as [`answer`] reaches it: built, or built on the
/// first route that reads it. `None` with no Desk.
pub trait TreeSource {
    fn get(&self) -> Option<&Tree>;

    /// The active Desk's chart panes, which is all a chart verb reads of it:
    /// a source that can, answers it without building the tree.
    fn index(&self) -> Option<ChartIndex> {
        self.get().map(Tree::index)
    }
}

impl TreeSource for Option<&Tree> {
    fn get(&self) -> Option<&Tree> {
        *self
    }
}

/// A [`TreeSource`] that runs `build` on the first [`TreeSource::get`] and
/// never again, and answers [`TreeSource::index`] off `index`, building nothing.
pub struct LazyTree<F, I> {
    build: F,
    index: I,
    built: std::cell::OnceCell<Option<Tree>>,
}

impl<F: Fn() -> Option<Tree>, I: Fn() -> Option<ChartIndex>> LazyTree<F, I> {
    pub fn new(build: F, index: I) -> Self {
        Self {
            build,
            index,
            built: std::cell::OnceCell::new(),
        }
    }

    /// The tree once a route built it, `None` while none has.
    pub fn built(&self) -> Option<Option<&Tree>> {
        self.built.get().map(Option::as_ref)
    }
}

impl<F: Fn() -> Option<Tree>, I: Fn() -> Option<ChartIndex>> TreeSource for LazyTree<F, I> {
    fn get(&self) -> Option<&Tree> {
        self.built.get_or_init(&self.build).as_ref()
    }

    fn index(&self) -> Option<ChartIndex> {
        (self.index)()
    }
}

/// One request's view of its source: asked once at most, whichever route asks first.
struct Once<'a> {
    source: &'a dyn TreeSource,
    got: std::cell::OnceCell<Option<&'a Tree>>,
}

impl TreeSource for Once<'_> {
    fn get(&self) -> Option<&Tree> {
        *self.got.get_or_init(|| self.source.get())
    }

    fn index(&self) -> Option<ChartIndex> {
        match self.got.get() {
            Some(tree) => tree.map(Tree::index),
            None => self.source.index(),
        }
    }
}

/// Another Desk's tree when the path names one, else the active Desk's, asked only then.
struct Either<'a> {
    other: Option<&'a Tree>,
    active: &'a dyn TreeSource,
}

impl TreeSource for Either<'_> {
    fn get(&self) -> Option<&Tree> {
        self.other.or_else(|| self.active.get())
    }

    fn index(&self) -> Option<ChartIndex> {
        self.other.map(Tree::index).or_else(|| self.active.index())
    }
}

/// The tree a path can name: only a `desk/…` path is any tree's
/// ([`Tree::read`], `describe` and `unnamed_chart` answer nothing else).
fn desk_tree_of<'t>(tree: &'t dyn TreeSource, node: &str) -> Option<&'t Tree> {
    node.starts_with("desk/").then(|| tree.get())?
}

/// Whether a plugin may answer `node`: a `desk/<id>/…` path only for a Desk
/// in the stack, whose tree [`desk_tree_of`] finds.
fn in_stack(tree: &dyn TreeSource, node: &str) -> bool {
    node.strip_prefix("desk/").is_none_or(|rest| {
        desk_tree_of(tree, node).is_some_and(|tree| {
            rest.split(['/', '?']).next() == Some(tree.desk_id().to_string().as_str())
        })
    })
}

/// Lowercase runs of `[a-z0-9]`.
pub(crate) fn words(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// The first non-empty line, 200 chars at most.
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(200).collect())
        .unwrap_or_default()
}

/// `desk/<id>/indicators/<name>/versions` and `desk/<id>/playbooks/<playbook>/versions`:
/// a Desk custom's or saved playbook's versions. 404 for a Desk the stack does
/// not hold and for a name with no version, 409 `stateless`; `None` for any
/// other path.
fn desk_versions(root: &dyn RootSource, tree: &dyn TreeSource, node: &str) -> Option<Reply> {
    let [id, kind, name, "versions"] =
        node.strip_prefix("desk/")?.split('/').collect::<Vec<_>>()[..]
    else {
        return None;
    };
    let (named, word) = match kind {
        desks_dir::INDICATORS => (desks_dir::is_indicator_name(name), "indicator"),
        desks_dir::PLAYBOOKS => (desks_dir::is_segment(name), "playbook"),
        _ => return None,
    };
    let desk = DeskId(Uuid::parse_str(id).ok()?);
    let Some(tree) = tree.get().filter(|tree| tree.desk_id() == desk) else {
        return Some(no_node(node));
    };
    let Some(dir) = tree.dir() else {
        return Some(Reply::refusal(
            Code::Stateless,
            "the kernel holds no state directory",
        ));
    };
    let versions = named.then(|| match kind {
        desks_dir::INDICATORS => {
            crate::customs::versions(&root.indicators().customs, desk, dir, name)
        }
        _ => desks_dir::versions(&dir.join(kind).join(name), desks_dir::PLAYBOOK_FILES),
    });
    Some(match versions.filter(|held| !held.versions.is_empty()) {
        Some(versions) => Reply::of(200, &versions),
        None => Reply::refusal(Code::NotFound, format!("this desk holds no {word} {name}")),
    })
}

/// `desk/<id>/playbooks[/<playbook>]`: every shipped playbook, then those the
/// Desk saved, or the one `<playbook>` names, the Desk's first. 404 for a
/// Desk the stack does not hold and for no playbook of that id; `None` for
/// any other path, a run's read-back (`playbooks/runs/<run>`) among them.
fn desk_playbooks(
    tree: &dyn TreeSource,
    node: &str,
    plugins: &crate::plugin::Registry,
) -> Option<Reply> {
    let (id, tail) = node.strip_prefix("desk/")?.split_once('/')?;
    let desk = DeskId(Uuid::parse_str(id).ok()?);
    let playbook = match tail.strip_prefix("playbooks")? {
        "" => None,
        rest => {
            let playbook = rest.strip_prefix('/')?;
            if playbook.starts_with("runs/") {
                return None;
            }
            Some(playbook)
        }
    };
    let Some(tree) = tree.get().filter(|tree| tree.desk_id() == desk) else {
        return Some(no_node(node));
    };
    let world = World::now(plugins);
    Some(match playbook {
        None => Reply::of(200, &crate::playbooks::index(tree.dir(), &world)),
        Some(id) => crate::playbooks::one(tree.dir(), id, &world).map_or_else(
            || Reply::refusal(Code::NotFound, format!("no playbook {id}")),
            |one| Reply::of(200, &one),
        ),
    })
}

/// `catalog` and `desk/<id>/catalog`, each `?kind=&q=` ([`crate::catalog::Asked`]), or one
/// row, `catalog/<kind>/<id>` and `desk/<id>/catalog/<kind>/<part>`. A Desk's
/// adds its customs at their seated version, each in place of a registered
/// row of its name, then its saved playbooks, `yours`, after the rest, and badges each indicator and layer row off one scan of the studies stored
/// under its directory, `tree`'s (none held with no `tree`); its one row
/// resolves an indicator as `add_indicator` does, the Desk's custom first, by
/// `name` (its seated version) or `name@<N>`, which also carries its
/// `source` and `test`, a saved playbook's its file text and `null`. 404 for a Desk the list does not hold and for a row
/// none holds, 400 for a `kind` word that is none; `None` for any other path.
fn catalog_node(
    root: &dyn RootSource,
    node: &str,
    plugins: &crate::plugin::Registry,
    tree: Option<&dyn TreeSource>,
) -> Option<Result<CatalogNode, Reply>> {
    use crate::catalog::{
        Asked, Authored, CatalogRow, CatalogRows, Kind, Origin, Parts, custom_row, saved_playbook,
        saved_playbooks,
    };
    const MINE: &str = "My scripts";
    let (path, query) = crate::tree::split_query(node);
    let (desk, tail) = match path.strip_prefix("desk/") {
        Some(rest) => {
            let (id, tail) = rest.split_once('/')?;
            (Some(DeskId(Uuid::parse_str(id).ok()?)), tail)
        }
        None => (None, path),
    };
    let one = match tail.strip_prefix("catalog")? {
        "" => None,
        rest => Some(rest.strip_prefix('/')?),
    };
    if desk.is_some_and(|desk| !root.listings().iter().any(|l| l.meta.id == desk)) {
        return Some(Err(no_node(node)));
    }
    let host = root.indicators();
    let parts = Parts {
        host,
        registry: plugins,
        world: World::now(plugins),
    };
    let dir = desk.and_then(|desk| {
        let held = tree?.get().filter(|held| held.desk_id() == desk);
        held.and_then(Tree::dir)
    });
    let studies = dir.map(crate::study::runs::studies).unwrap_or_default();
    // A custom's row is its bare name; its badge is the version it was built
    // from, `pin`, else the one the name runs.
    let badged = |mut row: CatalogRow, pin: Option<String>| {
        let signal = match (&row.origin, &row.indicator) {
            _ if desk.is_none() => None,
            (Origin::Yours, Some(face)) => pin
                .or_else(|| Some(host.customs.current(desk, &face.name)?.definition()))
                .map(Signal::Custom),
            (Origin::Yours, None) => Some(Signal::Custom(row.id.clone())),
            (_, Some(face)) => Some(Signal::Indicator(face.name.clone())),
            (_, None) => None,
        };
        row.badge = signal.map(|signal| badge(&studies, &signal));
        row
    };
    let Some(one) = one else {
        let asked = match Asked::of(query) {
            Ok(asked) => asked,
            Err(why) => return Some(Err(Reply::refusal(Code::BadAsk, why))),
        };
        let mut rows = parts.rows(&asked.kinds);
        if let Some(desk) = desk {
            let own = host.customs.current_all(Some(desk));
            rows.retain(|row| {
                let name = row.indicator.as_ref().map(|face| face.name.as_str());
                !own.iter().any(|v| Some(v.name.as_str()) == name)
            });
            rows.extend(own.iter().filter_map(|v| custom_row(v, MINE)));
            if let (Some(dir), true) = (dir, asked.kinds.contains(&Kind::Playbook)) {
                rows.extend(saved_playbooks(dir, &parts.world));
            }
        }
        let rows = (asked.answer(rows).into_iter())
            .map(|row| badged(row, None))
            .collect();
        return Some(Ok(CatalogNode::All(CatalogRows { rows })));
    };
    let row = (one.split_once('/'))
        .and_then(|(kind, id)| Some((Kind::of(kind)?, id)))
        .and_then(|(kind, id)| {
            let own = desk.filter(|_| kind == Kind::Indicator);
            if let Some(version) = own.and_then(|desk| host.customs.resolve(Some(desk), id)) {
                let row = CatalogRow {
                    authored: Some(Authored {
                        source: version.source.to_string(),
                        expected: dir.map_or_else(Vec::new, |dir| {
                            let at = dir.join(desks_dir::INDICATORS).join(&version.name);
                            desks_dir::expected(&at, version.n)
                        }),
                    }),
                    ..custom_row(&version, MINE)?
                };
                return Some((row, Some(version.definition())));
            }
            let mine = dir.filter(|_| kind == Kind::Playbook);
            mine.and_then(|dir| saved_playbook(dir, id, &parts.world))
                .or_else(|| parts.one(kind, id))
                .map(|row| (row, None))
        });
    Some(
        row.map(|(row, pin)| CatalogNode::One(Box::new(badged(row, pin))))
            .ok_or_else(|| no_node(node)),
    )
}

/// What a catalog read answers: the rows, or one row.
enum CatalogNode {
    All(crate::catalog::CatalogRows),
    One(Box<crate::catalog::CatalogRow>),
}

impl CatalogNode {
    fn reply(&self) -> Reply {
        match self {
            Self::All(rows) => Reply::of(200, rows),
            Self::One(row) => Reply::of(200, row),
        }
    }

    /// The node in one line: the count of each kind, then of the Desk's own;
    /// a row, `<kind> <id> · <title>`, an indicator's or layer's then
    /// `· <pane> · <n> plots`.
    fn line(&self) -> String {
        use crate::catalog::{Kind, Origin};
        match self {
            Self::All(rows) => {
                let rows = &rows.rows;
                let mut said: Vec<String> = (Kind::ALL.iter())
                    .filter_map(|kind| {
                        let n = (rows.iter())
                            .filter(|r| r.kind == *kind && r.origin != Origin::Yours)
                            .count();
                        (n > 0).then(|| format!("{n} {}s", kind.word()))
                    })
                    .collect();
                let yours = rows.iter().filter(|r| r.origin == Origin::Yours).count();
                if yours > 0 {
                    said.push(format!("{yours} yours"));
                }
                if said.is_empty() {
                    "0 rows".into()
                } else {
                    said.join(", ")
                }
            }
            Self::One(row) => {
                let mut line = format!("{} {} · {}", row.kind.word(), row.id, row.title);
                if let Some(face) = &row.indicator {
                    line.push_str(&format!(
                        " · {} · {} plots",
                        face.pane.word(),
                        face.plots.len()
                    ));
                }
                line
            }
        }
    }
}

/// The `link` node in one line: the vault's state, then each bound account by
/// alias and arm, and `nothing linked` when no venue is. Never a token, a key
/// or a password.
fn link_line(link: &Value) -> String {
    let vault = format!("vault {}", link["vault"]["state"].as_str().unwrap_or("?"));
    let rows = link["accounts"].as_array().map_or_else(Vec::new, |rows| {
        rows.iter()
            .map(|row| {
                format!(
                    "{} {}{}",
                    row["alias"].as_str().unwrap_or("?"),
                    row["arm"].as_str().unwrap_or("?"),
                    if row["bound"] == Value::Bool(true) {
                        ""
                    } else {
                        " (unbound)"
                    },
                )
            })
            .collect()
    });
    if link["venues"]
        .as_object()
        .is_none_or(serde_json::Map::is_empty)
    {
        return format!("{vault} · nothing linked");
    }
    format!("{vault} · {}", rows.join(", "))
}

/// `/`, `/read`, `/describe` and `/verb` against one app and the tree of its
/// active Desk, `None` with no Desk. Pure but for the closures it is handed; a
/// read reaches only `desk_tree`, for a Desk that is not the active one, and
/// `app` for a study, whose `today` reads bars.
pub fn answer(
    root: &dyn RootSource,
    tree: &dyn TreeSource,
    desk_tree: &DeskTree<'_>,
    request: &Request,
    ctx: &mut WireCtx<'_>,
) -> Reply {
    let tree = &Once {
        source: tree,
        got: std::cell::OnceCell::new(),
    };
    let path = request.path.as_str();
    match request.method.as_str() {
        "GET" if path == "/" => {
            let tree = tree.get();
            let mut reply = root.root_reply(tree);
            let fields = root.fields();
            reply.stamp_plugins(root.plugins().0.iter().map(|plugin| plugin.id.clone()));
            reply.stamp_plugins(
                ctx.plugins
                    .field_owners("", |key| fields.iter().any(|(field, _)| *field == key)),
            );
            if tree.is_some() {
                reply.stamp([DataOrigin::Desk]);
            }
            reply
        }
        "GET" => {
            if let Some(node) = path.strip_prefix("/read/") {
                if let Some(rest) = node.strip_prefix("calendar/") {
                    return calendar::read(rest);
                }
                if node == "routes" {
                    let catalog = routes::catalog(ctx.plugins);
                    let mut reply = Reply::of(200, &catalog);
                    reply.stamp_plugins(catalog.rows.into_iter().filter_map(|row| row.plugin));
                    return reply;
                }
                if node == "openapi" {
                    return Reply::json(200, &answers::document(ctx.plugins));
                }
                if let Some(refused) = crate::tree::query_refusal(node) {
                    return refused;
                }
                if let Some(verb) = study_read(node)
                    .or_else(|| (node == "agent/requests").then_some(AppVerb::Requests))
                    .or_else(|| recipe_read(node))
                    .or_else(|| takeaway_read(node))
                    .or_else(|| strategies::read(node))
                {
                    return (ctx.app)(verb)
                        .map_or_else(|reply| reply, |body| Reply::of(200, &body));
                }
                let other = other_tree(root, node, desk_tree);
                let tree = &Either {
                    other: other.as_ref(),
                    active: tree,
                };
                if let Some(body) = catalog_node(root, node, ctx.plugins, Some(tree)) {
                    return body.map_or_else(|reply| reply, |body| body.reply());
                }
                if let Some(reply) = desk_versions(root, tree, node) {
                    return reply;
                }
                if let Some(reply) = desk_playbooks(tree, node, ctx.plugins) {
                    return reply;
                }
                if let Some(reply) = desk_badge(root, tree, node) {
                    return reply;
                }
                let states = &mut |desk| {
                    (ctx.app)(AppVerb::PaneStates { desk }).map(|states| {
                        serde_json::from_value(states).expect("the app answers its own states")
                    })
                };
                if let Some(reply) = desk_read(root, tree, node, ctx.plugins, ctx.installed, states)
                {
                    return reply;
                }
                if node == "plugins" {
                    let listing = crate::install::listing(ctx.plugins, ctx.installed);
                    let mut reply = Reply::of(200, &listing);
                    reply.stamp_plugins(listing.0.into_iter().map(|plugin| plugin.id));
                    return reply;
                }
                if let Some(reply) = written_read(node, request.scope, ctx.installed) {
                    return reply;
                }
                if node == "plugins/index" {
                    return ctx
                        .installed
                        .index(&crate::install::desks(root.listings(), root.indicators()))
                        .map_or_else(|r| r, |v| Reply::of(200, &v));
                }
                if node == "link/forms" {
                    return Reply::json(200, &crate::entitlements::forms::read(ctx.plugins));
                }
                let mut served = Vec::new();
                let mut computed = None;
                let plugins = ctx.plugins;
                let read = root
                    .read(node)
                    .or_else(|| {
                        let desk = desk_tree_of(tree, node)?;
                        let (body, yours) =
                            desk.read_serving(node, &|product| plugins.written(product))?;
                        served.extend(yours);
                        Some(body)
                    })
                    .map(|body| NodeRead::Ready(Ok(body)))
                    .or_else(|| {
                        in_stack(tree, node).then(|| {
                            computed = plugins.computed_by(node);
                            plugins.read(node)
                        })?
                    });
                served.extend(computed);
                match read {
                    None => not_bound(root, node).unwrap_or_else(|| missing(tree, node)),
                    Some(NodeRead::Ready(Ok(body))) => Reply {
                        served,
                        ..Reply::of(200, &Node(body))
                    },
                    Some(NodeRead::Ready(Err(refused))) => refused,
                    Some(NodeRead::Pulled(pull)) => awaited(ctx.spawn, async move {
                        pull.await.map_or_else(
                            |refused| refused,
                            |body| Reply {
                                served,
                                ..Reply::of(200, &Node(body))
                            },
                        )
                    }),
                }
            } else if let Some(node) = path.strip_prefix("/describe/") {
                if node == "plugins" {
                    return Reply::of(
                        200,
                        &Line {
                            line: ctx.plugins.line(),
                        },
                    );
                }
                // An order door describes itself by the shapes it takes.
                if node
                    .strip_prefix("trading/orders/")
                    .and_then(order_class)
                    .is_some()
                {
                    return Reply::of(200, &order_schema());
                }
                let other = other_tree(root, node, desk_tree);
                let tree = &Either {
                    other: other.as_ref(),
                    active: tree,
                };
                if let Some(body) = catalog_node(root, node, ctx.plugins, Some(tree)) {
                    return body.map_or_else(
                        |reply| reply,
                        |body| Reply::of(200, &Line { line: body.line() }),
                    );
                }
                root.describe(node)
                    .or_else(|| desk_tree_of(tree, node)?.describe(node))
                    .or_else(|| in_stack(tree, node).then(|| ctx.plugins.describe(node))?)
                    .map_or_else(
                        || not_bound(root, node).unwrap_or_else(|| missing(tree, node)),
                        |line| Reply::of(200, &Line { line }),
                    )
            } else {
                no_route()
            }
        }
        "POST" => match path.strip_prefix("/verb/") {
            Some(target) => verb(
                root,
                tree,
                target,
                &request.body,
                (request.scope, by_hand(request)),
                (request.pane.as_ref(), request.asked.as_ref()),
                ctx,
            ),
            None => no_route(),
        },
        _ => no_route(),
    }
}

/// The two reads under a Desk that are not a node's body: `desk/<id>`, the
/// capped summary with the keys `plugins` add to a Desk, and one document,
/// which is 415 when it is not text. `states` judges the panes of a layout
/// read ([`AppVerb::PaneStates`]).
fn desk_read(
    root: &dyn RootSource,
    tree: &dyn TreeSource,
    node: &str,
    plugins: &crate::plugin::Registry,
    installed: &crate::install::Installed,
    states: &mut dyn FnMut(DeskId) -> Result<BTreeMap<u32, crate::recipe::PaneState>, Reply>,
) -> Option<Reply> {
    let rest = node.strip_prefix("desk/")?;
    let (id, tail) = rest.split_once('/').unwrap_or((rest, ""));
    // None of these reads' paths: no tree is asked for.
    if !tail.is_empty() && !tail.starts_with("documents/") && tail != "layout" {
        return None;
    }
    let tree = tree.get()?;
    if tail == "layout" {
        let mut layout = tree.layout_at(node)?;
        let desk = Uuid::parse_str(id).ok().map(DeskId);
        let judged = match desk.map(&mut *states) {
            Some(Ok(judged)) => judged,
            Some(Err(reply)) => return Some(reply),
            None => BTreeMap::new(),
        };
        let manifests = plugins.manifests();
        let panes = manifests
            .iter()
            .flat_map(|m| m.ui.iter().flat_map(|ui| &ui.panes));
        let shelf = tree.shelf();
        let title = |kind: &PaneKindRecord, props: &Value| {
            let words = |named: crate::stock_panes::Named<'_>| {
                crate::stock_panes::words(named, &shelf, &manifests)
            };
            crate::stock_panes::title(&crate::stock_panes::word(kind), props, words)
        };
        // A pane over a written product names its version and hosts; one whose version no
        // longer loads, off its record, so its versions and Revert stay.
        let written = |product: &str| {
            let (name, hosts, added) = plugins.written(product).or_else(|| {
                let (name, hosts) = installed.seated_origin(product)?;
                Some((name, hosts, Vec::new()))
            })?;
            let reach = crate::badge::reach(&name, &hosts, &added);
            Some(crate::badge::Sourced::written(name, reach))
        };
        let shown = |kind: &PaneKindRecord, props: &Value| {
            crate::stock_panes::product(&crate::stock_panes::word(kind), props).and_then(written)
        };
        let pane_badge = |kind: &PaneKindRecord, props: &Value, shown: bool| {
            let resolved =
                |definition: &str| crate::badge::resolved(root.indicators(), desk?, definition);
            let signal = crate::stock_panes::badged(kind, props, &shelf, resolved, |_| shown)?;
            Some(badge(shelf.runs(), &signal))
        };
        let layered = |definition: &str| match root.indicators().resolve(desk, definition) {
            Ok(taji_indicators_host::Found::Layer(found)) => written(&found.decl.product),
            _ => None,
        };
        for pane in &mut layout.panes {
            let reads = match &pane.record.kind {
                PaneKindRecord::Plugin(kind) => {
                    (panes.clone().find(|p| p.kind == *kind)).map_or(&[][..], |p| &p.reads[..])
                }
                _ => &[],
            };
            pane.reads = Some(reads.to_vec());
            pane.title = title(&pane.record.kind, &pane.record.props);
            let origin = shown(&pane.record.kind, &pane.record.props);
            pane.badge = pane_badge(&pane.record.kind, &pane.record.props, origin.is_some());
            pane.origin = origin.or_else(|| {
                (pane.record.indicators.iter())
                    .find_map(|record| layered(&record.snapshot.definition))
            });
            let held = judged.get(&pane.record.pane_id);
            pane.state = held.map(|held| held.state);
            pane.sentence = held.and_then(|held| held.sentence.clone());
            pane.would = held.map(|held| held.would.clone()).unwrap_or_default();
        }
        for answer in &mut layout.answers {
            answer.title = title(&answer.kind, &answer.props);
            answer.origin = shown(&answer.kind, &answer.props);
            answer.badge = pane_badge(&answer.kind, &answer.props, answer.origin.is_some());
            let held = judged.get(&answer.pane_id);
            answer.state = held.map(|held| held.state);
            answer.sentence = held.and_then(|held| held.sentence.clone());
            for layer in answer.lease.iter_mut().flat_map(|lease| &mut lease.layers) {
                let Ok(taji_indicators_host::Found::Layer(found)) =
                    root.indicators().resolve(desk, &layer.definition)
                else {
                    continue;
                };
                if answer.origin.is_none() {
                    answer.origin = written(&found.decl.product);
                }
                layer.read = found
                    .words(&layer.params)
                    .ok()
                    .map(|words| crate::tree::LayerRead {
                        product: found.decl.product.clone(),
                        query: crate::indicators::layer_query(&words)
                            .trim_start_matches('&')
                            .to_string(),
                    });
            }
        }
        return Some(Reply::of(200, &layout));
    }
    if tail.is_empty() {
        let mut summary = tree.summary(
            node,
            root.active().is_some_and(|active| active.to_string() == id),
        )?;
        // The summary's own keys, which a plugin's never replaces.
        let core = to_wire(&summary);
        summary.fields = (plugins.fields(node).into_iter())
            .filter(|(key, _)| core.get(*key).is_none())
            .map(|(key, value)| (key.to_string(), value))
            .collect();
        let mut served: Vec<Served> = Vec::new();
        for by in plugins.fields_computed_by(node, |key| summary.fields.contains_key(key)) {
            if !served.iter().any(|s| s.same(&by)) {
                served.push(by);
            }
        }
        let mut reply = Reply {
            served,
            ..Reply::of(200, &summary)
        };
        reply.stamp([DataOrigin::Desk]);
        reply.stamp_plugins(plugins.field_owners(node, |key| summary.fields.contains_key(key)));
        return Some(reply);
    }
    tail.strip_prefix("documents/")?;
    Some(match tree.document(node)? {
        Ok(body) => Reply::of(200, &body),
        Err(_) => Reply::refusal(Code::NotText, "the document is not text"),
    })
}

/// `desk/<id>/badge?…` off that Desk's stored studies ([`crate::badge::read`]);
/// 404 for a Desk the list does not hold.
fn desk_badge(root: &dyn RootSource, tree: &dyn TreeSource, node: &str) -> Option<Reply> {
    let (path, query) = crate::tree::split_query(node);
    let id = path.strip_prefix("desk/")?.strip_suffix("/badge")?;
    let desk = DeskId(Uuid::parse_str(id).ok()?);
    if !(root.listings().iter()).any(|listing| listing.meta.id == desk) {
        return Some(no_node(path));
    }
    let dir = tree.get().and_then(Tree::dir);
    Some(crate::badge::read(query, root.indicators(), desk, dir))
}

/// `desk/<id>/studies[/<study>]` as the verb that reads it: a study's
/// `today` reads bars, which the app answers off its own thread.
fn study_read(node: &str) -> Option<AppVerb> {
    let (desk, id) = match node.split('/').collect::<Vec<_>>()[..] {
        ["desk", desk, "studies"] => (desk, None),
        ["desk", desk, "studies", id] => (desk, Some(Uuid::parse_str(id).ok()?)),
        _ => return None,
    };
    Some(AppVerb::StudyRead {
        desk: DeskId(Uuid::parse_str(desk).ok()?),
        id,
    })
}

/// `desk/<id>/recipe` as the verb that reads it: the Desk itself, which the
/// app holds.
fn recipe_read(node: &str) -> Option<AppVerb> {
    let desk = node.strip_prefix("desk/")?.strip_suffix("/recipe")?;
    Some(AppVerb::RecipeRead {
        desk: DeskId(Uuid::parse_str(desk).ok()?),
    })
}

/// `desk/<id>/takeaway` as the verb that reads it: the app holds it.
fn takeaway_read(node: &str) -> Option<AppVerb> {
    let desk = node.strip_prefix("desk/")?.strip_suffix("/takeaway")?;
    Some(AppVerb::TakeawayRead {
        desk: DeskId(Uuid::parse_str(desk).ok()?),
    })
}

/// The tree a `desk/<id>/…` read is answered off when `<id>` is not the
/// active Desk: that Desk's own, built per request. `None` is every other
/// path — including an id the list does not hold, which the active tree then
/// answers 404 for.
fn other_tree(root: &dyn RootSource, node: &str, desk_tree: &DeskTree<'_>) -> Option<Tree> {
    let id = node.strip_prefix("desk/")?.split('/').next()?;
    let id = DeskId(Uuid::parse_str(id).ok()?);
    (Some(id) != root.active()).then(|| desk_tree(id))?
}

/// 32 bytes off the OS's CSPRNG (`rand`'s thread generator), hex: a token
/// or a nonce.
pub(crate) fn random_hex() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// This run's tokens, one per [`Scope`]: who calls is the token it holds.
/// `hand` and `hand_sheet` are the page's and sheet's by-hand tokens, bought by
/// a nonce minted with `window`, the key the kernel hands the window it starts;
/// none is written anywhere.
pub struct Tokens {
    local: String,
    agent: String,
    page: String,
    sheet: String,
    hand: String,
    hand_sheet: String,
    window: String,
}

impl Tokens {
    /// The scope `given` is this run's token for, and whether it is a
    /// by-hand one. Every token is compared, each in time that does not
    /// depend on where `given` first differs.
    #[must_use]
    pub fn scope(&self, given: &str) -> Option<(Scope, bool)> {
        let mut found = None;
        for scope in [Scope::Local, Scope::Agent, Scope::Page, Scope::Sheet] {
            if ws::token_ok(given, self.of(scope)) {
                found = Some((scope, false));
            }
        }
        if ws::token_ok(given, &self.hand) {
            found = Some((Scope::Page, true));
        }
        if ws::token_ok(given, &self.hand_sheet) {
            found = Some((Scope::Sheet, true));
        }
        found
    }

    /// Whether `given` is this run's window key.
    #[must_use]
    pub fn keyed(&self, given: Option<&str>) -> bool {
        given.is_some_and(|given| ws::token_ok(given, &self.window))
    }

    /// `scope`'s token: what a nonce buys, and what the requests the wire
    /// builds itself carry.
    #[must_use]
    pub fn of(&self, scope: Scope) -> &str {
        match scope {
            Scope::Local => &self.local,
            Scope::Agent => &self.agent,
            Scope::Page => &self.page,
            Scope::Sheet => &self.sheet,
        }
    }

    /// The by-hand token for `scope` (`Page` or `Sheet`), which a keyed nonce
    /// buys.
    #[must_use]
    pub fn hand(&self, scope: Scope) -> &str {
        match scope {
            Scope::Page => &self.hand,
            Scope::Sheet => &self.hand_sheet,
            other => unreachable!("no by-hand token for {other:?}"),
        }
    }

    /// What a 401 on `port` answers a client's challenge `nonce` with, as
    /// `x-taji-proof`: HMAC-SHA256 of `<port>:<nonce>` under the `Local` token,
    /// then under the `Agent` one, hex, `, ` between. A client holding either
    /// file's token checks it before it sends one; the port is in it so a
    /// process on another port cannot pass this kernel's proof on as its own.
    #[must_use]
    pub fn proof(&self, nonce: &str, port: u16) -> String {
        [&self.local, &self.agent]
            .map(|token| {
                let mut mac = Hmac::<Sha256>::new_from_slice(token.as_bytes())
                    .expect("HMAC takes a key of any length");
                mac.update(format!("{port}:{nonce}").as_bytes());
                let bytes = mac.finalize().into_bytes();
                bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
            })
            .join(", ")
    }

    /// The window key, handed only to the window this kernel starts.
    #[must_use]
    pub fn window(&self) -> &str {
        &self.window
    }

    #[cfg(test)]
    pub(crate) fn fixed(local: &str, agent: &str, page: &str, sheet: &str) -> Self {
        Self {
            local: local.into(),
            agent: agent.into(),
            page: page.into(),
            sheet: sheet.into(),
            hand: "test-hand".into(),
            hand_sheet: "test-hand-sheet".into(),
            window: "test-window".into(),
        }
    }
}

/// `<dir>/wire-port` (the bound port, decimal), then this run's tokens: the
/// `Local` one into `<dir>/wire-token`, the `Agent` one into
/// `<dir>/agent-token`; `Page`, `Sheet` and their by-hand tokens are bought with a
/// nonce, and they and the window key are never written. Each file is owner-only on Unix and replaces the last run's: a
/// relaunch retires every client still holding an old token. On Windows the
/// state dir's ACL is what guards them.
pub fn mint_tokens(dir: &std::path::Path, port: u16) -> std::io::Result<Tokens> {
    let tokens = Tokens {
        local: random_hex(),
        agent: random_hex(),
        page: random_hex(),
        sheet: random_hex(),
        hand: random_hex(),
        hand_sheet: random_hex(),
        window: random_hex(),
    };
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("wire-port"), port.to_string())?;
    owner_only(&dir.join("wire-token"), &tokens.local)?;
    owner_only(&dir.join("agent-token"), &tokens.agent)?;
    Ok(tokens)
}

fn owner_only(path: &std::path::Path, word: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    // `mode` only applies to a file it creates; the last run's may be looser.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    file.write_all(word.as_bytes())
}

/// Accept forever on a spawned thread, one more thread per connection.
/// Returns at once, with the [`Wire`] every connection is served from, whose
/// answer a process plugin's asks through (`ws::process_asks`). `tokens`
/// are this run's: a request with none of them is refused before any work,
/// and a verb `plugins` does not admit for the token's scope before the app
/// hears it. `one_click` reads the user's
/// One-click trading setting, which a flagged trading verb needs on
/// ([`one_click_refusal`]). `changes` is the kernel's one [`ws::Stamper`], every
/// sender's, on the loop or off it; each `/ws/live` socket hears its stamped
/// changes, whose frames carry `small`'s nodes where it holds them. `events`
/// is the kernel's one log, read through the app from now on. Every
/// `/ws/market` subscription is one of `market`'s, or a view of `views`'.
/// `renewed` hears each renew of a Desk's chat ([`crate::agent::Agent::renewed`]).
/// `runtime` serves the sockets.
#[allow(clippy::too_many_arguments)]
pub fn serve(
    listener: TcpListener,
    tokens: Tokens,
    state: std::path::PathBuf,
    plugins: Arc<crate::plugin::Registry>,
    one_click: impl Fn() -> bool + Send + Sync + 'static,
    answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
    renewed: impl Fn(&str, crate::agent::ChatRef) + Send + Sync + 'static,
    changes: ws::Stamper,
    events: Arc<events::Events>,
    small: ws::Carried,
    agents: Arc<agents::Agents>,
    market: crate::data::Subscriber,
    views: Arc<crate::views::Host>,
    runtime: tokio::runtime::Handle,
) -> Arc<Wire> {
    serve_at(
        listener,
        tokens,
        state,
        plugins,
        one_click,
        answer,
        renewed,
        changes,
        events,
        small,
        agents,
        market,
        views,
        runtime,
        Arc::new(taji_types::clock::now),
    )
}

/// [`serve`] judging an act's `expires_ms` and an approval's end, and stamping
/// the agent's first request, against `clock`, which a test moves where the
/// process-wide pin cannot be.
#[allow(clippy::too_many_arguments)]
pub(crate) fn serve_at(
    listener: TcpListener,
    tokens: Tokens,
    state: std::path::PathBuf,
    plugins: Arc<crate::plugin::Registry>,
    one_click: impl Fn() -> bool + Send + Sync + 'static,
    answer: impl Fn(Request) -> Reply + Send + Sync + 'static,
    renewed: impl Fn(&str, crate::agent::ChatRef) + Send + Sync + 'static,
    changes: ws::Stamper,
    events: Arc<events::Events>,
    small: ws::Carried,
    agents: Arc<agents::Agents>,
    market: crate::data::Subscriber,
    views: Arc<crate::views::Host>,
    runtime: tokio::runtime::Handle,
    clock: Arc<dyn Fn() -> jiff::Timestamp + Send + Sync>,
) -> Arc<Wire> {
    let carry = carry::Carry::new(plugins.clone(), changes.clone(), state.clone());
    let live = ws::Live::new(changes.clone(), small).limits(views.plane().clone());
    let answer: Arc<dyn Fn(Request) -> Reply + Send + Sync> = Arc::new(answer);
    // The web UI's URL names the port actually bound, so a port-0 listener
    // names the one it took.
    let port = listener.local_addr().map_or(0, |addr| addr.port());
    let approvals = Arc::new(approvals::Approvals::new(changes.clone()));
    let agent = {
        let (approvals, answer, asked) = (approvals.clone(), answer.clone(), answer.clone());
        let clock = clock.clone();
        let agent = crate::agent::Agent::new(state.clone(), port)
            .changes(changes.clone())
            .renewed(renewed)
            .parked(move |session| approvals.parked_by(session, clock().as_second()))
            .kernel(move |method, path, body| {
                let body = if body.is_null() {
                    Vec::new()
                } else {
                    body.to_string().into_bytes()
                };
                let reply = asked(in_process(method, path.into(), body, Scope::Agent)).settled();
                let reply = strategies::unasked(reply);
                (
                    reply.status,
                    serde_json::from_slice(&reply.body).unwrap_or_default(),
                )
            })
            .desks(move |id| {
                (desk_rows(&answer).as_array().into_iter().flatten()).any(|desk| desk["id"] == id)
            });
        // No test may start a real adapter: a warm finds none on an empty PATH.
        #[cfg(test)]
        let agent = agent.path(None);
        Arc::new(agent)
    };
    events.start(
        with_approvals(answer.clone(), approvals.clone(), clock.clone()),
        &runtime,
    );
    let seams = {
        let (asking, picking) = (agent.clone(), agent.clone());
        let (noting, freshening) = (agent.clone(), agent.clone());
        let (answer, events) = (answer.clone(), events.clone());
        channels::Seams {
            ask: Arc::new(move |text: &str, origin: &crate::agent::Origin| {
                asking.ask(text, origin)
            }),
            pick: Arc::new(move |body| picking.answer(body)),
            now: Arc::new(move || noting.now()),
            fresh: Arc::new(move |agent: Option<&str>| freshening.fresh(agent)),
            app: Arc::new(move |req| events.route(&req).unwrap_or_else(|| answer(req))),
            vault: Arc::new(crate::entitlements::vault::session),
        }
    };
    let forms: HashMap<String, sealed::FormWords> = (plugins.manifests().into_iter())
        .flat_map(|m| m.link)
        .map(|decl| {
            let asides = (decl.fields.iter())
                .filter(|f| f.on.is_some())
                .map(|f| f.name.clone())
                .collect();
            let labels = (decl.fields.iter())
                .map(|f| (f.name.clone(), f.label.clone()))
                .collect();
            let words = sealed::FormWords {
                refusals: decl.refusals,
                labels,
                asides,
            };
            (decl.form, words)
        })
        .collect();
    let channels = channels::Channels::new(
        plugins.channels(),
        forms.clone(),
        &state,
        seams,
        live.capture.clone(),
        runtime.clone(),
        changes.clone(),
    );
    channels.start();
    let wakes = {
        let (waking, handing) = (agent.clone(), agent.clone());
        let (answer, events) = (answer.clone(), events.clone());
        wakes::Wakes::new(
            &state,
            wakes::Seams {
                wake: Arc::new(move |desk: &str, woken: &crate::agent::Woken| {
                    waking.wake(desk, woken)
                }),
                app: Arc::new(move |req| events.route(&req).unwrap_or_else(|| answer(req))),
                hands: Arc::new(move || handing.hands()),
            },
            runtime.clone(),
            changes.clone(),
        )
    };
    wakes.start();
    let voice = voice::Voices::new(
        plugins.voices(),
        forms,
        &state,
        Arc::new(crate::entitlements::vault::session),
        runtime.clone(),
        changes.clone(),
    );
    voice.start();
    frame_flows(&changes, &runtime);
    let remote = (plugins.remote())
        .map(|arm| remote::Control::new(arm, &state, runtime.clone(), changes.clone()));
    let wire = Arc::new(Wire {
        tokens: Arc::new(tokens),
        plugins,
        one_click: Arc::new(one_click),
        clock,
        ui: app::Ui::new(port),
        agent,
        channels,
        wakes,
        voice,
        remote,
        approvals,
        events,
        answer,
        changes,
        live,
        agents,
        market,
        views,
        runtime,
        port,
        state,
        carry,
        reading: Arc::default(),
    });
    if let Some(control) = &wire.remote {
        control.resume(&wire);
    }
    let served = wire.clone();
    std::thread::spawn(move || {
        accept(
            &listener,
            &served,
            &Door::Local,
            &AtomicBool::new(false),
            &served.reading,
            thread,
        );
    });
    wire
}

/// `answer`, and `GET /read/approvals`, which the wire answers before the app.
fn with_approvals(
    answer: Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    approvals: Arc<approvals::Approvals>,
    clock: Arc<dyn Fn() -> jiff::Timestamp + Send + Sync>,
) -> Arc<dyn Fn(Request) -> Reply + Send + Sync> {
    Arc::new(move |req| {
        if req.method == "GET" && req.path == "/read/approvals" {
            approvals.read(None, clock().as_second())
        } else if let Some(account) = (req.method == "GET")
            .then(|| approvals::awaited(&req.path))
            .flatten()
        {
            approvals.awaiting(account, clock().as_second())
        } else {
            answer(req)
        }
    })
}

/// What every connection is served from, through either listener: one
/// dispatch, two doors.
pub struct Wire {
    tokens: Arc<Tokens>,
    plugins: Arc<crate::plugin::Registry>,
    one_click: Arc<dyn Fn() -> bool + Send + Sync>,
    clock: Arc<dyn Fn() -> jiff::Timestamp + Send + Sync>,
    ui: app::Ui,
    agent: Arc<crate::agent::Agent>,
    channels: Arc<channels::Channels>,
    wakes: Arc<wakes::Wakes>,
    voice: Arc<voice::Voices>,
    remote: Option<Arc<remote::Control>>,
    approvals: Arc<approvals::Approvals>,
    events: Arc<events::Events>,
    answer: Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    changes: ws::Stamper,
    live: ws::Live,
    agents: Arc<agents::Agents>,
    market: crate::data::Subscriber,
    views: Arc<crate::views::Host>,
    runtime: tokio::runtime::Handle,
    port: u16,
    state: std::path::PathBuf,
    carry: carry::Carry,
    /// The local door's connections read at once: each holds a clone.
    reading: Arc<()>,
}

impl Wire {
    /// The app's answer, past the wire's own routes.
    #[must_use]
    pub fn answer(&self) -> Arc<dyn Fn(Request) -> Reply + Send + Sync> {
        self.answer.clone()
    }

    /// The phone's door on `listener`, beside the first: every request must
    /// name `host` and is heard by the device tokens `remote` mints alone.
    /// Open until its [`Stop`] is dropped.
    pub fn start_remote(
        self: &Arc<Self>,
        listener: TcpListener,
        host: &str,
        remote: Arc<Mutex<remote::Remote>>,
    ) -> Stop {
        let at = listener.local_addr().expect("a bound listener's address");
        let shut = Arc::new(AtomicBool::new(false));
        let open = Arc::default();
        let (wire, door, shutting) = (
            self.clone(),
            Door::Remote {
                host: host.into(),
                remote: remote.clone(),
                open: Arc::clone(&open),
                conn: None,
            },
            shut.clone(),
        );
        let accepting = std::thread::spawn(move || {
            accept(&listener, &wire, &door, &shutting, &Arc::default(), thread);
        });
        // A socket outlives its token's check, so each is closed once its
        // token is no longer heard: lapsed, or revoked by a step-up.
        let (sweeping, shutting) = (Arc::clone(&open), shut.clone());
        std::thread::spawn(move || {
            while !shutting.load(Ordering::SeqCst) {
                std::thread::sleep(SWEEP);
                let (remote, now) = (remote.lock().expect("never poisoned"), now());
                end(&sweeping, true, |conn| {
                    conn.heard()
                        .is_some_and(|(_, token)| remote.device_of(&token, now).is_none())
                });
            }
        });
        Stop {
            at,
            shut,
            accepting: Some(accepting),
            open,
        }
    }
}

/// The phone's door while it is held: dropped, or [`Stop::stop`]ped, its
/// accept loop has ended, its port is free and every connection it accepted
/// is closed.
#[must_use = "dropping it closes the door"]
pub struct Stop {
    at: SocketAddr,
    shut: Arc<AtomicBool>,
    accepting: Option<std::thread::JoinHandle<()>>,
    open: Arc<Mutex<Vec<Weak<Conn>>>>,
}

impl Stop {
    pub fn stop(self) {}

    /// Closes every live connection the door accepted whose last token is
    /// `device`'s (marking them revoked for 4401), or with `None` every one.
    pub(super) fn close(&self, device: Option<&str>) {
        end(&self.open, device.is_some(), |conn| {
            device.is_none()
                || conn
                    .heard()
                    .is_some_and(|(id, _)| Some(id.as_str()) == device)
        });
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        self.shut.store(true, Ordering::SeqCst);
        // The loop waits in `accept`: one connection wakes it to read `shut`.
        let _ = TcpStream::connect(self.at);
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
        self.close(None);
    }
}

/// A connection the phone's door accepted: its stream, its socket's
/// [`ws::Ending`] once upgraded, where its request came from once read, the
/// device and token it last heard, and whether the door closed it because
/// that token is no longer heard.
pub(super) struct Conn {
    stream: TcpStream,
    ending: Arc<ws::Ending>,
    caller: std::sync::OnceLock<remote::Caller>,
    heard: Mutex<Option<(String, String)>>,
    revoked: AtomicBool,
}

impl Conn {
    fn heard(&self) -> Option<(String, String)> {
        self.heard.lock().expect("never poisoned").clone()
    }
}

/// How often the phone's door closes the connections whose token is no longer heard.
const SWEEP: std::time::Duration = std::time::Duration::from_secs(1);

/// Each live connection in `open` that `which` names ended: an upgraded
/// socket's reads end, so its loop closes it, and a request still being read
/// has its read side shut, while a reply being written still goes. With
/// `revoked`, marks each so its websocket writes 4401.
fn end(open: &Mutex<Vec<Weak<Conn>>>, revoked: bool, which: impl Fn(&Conn) -> bool) {
    let open = open.lock().expect("never poisoned");
    for conn in open.iter().filter_map(Weak::upgrade) {
        if which(&conn) {
            if revoked {
                conn.revoked.store(true, Ordering::Release);
            }
            if !conn.ending.end() {
                let _ = conn.stream.shutdown(std::net::Shutdown::Read);
            }
        }
    }
}

/// How long the phone's door waits on each read of a request's head and body.
const REMOTE_READ: std::time::Duration =
    std::time::Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// How long the local door waits on a request's head and body in all, so a
/// client dribbling its bytes holds no connection past it ([`Until`]).
const LOCAL_READ: std::time::Duration =
    std::time::Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// How long a replied connection waits for its client to close before it closes.
const LINGER: std::time::Duration = std::time::Duration::from_secs(1);
/// How long an accept that failed waits before the next.
const ACCEPT_BACKOFF: std::time::Duration = std::time::Duration::from_millis(100);
/// The connections a door reads and answers at once; past them one is
/// closed unanswered. An upgraded socket counts only until its upgrade.
const CONNECTIONS: usize = if cfg!(test) { 32 } else { 256 };

/// Which listener a request came through.
#[derive(Clone)]
enum Door {
    /// The first: a loopback `Host` or a plugin's own frames host, this run's tokens.
    Local,
    /// The phone's: `host` alone, the device tokens `remote` minted alone.
    Remote {
        host: Arc<str>,
        remote: Arc<Mutex<remote::Remote>>,
        /// Every connection the door accepted, while it lives.
        open: Arc<Mutex<Vec<Weak<Conn>>>>,
        /// This connection's, once accepted.
        conn: Option<Arc<Conn>>,
    },
}

impl Door {
    /// The scope `given` is heard as through this door, and whether by hand;
    /// on the phone's, the connection is that device's and token's from then on.
    fn scope(&self, tokens: &Tokens, given: &str) -> Option<(Scope, bool)> {
        match self {
            Door::Local => tokens.scope(given),
            Door::Remote { .. } => self.device_scope(given),
        }
    }

    /// [`Door::scope`] on the phone's door, `None` on the first: a device
    /// token is the by-hand page's, and the sheet's where [`admitted`] asks.
    fn device_scope(&self, given: &str) -> Option<(Scope, bool)> {
        let Door::Remote { remote, conn, .. } = self else {
            return None;
        };
        let mut remote = remote.lock().expect("never poisoned");
        let (device, hand) = remote.hear(given, &self.caller(), now())?;
        if let Some(conn) = conn {
            *conn.heard.lock().expect("never poisoned") = Some((device, given.into()));
        }
        Some((Scope::Page, hand))
    }

    /// Where this connection's request came from, on the phone's door.
    fn caller(&self) -> remote::Caller {
        match self {
            Door::Remote {
                conn: Some(conn), ..
            } => conn.caller.get().cloned().unwrap_or_default(),
            _ => remote::Caller::default(),
        }
    }

    /// The device this connection's last token is, on the phone's door.
    fn device(&self) -> Option<String> {
        match self {
            Door::Local => None,
            Door::Remote { conn, .. } => conn.as_ref()?.heard().map(|(device, _)| device),
        }
    }

    /// What ends this connection's socket once upgraded, on the phone's door.
    fn ending(&self) -> Option<Arc<ws::Ending>> {
        match self {
            Door::Remote {
                conn: Some(conn), ..
            } => Some(conn.ending.clone()),
            _ => None,
        }
    }

    /// Whether the door closed this connection because its token is no longer heard.
    pub(super) fn revoked(&self) -> bool {
        match self {
            Door::Local => false,
            Door::Remote { conn, .. } => conn
                .as_ref()
                .is_some_and(|conn| conn.revoked.load(Ordering::Acquire)),
        }
    }

    /// This door for the connection `stream`, held among the phone's door's
    /// open ones so it can be closed; `None` if it cannot be.
    fn accepted(&self, stream: &TcpStream) -> Option<Door> {
        let Door::Remote {
            host, remote, open, ..
        } = self
        else {
            return Some(Door::Local);
        };
        let conn = Arc::new(Conn {
            stream: stream.try_clone().ok()?,
            ending: Arc::default(),
            caller: std::sync::OnceLock::new(),
            heard: Mutex::new(None),
            revoked: AtomicBool::new(false),
        });
        let mut held = open.lock().expect("never poisoned");
        held.retain(|conn| conn.strong_count() > 0);
        held.push(Arc::downgrade(&conn));
        Some(Door::Remote {
            host: host.clone(),
            remote: remote.clone(),
            open: open.clone(),
            conn: Some(conn),
        })
    }

    /// Whether this door frames a plugin for `rest`, the path past `/plugin/`:
    /// the first always, the phone's under a live session's frame key.
    fn frames(&self, rest: &str) -> bool {
        match self {
            Door::Local => true,
            Door::Remote { remote, .. } => plugin_ui::key(rest)
                .is_some_and(|key| (remote.lock().expect("never poisoned")).frames(key, now())),
        }
    }

    /// Whether a `Host` (`None`: none sent) is this door's.
    fn hears(&self, host: Option<&str>) -> bool {
        match self {
            Door::Local => host.is_none_or(loopback),
            Door::Remote { host: ours, .. } => host == Some(&**ours),
        }
    }

    /// The origins the page is served under.
    fn origins(&self, port: u16) -> Vec<String> {
        match self {
            Door::Local => vec![
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
            ],
            Door::Remote { host, .. } => vec![format!("https://{host}")],
        }
    }

    /// The page's policy under this door: the first frames each plugin on its own host.
    fn csp(&self, port: u16) -> String {
        csp(
            &self.origins(port),
            matches!(self, Door::Local).then_some(port),
        )
    }

    /// Whether a socket's `Origin` is the page's: a script sends none, which
    /// only the first door hears.
    fn origin_ok(&self, origin: Option<&str>, port: u16) -> bool {
        match self {
            Door::Local => ws::origin_ok(origin, port),
            Door::Remote { .. } => origin.is_some_and(|origin| self.origins(port) == [origin]),
        }
    }
}

/// Every connection `listener` accepts, each on its own thread, through
/// `door`, until `shut`; at most [`CONNECTIONS`] at once, each holding a
/// clone of `open`, dropped however its thread ends.
fn accept(
    listener: &TcpListener,
    wire: &Arc<Wire>,
    door: &Door,
    shut: &AtomicBool,
    open: &Arc<()>,
    spawn: impl Fn(Box<dyn FnOnce() + Send>) -> std::io::Result<()>,
) {
    for stream in listener.incoming() {
        if shut.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else {
            // Out of descriptors, the next accept fails at once until one closes.
            std::thread::sleep(ACCEPT_BACKOFF);
            continue;
        };
        let remote = matches!(door, Door::Remote { .. });
        if Arc::strong_count(open) > CONNECTIONS
            || remote && stream.set_read_timeout(Some(REMOTE_READ)).is_err()
        {
            continue;
        }
        let Some(door) = door.accepted(&stream) else {
            continue;
        };
        let (wire, held) = (wire.clone(), open.clone());
        // With no thread to give, the closure and so the stream are dropped: closed unanswered.
        let _ = spawn(Box::new(move || {
            let _held = held;
            connection(&stream, &wire, &door);
        }));
    }
}

/// A connection's own thread; `Err` when the OS has none to give.
fn thread(run: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    std::thread::Builder::new().spawn(run).map(drop)
}

/// `changed flows` after each `channels`, `remote`, `link` or `agent` frame, which is what a flow is read off.
fn frame_flows(changes: &ws::Stamper, runtime: &tokio::runtime::Handle) {
    use taji_trading::ModelEvent;
    use tokio::sync::broadcast::error::RecvError;
    let mut feed = changes.subscribe();
    let changes = changes.clone();
    runtime.spawn(async move {
        loop {
            let moved = match feed.recv().await {
                Ok(ws::Stamped(_, ModelEvent::Link { .. })) => true,
                // Each socket frames its own lag and its page re-reads `flows`;
                // a send here would feed the lag it answers.
                Err(RecvError::Lagged(_)) => false,
                Ok(ws::Stamped(
                    _,
                    ModelEvent::Changed { path } | ModelEvent::Failed { path, .. },
                )) => matches!(path.as_str(), "channels" | "remote" | "link" | "agent"),
                Err(RecvError::Closed) => return,
            };
            if moved {
                changes.send(ModelEvent::Changed {
                    path: "flows".into(),
                });
            }
        }
    });
}

/// `stream`'s reads, ending in all at `until` however slowly its bytes
/// come; with none, each waits the socket's own timeout.
struct Until<'a> {
    stream: &'a TcpStream,
    until: Option<std::time::Instant>,
}

impl std::io::Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(until) = self.until {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        std::io::Read::read(&mut self.stream, buf)
    }
}

fn connection(stream: &TcpStream, wire: &Arc<Wire>, door: &Door) {
    let Wire {
        tokens,
        plugins,
        one_click,
        clock,
        ui,
        agent,
        channels,
        wakes,
        voice,
        remote: control,
        approvals,
        events,
        answer,
        changes,
        live,
        agents,
        market,
        views,
        runtime,
        port,
        state,
        carry,
        reading: _,
    } = &**wire;
    let port = *port;
    let until = matches!(door, Door::Local).then(|| std::time::Instant::now() + LOCAL_READ);
    let mut reader = BufReader::new(Until { stream, until });
    let heard = |given: &str| door.scope(tokens, given).is_some();
    let (mut request, host, pane) = match read_hosted(&mut reader, door, heard) {
        Ok(Some(read)) => read,
        // The client hung up mid-request, or the read failed: nothing to answer.
        Ok(None) => return,
        Err(reply) => {
            let _ = write_reply(stream, door, &reply);
            return;
        }
    };
    request.by = request.chat.as_deref().and_then(|tag| agent.tagged(tag));
    request.asked = request.by.as_ref().and_then(|by| {
        Some(Asked {
            session: by.session.clone(),
            request: agent.request_of(&by.session)?,
        })
    });
    let (method, path) = (request.method.clone(), request.path.clone());
    // The one write path: a 2xx names whose words it carries, and once the
    // token admits the request, a refusal on a plugin's route names it too;
    // before then, nothing a refusal says tells an unheard caller what is installed.
    let past_token = std::cell::Cell::new(false);
    let asking = (request.asked.clone())
        .filter(|_| request.method == "POST")
        .map(|asked| (asked, request.body.clone()));
    // Whether the loop has filed the act under its request: it files what it answers at once.
    let filed = std::cell::Cell::new(false);
    let finish = |mut reply: Reply, fields: &str| {
        if let Some((asked, body)) = &asking
            && !filed.get()
            && (200..300).contains(&reply.status)
            && let Some(line) = routes::stays(
                path.strip_prefix("/verb/").unwrap_or(&path),
                body,
                &reply,
                plugins,
            )
        {
            let _ = answer(Request {
                asked: Some(asked.clone()),
                ..in_process("POST", STAYS.into(), line.into_bytes(), Scope::Local)
            });
        }
        let stamped = origin(&method, &path, &reply, plugins, past_token.get());
        reply.stamp(stamped);
        let _ = write_fields(stream, door, &reply, fields);
        reply
    };
    if let Some(id) = host.as_deref() {
        let reason = if !plugins.seated().iter().any(|(seated, ..)| seated == id) {
            Some("the Host is not loopback".to_string())
        } else {
            // The process boundary is the host: on it, this plugin's code and the runtime alone.
            let path = request.path.split(['?', '#']).next().unwrap_or_default();
            let own = path.starts_with("/app/frame/")
                || (path
                    .strip_prefix("/plugin/")
                    .and_then(|rest| rest.split_once('/')))
                .is_some_and(|(of, _)| of == id);
            (request.method != "GET" || request.upgrade.is_some() || !own)
                .then(|| format!("the Host is plugin {id}'s frames alone"))
        };
        if let Some(reason) = reason {
            let _ = finish(Reply::refusal(Code::Host, reason), "");
            return;
        }
    }
    let read = std::time::Instant::now();
    // The phone's door's own posts: its passkey ceremonies, and `remote/link`, `ui/quit`, `ui/pane_fault`, `link/vault/{unlock_device,enroll_device}`, a plugin's data budget and consent to a plugin that runs from boot refused.
    if let Door::Remote { remote, .. } = door
        && let Some(reply) = remote::route(
            &request,
            remote,
            door.device().as_deref(),
            &door.caller(),
            now(),
            |id| plugins.waits(id),
            |opened| {
                if !opened.paired {
                    agent.warm();
                }
                events.signed_in(&opened);
            },
        )
    {
        let reply = finish(reply, "");
        if reply.status == 200
            && matches!(
                request.path.as_str(),
                "/verb/remote/pair" | routes::APP_TOKEN
            )
        {
            changes.send(taji_trading::ModelEvent::Changed {
                path: "remote".into(),
            });
        }
        return;
    }
    // Before the token check: the web UI's bundle and a plugin's framed half,
    // which hold no secret, and the one post that turns a nonce into its
    // scope's token.
    if request.method == "POST" && request.path == routes::APP_TOKEN {
        let reply = ui.exchange(request.nonce.as_deref(), tokens, || agent.warm());
        let _ = finish(reply, "");
        return;
    }
    if request.method == "GET"
        && let Some(path) = request.path.strip_prefix("/app/")
    {
        // The typed code's page is the page.
        let path = match door {
            Door::Remote { .. } if path.split('?').next() == Some("pair") => "",
            _ => path,
        };
        // The bundle's answer varies with the coding the request allows.
        let vary = "Vary: Accept-Encoding\r\n";
        let (reply, cache, encoding) = match path.strip_prefix("sounds/") {
            Some(file) => (
                sounds::serve(&taji_persist::state_dir(), file),
                None,
                String::new(),
            ),
            None => match app::logo(path, &app::logo_url(), runtime) {
                Some((reply, cache)) => (reply, cache, String::new()),
                None => match app::packed(path, request.accept_encoding.as_deref()) {
                    Some((reply, coding)) => {
                        (reply, None, format!("Content-Encoding: {coding}\r\n{vary}"))
                    }
                    None => (app::page(path), None, vary.into()),
                },
            },
        };
        let fields = format!(
            "Cache-Control: {}\r\nContent-Security-Policy: {}\r\n{encoding}{}",
            cache.unwrap_or_else(|| app::cache(path, reply.status).into()),
            match path.split(['?', '#']).next() {
                // The phone's worker replays it, head and all, while the Mac
                // sleeps: it loads nothing and runs nothing, its own <style>
                // all it uses.
                Some("offline.html") => OFFLINE_CSP.into(),
                _ => door.csp(port),
            },
            app::framing(path),
        );
        let _ = finish(reply, &fields);
        return;
    }
    if request.method == "GET"
        && let Some(rest) = request.path.strip_prefix("/plugin/")
    {
        // The phone draws a written pane as a table: it frames none, by source (P5).
        let written = matches!(door, Door::Remote { .. }) && plugin_ui::written(rest, plugins);
        let (reply, fields) = match door.frames(rest) && !written {
            true => {
                let page = &door.origins(port)[0];
                let own = (host.as_deref()).map_or_else(
                    || page.clone(),
                    |id| format!("http://{}.localhost:{port}", frames_label(id)),
                );
                plugin_ui::page(rest, page, &own, plugins)
            }
            false => (unheard(), String::new()),
        };
        // The phone's address is public: a miss says nothing of what is installed.
        let _ = match door {
            Door::Remote { .. } if reply.status != 200 => finish(unheard(), ""),
            _ => finish(reply, &fields),
        };
        return;
    }
    // A socket's token comes as its first message, so it is answered before the token check.
    if request.method == "GET"
        && matches!(
            request.path.as_str(),
            "/ws/live" | "/ws/agent" | "/ws/market" | "/ws/voice"
        )
        && request
            .upgrade
            .as_deref()
            .is_some_and(|upgrade| upgrade.eq_ignore_ascii_case("websocket"))
    {
        if !door.origin_ok(request.origin.as_deref(), port) {
            let _ = finish(
                Reply::refusal(Code::Origin, "the Origin is not this page's"),
                "",
            );
            return;
        }
        // `/ws/market` also takes the token as an HTTP route does; wrong is refused as one.
        let by_header = match request.token.as_deref() {
            Some(given) if request.path == "/ws/market" => match door.scope(tokens, given) {
                Some((scope, _)) => Some(scope),
                None => {
                    let _ = finish(
                        Reply::refusal(Code::Unauthorized, "x-taji-token is wrong"),
                        "",
                    );
                    return;
                }
            },
            _ => None,
        };
        // A client that spoke before the 101 would have its bytes lost with the reader.
        let (Some(key), true, Ok(owned)) = (
            request.ws_key.as_deref(),
            reader.buffer().is_empty(),
            stream.try_clone(),
        ) else {
            let _ = finish(bad_ask("upgrade is missing or malformed"), "");
            return;
        };
        let (tokens, ending, door) = (tokens.clone(), door.ending(), door.clone());
        match request.path.as_str() {
            "/ws/live" => {
                // A closed window's previews revert: told to the app as `ui/gone`,
                // off the runtime, since the app's answer blocks.
                let (answer, words, live) = (answer.clone(), tokens.clone(), live.clone());
                let gone: ws::Gone = Arc::new(move |scope, client| {
                    let (answer, word) = (answer.clone(), words.of(scope).to_string());
                    std::thread::spawn(move || {
                        answer(Request {
                            method: "POST".to_string(),
                            path: "/verb/ui/gone".to_string(),
                            body: json!({ "client": client }).to_string().into_bytes(),
                            token: Some(word),
                            scope,
                            hand: false,
                            nonce: None,
                            origin: None,
                            upgrade: None,
                            ws_key: None,
                            accept_encoding: None,
                            chat: None,
                            client: None,
                            by: None,
                            asked: None,
                            pane: None,
                        })
                    });
                });
                ws::upgrade(owned, key, runtime, ending, move |socket| {
                    Box::pin(ws::live(socket, tokens, door, live, gone))
                });
            }
            "/ws/agent" => {
                let agent = agent.clone();
                ws::upgrade(owned, key, runtime, ending, move |socket| {
                    Box::pin(ws::agent(socket, tokens, door, agent))
                });
            }
            "/ws/voice" => {
                let (voice, agent) = (voice.clone(), agent.clone());
                let answer = with_approvals(answer.clone(), approvals.clone(), clock.clone());
                ws::upgrade(owned, key, runtime, ending, move |socket| {
                    Box::pin(voice.serve(socket, tokens, door, agent, answer))
                });
            }
            _ => {
                let (market, views, plugins, answer) = (
                    market.clone(),
                    views.clone(),
                    plugins.clone(),
                    answer.clone(),
                );
                ws::upgrade(owned, key, runtime, ending, move |socket| {
                    Box::pin(ws::market(
                        socket,
                        (tokens, door, by_header),
                        market,
                        views,
                        plugins,
                        answer,
                        Arc::default(),
                    ))
                });
            }
        }
        return;
    }
    let Some((scope, hand)) =
        (request.token.as_deref()).and_then(|given| door.scope(tokens, given))
    else {
        let _ = match door {
            Door::Local => finish(
                Reply::refusal(Code::Unauthorized, "x-taji-token is missing or wrong"),
                &(request.nonce.as_deref())
                    .map(|nonce| format!("x-taji-proof: {}\r\n", tokens.proof(nonce, port)))
                    .unwrap_or_default(),
            ),
            Door::Remote { .. } if request.token.is_some() => {
                finish(remote::Refused::Token.reply(), "")
            }
            Door::Remote { .. } => finish(unheard(), ""),
        };
        return;
    };
    past_token.set(true);
    request.scope = scope;
    request.hand = hand;
    if scope == Scope::Agent {
        if let Err(refused) = agents.admit(&request.method, sums::count(&request.path)) {
            let _ = finish(refused, "");
            return;
        }
        agents.seen(changes, clock());
    }
    // A frame's verb, relayed by the window's host: never by hand, held to the pane rule below.
    let mut trades = false;
    if let Some(id) = pane {
        match seated_pane(plugins, &id, scope) {
            Ok((pane, its)) => (request.pane, trades) = (Some(pane), its),
            Err(refused) => {
                let _ = finish(refused, "");
                return;
            }
        }
    }
    if request.method == "GET" {
        let route = (request.path.split('?').next().unwrap_or_default()).trim_start_matches('/');
        let scopes = routes::get_scopes(route);
        if !scopes.contains(&scope) {
            let reply = Reply::refusal(
                Code::Scope,
                format_args!("`{route}` answers {}, not {scope}", routes::who(scopes)),
            );
            let _ = finish(reply, "");
            return;
        }
    }
    // Deny by default: a `POST` no core row or plugin verb admits for this
    // scope is refused before anything below hears it, and so is an act past
    // its `expires_ms` and a one-click act while One-click trading is off; an
    // act its gate holds ([`held`]) is parked for approval. A path outside
    // `/verb/` is its own target. The agent's order, parked or answered 2xx,
    // takes what it read before it.
    let mut order = false;
    if request.method == "POST" {
        let phone = matches!(door, Door::Remote { .. });
        let verb = request.path.strip_prefix("/verb/");
        let target = verb.unwrap_or(&request.path);
        // An empty segment binds nothing: `/verb//fetch` is not `/fetch`.
        let (scope, admission) =
            if (target.split('/').skip(usize::from(verb.is_none()))).any(str::is_empty) {
                let refused = Reply::refusal(
                    Code::UnknownRoute,
                    format_args!("no route answers `{target}`"),
                );
                (scope, Err(refused))
            } else {
                admitted(phone, scope, |scope| plugins.admits(target, scope))
            };
        let admission = match &request.pane {
            Some(pane) => admission
                .and_then(|gate| pane_admits(target, &request.body, pane, trades).map(|()| gate)),
            None => admission,
        };
        request.scope = scope;
        order = scope == Scope::Agent && matches!(admission, Ok(Gate::Policy | Gate::Protective));
        let refused = match admission {
            Err(refused) => Some(refused),
            Ok(gate) => expired(target, &request.body, clock())
                .or_else(|| one_click_refusal(target, &request.body, one_click()))
                .or_else(|| {
                    (scope == Scope::Agent)
                        .then(|| agent_secret(plugins, target, &request.body))
                        .flatten()
                })
                .or_else(|| {
                    let gate = provisional::gate(gate, &request, &**answer, plugins);
                    match held(gate, &request, target, answer, phone) {
                        Ok(Some(held)) => {
                            let read = || {
                                if order {
                                    sourced(&agents.take())
                                } else {
                                    Vec::new()
                                }
                            };
                            Some(park(
                                target,
                                &request,
                                answer,
                                approvals,
                                &**clock,
                                live.window(),
                                (request.by.clone(), request.pane.clone(), &read),
                                held,
                            ))
                        }
                        Ok(None) => None,
                        Err(refused) => Some(refused),
                    }
                }),
        };
        if let Some(reply) = refused {
            let _ = finish(reply, "");
            return;
        }
        if scope != Scope::Agent
            && !carry.is_empty()
            && let Some(target) = verb
        {
            let forms = crate::entitlements::forms::forms(plugins);
            if let Some(filled) = carry.fill(&forms, target, &request.body) {
                request.body = filled;
            }
        }
    }
    // An approved act is sent under the scope that parked it, past the gate;
    // a strategy's arm or resume as your approval, which is by hand.
    let send = |route: &str, body: &Value, scope: Scope| {
        let body = match body {
            Value::Null => Vec::new(),
            body => body.to_string().into_bytes(),
        };
        let mut sent = in_process("POST", format!("/verb/{route}"), body, scope);
        sent.hand = strategies::asks(route);
        answer(sent).settled()
    };
    if let Some(reply) = approvals.route(&request, clock().as_second(), send) {
        let _ = finish(reply, "");
        return;
    }
    if let Some(reply) = events.route(&request) {
        let _ = finish(reply, "");
        return;
    }
    if let Some(reply) = provisional::route(&request, &**answer, plugins) {
        let _ = finish(reply, "");
        return;
    }
    // The web UI's own two, answered here too: the nonce and its count are the
    // wire's state.
    if request.method == "POST" && request.path == "/verb/ui/open" {
        let _ = finish(ui.mint(&request.body, tokens), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/clock/start" {
        let _ = finish(clock_start(&request.body), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/ui/sheet" {
        let _ = finish(ui.sheet(&request.body, tokens), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/ui/window" {
        let reply = ui_window(&request.body, tokens, live.window(), port, state);
        let _ = finish(reply, "");
        return;
    }
    if request.method == "GET" && request.path == "/read/ui/clients" {
        let _ = finish(ui.clients(), "");
        return;
    }
    if request.method == "GET"
        && let Some(rest) = request.path.strip_prefix("/read/ui/capture")
        && (rest.is_empty() || rest.starts_with('?'))
    {
        let _ = finish(
            live.capture.read(rest.strip_prefix('?').unwrap_or(rest)),
            "",
        );
        return;
    }
    if request.method == "POST" && request.path == "/verb/ui/captured" {
        let _ = finish(live.capture.captured(&request.body), "");
        return;
    }
    if let Some(reply) = agent::route(agent, &request) {
        let _ = finish(reply, "");
        return;
    }
    if let Some(reply) = channels.route(&request) {
        let _ = finish(reply, "");
        return;
    }
    if let Some(reply) = wakes.route(&request) {
        let _ = finish(reply, "");
        return;
    }
    if let Some(reply) = voice.route(&request) {
        let _ = finish(reply, "");
        return;
    }
    if let Some((reply, fields)) =
        remote::arm_route(control.as_ref(), &request, wire, door.device().as_deref())
    {
        let _ = finish(reply, fields);
        return;
    }
    let all_flows = || {
        flows_value(
            plugins,
            channels,
            voice,
            control.as_ref(),
            carry,
            answer,
            agent,
        )
    };
    if request.method == "GET" && request.path == "/read/agent" {
        let reply = agents::read(answer(request).settled(), agent.hands(), carry, all_flows);
        let _ = finish(reply, "");
        return;
    }
    if request.method == "GET"
        && let Some(rest) = request.path.strip_prefix("/read/flows")
        && (rest.is_empty() || rest.starts_with('?'))
    {
        let _ = finish(flows(rest.strip_prefix('?'), all_flows), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/flow/open" {
        let _ = finish(
            flow_open_with(&request.body, all_flows, crate::opener::open_target),
            "",
        );
        return;
    }
    if request.method == "POST" && request.path == "/verb/flow/mark" {
        let _ = finish(flow_mark(&request.body, plugins, carry), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/flow/need" {
        let _ = finish(flow_need(&request.body, plugins, carry), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/flow/pass" {
        let _ = finish(flow_pass(&request.body, plugins, carry), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/flow/take" {
        let _ = finish(flow_take(&request.body, plugins, carry, agent), "");
        return;
    }
    if request.method == "POST" && request.path == "/verb/flow/hand" {
        let _ = finish(
            flow_hand(&request.body, all_flows, carry, answer, agent),
            "",
        );
        return;
    }
    if request.method == "POST" && request.path == "/verb/flow/secret" {
        let _ = finish(flow_secret(&request.body, plugins, carry), "");
        return;
    }
    let forget = request.method == "POST" && request.path == "/verb/link/vault/forget";
    let deleted = request.method == "POST"
        && (request.path.strip_prefix("/verb/desk/"))
            .and_then(|rest| rest.strip_suffix("/delete"))
            .is_some_and(|id| !id.contains('/'));
    let acting = (request.method == "POST" && scope == Scope::Agent)
        .then(|| {
            request
                .path
                .strip_prefix("/verb/")
                .filter(|t| events::acts(t))
        })
        .flatten()
        .map(|target| {
            let client = outside_client(&request);
            let body = serde_json::from_slice::<Value>(&request.body).unwrap_or(Value::Null);
            let asked = request.asked.as_ref().map(|asked| asked.request);
            (target.to_string(), request.by.clone(), asked, client, body)
        })
        // A dry run builds nothing, so it acted on nothing.
        .filter(|(target, _, _, _, body)| !(target == "desks/new" && body["dry"] == true));
    let staging = (request.method == "POST" && scope == Scope::Agent)
        .then(|| staged_on(&request.path))
        .flatten()
        .map(|account| (account.to_owned(), request.path.ends_with("/draft/edit")));
    let compare = match compare_named(&request, scope, agents) {
        Ok(compare) => compare,
        Err(refused) => {
            let _ = finish(refused, "");
            return;
        }
    };
    // The agent's arm or resume that only your approval lets through parks.
    let asks = (request.method == "POST" && scope == Scope::Agent)
        .then(|| request.path.strip_prefix("/verb/"))
        .flatten()
        .filter(|target| strategies::asks(target))
        .map(|target| {
            (
                target.to_string(),
                (request.by.clone(), outside_client(&request)),
            )
        });
    let route = served_route(&request, crate::telemetry::timing_on());
    let reply = answer(request);
    filed.set(reply.pending.is_none());
    let reply = reply.settled();
    let reply = match asks {
        Some((target, by)) => {
            let now = clock().as_second();
            strategies::parked(reply, &target, approvals, live.window(), by, now)
        }
        None => reply,
    };
    if order && (200..300).contains(&reply.status) {
        agents.take();
    }
    if let Some((account, edit)) = staging
        && (200..300).contains(&reply.status)
    {
        agents.propose(&account, sourced(&agents.peek()), compare, edit);
        changes.send(taji_trading::ModelEvent::Changed {
            path: format!("trading/{account}/ticket"),
        });
    }
    // The one place a read marks: whatever route served a Desk custom's, a
    // written plugin's or a process plugin's figure says so on its reply.
    if scope == Scope::Agent && (200..300).contains(&reply.status) {
        for served in &reply.served {
            agents.mark(served.clone());
        }
    }
    if forget && reply.status == 200 {
        agents.forgot(changes);
    }
    // Every caller reaches `desk/<id>/delete` through here, and it is never parked. The answer
    // names the desk as the book keys it, whichever spelling of its id the path used.
    if deleted
        && reply.status == 200
        && let Ok(answered) = serde_json::from_slice::<Value>(&reply.body)
        && let Some(desk) = answered["desk"].as_str()
    {
        agent.forget_desk(desk);
    }
    if let Some((target, by, asked, client, body)) = acting {
        let answered = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
        if events::tells(&target, reply.status, &answered) {
            let call = by
                .as_ref()
                .and_then(|chat| agent.call_of(&chat.session, &target, &body));
            events.acted(&target, &answered, by, call, asked, client);
        }
    }
    let reply = finish(reply, "");
    if let Some(route) = route {
        log_served(&route, reply.body.len(), read.elapsed());
    }
}

/// Whose words `method path`'s `reply` carries beyond what its route
/// stamped: a Desk's own text, the plugin whose node, verb or described path
/// it is, and each process or written plugin whose figure it serves. A
/// refusal names its route's plugin only once `admitted` past the token check.
fn origin(
    method: &str,
    path: &str,
    reply: &Reply,
    plugins: &crate::plugin::Registry,
    admitted: bool,
) -> Vec<DataOrigin> {
    let ok = (200..300).contains(&reply.status);
    let mut origins = Vec::new();
    let read = path.strip_prefix("/read/");
    let owner = match (method, read, path.strip_prefix("/describe/")) {
        ("GET", Some(node), _) => {
            let route = node.split('?').next().unwrap_or_default();
            if ok
                && matches!(
                    route.split('/').collect::<Vec<_>>()[..],
                    ["desks"]
                        | ["desk", _]
                        | [
                            "desk",
                            _,
                            "instructions" | "notes" | "documents" | "playbooks" | "tables",
                            ..
                        ]
                )
            {
                origins.push(DataOrigin::Desk);
            }
            plugins.owner(node, false)
        }
        ("GET", _, Some(node)) => plugins.owner(node, false),
        ("POST", ..) => path.strip_prefix("/verb/").and_then(|target| {
            // A run's answer echoes its playbook's text and its tables' `as` names.
            let route = target.split('?').next().unwrap_or_default();
            if ok
                && matches!(
                    route.split('/').collect::<Vec<_>>()[..],
                    ["desk", _, "playbooks", "run"] | ["desk", _, "playbooks", _, "run"]
                )
            {
                origins.push(DataOrigin::Desk);
            }
            plugins.owner(target, true)
        }),
        _ => None,
    };
    let owner = owner.filter(|_| ok || admitted);
    let served = (reply.served.iter().filter(|_| ok)).filter_map(|served| match served {
        Served::Plugin { id, .. } => Some(id.clone()),
        Served::Written { name, .. } => name.split('@').next().map(str::to_string),
        Served::Desk(..) => None,
    });
    let ids: Vec<String> = owner.into_iter().chain(served).collect();
    origins.extend(ids.into_iter().map(|id| DataOrigin::Plugin { id }));
    origins
}

fn flows_value(
    plugins: &crate::plugin::Registry,
    channels: &Arc<channels::Channels>,
    voice: &Arc<voice::Voices>,
    control: Option<&Arc<remote::Control>>,
    carry: &carry::Carry,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    agent: &crate::agent::Agent,
) -> Value {
    let get = |reply: Reply| serde_json::from_slice::<Value>(&reply.body).unwrap_or_default();
    let read = |path: &str| in_process("GET", path.into(), Vec::new(), Scope::Local);
    let link = get(answer(read("/read/link")));
    let agent_node = get(answer(read("/read/agent")));
    let rows = get(channels
        .route(&read("/read/channels"))
        .expect("channels' own read"));
    let voices = get(voice.route(&read("/read/voice")).expect("voice's own read"));
    let standing = |id: &str| channels.standing(id);
    let remote = control.map(|control| control.standing());
    let carried = |id: &str| carry.names(id);
    let marks = carry.marks();
    let mark = |id: &str| marks.get(id).cloned();
    // What the hub last learned of the plan (`link.data`'s own source), read only for a done flow.
    let can = |plugin: &str| {
        let p = taji_brokerage::ProviderId::from_wire(plugin)?;
        taji_trading::hub::bars_cap(p)?;
        let grants = taji_trading::hub::grants::Grants::load(&taji_persist::state_dir());
        Some(crate::entitlements::link::classes(&grants, p))
    };
    let hand = |id: &str| {
        carry
            .handed(id)
            .and_then(|(s, need)| agent.handed(&s).map(|served| (served, need)))
    };
    let facts = crate::entitlements::flows::Facts {
        link: &link,
        channels: &rows,
        voice: &voices,
        standing: &standing,
        remote: remote.as_ref(),
        carried: &carried,
        mark: &mark,
        can: &can,
        hand: &hand,
        agent: &agent_node,
        moves: agents::must_move(&std::env::current_exe().unwrap_or_default()),
    };
    let all = to_wire(crate::entitlements::flows::read(plugins, &facts));
    carry.unhand_done(&all);
    all
}

/// `GET /read/flows[?flow=<id>]`, off `GET /read/link`, `GET /read/channels` and `GET /read/voice`.
fn flows(query: Option<&str>, all: impl FnOnce() -> Value) -> Reply {
    let mut all = all();
    let Some(query) = query.filter(|q| !q.is_empty()) else {
        return Reply::json(200, &all);
    };
    let Some(id) = query.strip_prefix("flow=").filter(|id| !id.contains('&')) else {
        return bad_ask("`GET /read/flows` takes `flow=<id>` alone");
    };
    match all.get_mut(id).map(Value::take) {
        Some(one) => Reply::json(200, &json!({ id: one })),
        None => Reply::refusal(Code::Flow, format_args!("unknown flow `{id}`")),
    }
}

/// The step of a flow whose `open` target is opened.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    /// The flow's id, as `GET /read/flows` serves it.
    #[schemars(length(min = 1))]
    pub flow: String,
    /// The step's id, which must carry an `open`, or `after` for the flow's `after_open`.
    #[schemars(length(min = 1))]
    pub step: String,
}

/// What `flow/open` did.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FlowOpened {
    /// Whether the place was opened.
    pub opened: bool,
}

/// The `do` step a flow now stands marked at.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FlowMarked {
    /// The step marked, `null` for none.
    pub marked: Option<String>,
}

/// Whether the step the agent is doing on a flow waits on the user's own hand.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FlowNeeded {
    /// The flag as it now stands; `false` with no hand-off on the flow.
    pub needs: bool,
}

/// Whether a hand-off moved.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FlowPassed {
    /// `false` with no hand-off on `flow`.
    pub passed: bool,
}

/// Whether a flow was taken back.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FlowTaken {
    /// `false` with no hand-off on `flow`.
    pub taken: bool,
}

/// The secret fields held for a flow's next post, by name.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FlowCarried {
    /// The names then held, in the form's `fields` order; never a value.
    pub carried: Vec<String>,
}

/// A flow's prompt handed to a new chat.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FlowHanded {
    /// The chat the prompt was asked in.
    pub session: String,
    /// Always `true`.
    pub opened: bool,
}

/// `POST /verb/flow/open`: opens a flow step's `open` target with `open`.
fn flow_open_with(
    body: &[u8],
    flows: impl FnOnce() -> Value,
    open: impl FnOnce(&str) -> Result<bool, crate::opener::Unsupported>,
) -> Reply {
    let Opening { flow, step } = match answers::ask(body) {
        Ok(opening) => opening,
        Err(refused) => return refused,
    };
    if flow.is_empty() || step.is_empty() {
        return bad_ask("`flow` and `step` are non-empty strings");
    }
    let all = flows();
    let Some(to) = flow_step_open(&all, &flow, &step) else {
        return Reply::refusal(
            Code::Step,
            format_args!("flow `{flow}` step `{step}` has nothing to open"),
        );
    };
    match open(&to) {
        Ok(opened) => Reply::of(200, &FlowOpened { opened }),
        Err(crate::opener::Unsupported) => {
            Reply::refusal(Code::NotMacos, format_args!("`{to}` opens on macOS alone"))
        }
    }
}

/// `POST /verb/flow/hand`: asks a flow's `prompt` of a new chat on
/// the active Desk.
fn flow_hand(
    body: &[u8],
    flows: impl FnOnce() -> Value,
    carry: &carry::Carry,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    agent: &crate::agent::Agent,
) -> Reply {
    flow_hand_with(
        body,
        flows,
        |prompt, pick| {
            let desks = desk_rows(answer);
            let active = (desks.as_array().into_iter().flatten())
                .find(|desk| desk["active"] == true)
                .and_then(|desk| desk["id"].as_str());
            match active {
                Some(desk) => agent.hand(desk, prompt, pick),
                None => Reply::refusal(Code::NoDesk, "no Desk is active to hold the chat"),
            }
        },
        |flow, session| {
            if let Some((_, frames)) = agent.frames(session) {
                carry.hand(flow, session, frames);
            }
        },
    )
}

/// `GET /read/desks`'s rows, as the kernel answers them.
fn desk_rows(answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>) -> Value {
    serde_json::from_slice(
        &answer(in_process(
            "GET",
            "/read/desks".into(),
            Vec::new(),
            Scope::Local,
        ))
        .settled()
        .body,
    )
    .unwrap_or_default()
}

/// A flow's `prompt` handed to a new chat.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    /// The flow's id, as `GET /read/flows` serves it.
    #[schemars(length(min = 1))]
    pub flow: String,
    /// The agent to ask; else the last Desk's installed agent, else the first installed.
    #[serde(default)]
    #[schemars(length(min = 1))]
    pub agent: Option<String>,
}

fn flow_hand_with(
    body: &[u8],
    flows: impl FnOnce() -> Value,
    agent: impl FnOnce(&str, Option<&str>) -> Reply,
    handed: impl FnOnce(&str, &str),
) -> Reply {
    let Handoff { flow, agent: pick } = match answers::ask(body) {
        Ok(handoff) => handoff,
        Err(refused) => return refused,
    };
    if flow.is_empty() || pick.as_deref() == Some("") {
        return bad_ask("`flow`, and `agent` if picked, are non-empty strings");
    }
    let (flow, pick) = (flow.as_str(), pick.as_deref());
    let all = flows();
    let Some(prompt) = all.get(flow).and_then(|f| f["prompt"].as_str()) else {
        return Reply::refusal(
            Code::Flow,
            format_args!("flow `{flow}` is unknown or has nothing left for an agent"),
        );
    };
    let reply = agent(prompt, pick);
    if reply.status != 200 {
        return reply;
    }
    let crate::agent::ChatOpened { session } =
        serde_json::from_slice(&reply.body).expect("a hand's 200 names its chat");
    handed(flow, &session);
    Reply::of(
        200,
        &FlowHanded {
            session,
            opened: true,
        },
    )
}

/// The step's `open`, or for `after` the flow's `after_open`.
fn flow_step_open(flows: &Value, flow: &str, step: &str) -> Option<String> {
    let flow = flows.get(flow)?;
    let open = if step == "after" {
        flow.get("after_open")?
    } else {
        (flow.get("steps")?.as_array()?.iter())
            .find(|s| s["id"] == step)?
            .get("open")?
    };
    open.get("to")?.as_str().map(str::to_string)
}

/// The `do` step a flow last passed.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    /// The flow's id, as `GET /read/flows` serves it.
    #[schemars(length(min = 1))]
    pub flow: String,
    /// The step's id, or `null` for none.
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    #[schemars(required, extend("type" = ["string", "null"]))]
    pub step: Option<String>,
}

/// `POST /verb/flow/mark`: the `do` step a flow last passed, or none.
fn flow_mark(body: &[u8], plugins: &crate::plugin::Registry, carry: &carry::Carry) -> Reply {
    let Mark { flow, step } = match answers::ask(body) {
        Ok(mark) => mark,
        Err(refused) => return refused,
    };
    if flow.is_empty() || step.as_deref() == Some("") {
        return bad_ask("`flow` is a non-empty string and `step` one or null");
    }
    let (flow, step) = (flow.as_str(), step.as_deref());
    let forms = crate::entitlements::forms::forms(plugins);
    let Some(form) = forms.iter().find(|f| f.decl.form == flow) else {
        return Reply::refusal(Code::Step, format_args!("unknown flow `{flow}`"));
    };
    if let Some(step) = step
        && !form.decl.steps.iter().any(|s| s.id == step)
    {
        return Reply::refusal(
            Code::Step,
            format_args!("flow `{flow}` has no step `{step}`"),
        );
    }
    match carry.mark(flow, step) {
        Ok(()) => Reply::of(
            200,
            &FlowMarked {
                marked: step.map(str::to_string),
            },
        ),
        Err(e) => Reply::refusal(Code::Io, format_args!("flows.json: {e}")),
    }
}

/// Whether the step an agent is doing on a flow waits on the user's own hand.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Need {
    /// The flow's id, as `GET /read/flows` serves it.
    #[schemars(length(min = 1))]
    pub flow: String,
    /// `true` while the step waits on the user; `false` clears it.
    pub need: bool,
}

/// `POST /verb/flow/need`: whether the step an agent is doing waits on the user's own hand.
fn flow_need(body: &[u8], plugins: &crate::plugin::Registry, carry: &carry::Carry) -> Reply {
    let Need { flow, need } = match answers::ask(body) {
        Ok(need) => need,
        Err(refused) => return refused,
    };
    if flow.is_empty() {
        return bad_ask("`flow` is a string and `need` a boolean");
    }
    if !known_flow(plugins, &flow) {
        return Reply::refusal(Code::Flow, format_args!("unknown flow `{flow}`"));
    }
    Reply::of(
        200,
        &FlowNeeded {
            needs: carry.need(&flow, need),
        },
    )
}

/// A hand-off passed from one flow to another.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Passing {
    /// The flow holding the hand-off.
    pub flow: String,
    /// The flow to move it onto.
    pub to: String,
}

/// `POST /verb/flow/pass`: moves a flow's hand-off onto another flow, the one its chat picked.
fn flow_pass(body: &[u8], plugins: &crate::plugin::Registry, carry: &carry::Carry) -> Reply {
    let Passing { flow: from, to } = match answers::ask(body) {
        Ok(passing) => passing,
        Err(refused) => return refused,
    };
    if let Some(unknown) = [&from, &to].into_iter().find(|id| !known_flow(plugins, id)) {
        return Reply::refusal(Code::Flow, format_args!("unknown flow `{unknown}`"));
    }
    Reply::of(
        200,
        &FlowPassed {
            passed: carry.pass(&from, &to),
        },
    )
}

/// A flow taken back from its chat.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Taking {
    /// The flow's id, as `GET /read/flows` serves it.
    pub flow: String,
}

/// `POST /verb/flow/take`: the user takes a flow back from its chat, whose running turn stops as `agent/cancel` stops it.
fn flow_take(
    body: &[u8],
    plugins: &crate::plugin::Registry,
    carry: &carry::Carry,
    agent: &crate::agent::Agent,
) -> Reply {
    let Taking { flow } = match answers::ask(body) {
        Ok(taking) => taking,
        Err(refused) => return refused,
    };
    if !known_flow(plugins, &flow) {
        return Reply::refusal(Code::Flow, format_args!("unknown flow `{flow}`"));
    }
    let session = carry.take(&flow);
    if let Some(session) = &session {
        // A chat no longer open (404) or an agent that quit (410) has no turn left to stop.
        let _ = agent.cancel(crate::agent::Cancellation {
            session: session.clone(),
            task: None,
        });
    }
    Reply::of(
        200,
        &FlowTaken {
            taken: session.is_some(),
        },
    )
}

/// A flow `GET /read/flows` serves: a form's, or the kernel's own `vault`, `agent` and `first`.
fn known_flow(plugins: &crate::plugin::Registry, id: &str) -> bool {
    matches!(id, "vault" | "agent" | "first")
        || crate::entitlements::forms::forms(plugins)
            .iter()
            .any(|f| f.decl.form == id)
}

/// Whether `field` is a secret of `form` an agent may carry: not a `held` one, a password the user types.
fn carries_secret(form: &crate::entitlements::forms::Form, field: &str) -> bool {
    form.post.is_some()
        && (form.decl.fields.iter())
            .any(|f| f.name == field && f.kind == taji_plugin::FieldKind::Secret && !f.held)
}

/// The agent's post of a link verb that takes a key, refused 403 `secret`
/// before anything parks where its body holds a member some link form marks
/// `secret`: a key reaches a link from the agent only through `flow/secret`,
/// for the user's press in the sheet to post (decision 0005).
fn agent_secret(plugins: &crate::plugin::Registry, target: &str, body: &[u8]) -> Option<Reply> {
    let keyed = matches!(
        target,
        "link/venue/link"
            | "link/venue/oauth"
            | "link/venue/redirect"
            | "link/venue/start"
            | "link/data/link"
    );
    if !keyed {
        return None;
    }
    // A body that does not parse is `park`'s 400.
    let body = serde_json::from_slice::<Value>(body).ok()?;
    let members = body.as_object()?;
    let field = (crate::entitlements::forms::forms(plugins).into_iter())
        .flat_map(|form| form.decl.fields)
        .find(|f| f.kind == taji_plugin::FieldKind::Secret && members.contains_key(&f.name))?;
    Some(Reply::refusal(
        Code::Secret,
        format_args!(
            "`{}` is a secret the user types in the link sheet; one you made goes to `flow/secret`",
            field.name
        ),
    ))
}

/// A secret field an agent carries for a flow's next post.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Carried {
    /// The flow's id, as `GET /read/flows` serves it.
    #[schemars(length(min = 1))]
    pub flow: String,
    /// A `brief.fields` name of the flow that is `secret` and not `held`.
    #[schemars(length(min = 1))]
    pub field: String,
    /// The secret, never echoed; `null` drops the field. Blank text is 400 `value`.
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    #[schemars(required, extend("type" = ["string", "null"]))]
    pub value: Option<answers::Secret>,
}

/// `POST /verb/flow/secret`: carries or drops a secret field for a guided flow.
fn flow_secret(body: &[u8], plugins: &crate::plugin::Registry, carry: &carry::Carry) -> Reply {
    let Carried { flow, field, value } = match answers::ask(body) {
        Ok(carried) => carried,
        Err(refused) => return refused,
    };
    if flow.is_empty() || field.is_empty() {
        return bad_ask("`flow` and `field` are non-empty strings");
    }
    let (flow, field) = (flow.as_str(), field.as_str());
    let forms = crate::entitlements::forms::forms(plugins);
    let Some(form) = forms.into_iter().find(|f| f.decl.form == flow) else {
        return Reply::refusal(Code::Step, format_args!("unknown flow `{flow}`"));
    };
    if !carries_secret(&form, field) {
        return Reply::refusal(
            Code::Field,
            format_args!("flow `{flow}` has no secret field `{field}`"),
        );
    }
    let value = match value {
        None => None,
        Some(secret) => {
            let trimmed = secret.as_str().trim();
            if trimmed.is_empty() {
                return Reply::refusal(Code::Value, "`value` is a non-empty string or null");
            }
            Some(trimmed.to_string())
        }
    };
    let carried = carry.carry(flow, field, value);
    Reply::of(200, &FlowCarried { carried })
}

/// The kernel's own window, started.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WindowStart {
    /// `taji ui`'s flags: `--background`, `--gl`, `--form <form>`, `--target <desk_id>/<name>`.
    pub args: Vec<String>,
}

/// The window the kernel started.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct WindowStarted {
    /// Whether it holds this run's window key: `false` where `TAJI_UI_DIR` serves a page from disk.
    pub keyed: bool,
    /// Whether a page held a socket before the start: a second window hands its flags to that one and exits.
    pub open: bool,
}

/// The test clock, started.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ClockStarted {
    /// The clock's reading after the start, RFC 3339.
    pub now: String,
}

/// `POST /verb/clock/start`: starts a `@ready` clock, once; a second call
/// answers the same, the clock keeping its first start.
fn clock_start(body: &[u8]) -> Reply {
    if let Err(refused) = answers::ask::<answers::Nothing>(body) {
        return refused;
    }
    if !taji_types::clock::ready() {
        return declined("the clock is not a @ready test clock (TAJI_CLOCK=<instant>@ready)");
    }
    taji_types::clock::start();
    Reply::of(
        200,
        &ClockStarted {
            now: taji_types::clock::now().to_string(),
        },
    )
}

/// `POST /verb/ui/window`: this kernel's own window, keyed unless
/// `TAJI_UI_DIR` serves a page from disk; `open` is whether a page held a
/// socket before it started.
fn ui_window(
    body: &[u8],
    tokens: &Tokens,
    open: bool,
    port: u16,
    state: &std::path::Path,
) -> Reply {
    let WindowStart { args } = match answers::ask(body) {
        Ok(start) => start,
        Err(refused) => return refused,
    };
    if crate::subcommands::ui_args(&args).is_none() {
        return bad_ask(
            "`args` is `taji ui`'s flags: `--background`, `--gl`, `--form <form>`, `--target <desk_id>/<name>`",
        );
    }
    let keyed = app::named().is_none();
    let key = keyed.then(|| tokens.window());
    match crate::subcommands::spawn_window(&args, key, port, state) {
        Ok(()) => Reply::of(200, &WindowStarted { keyed, open }),
        Err(reason) => Reply::refusal(Code::NoWindowBuild, reason),
    }
}

/// Whether `request` came on a by-hand token and no pane asks it: every
/// admission read of its hand is this one.
fn by_hand(request: &Request) -> bool {
    request.hand && request.pane.is_none()
}

/// `x-taji-pane: <id>` on a token of `scope`: the window's `page` token alone
/// sends it (403 `scope` on any other), naming a seated plugin with a `[ui]`
/// table (403 `scope` for none). Its pane, and whether its `[ui]` trades.
fn seated_pane(
    plugins: &crate::plugin::Registry,
    id: &str,
    scope: Scope,
) -> Result<(PaneRef, bool), Reply> {
    if scope != Scope::Page {
        return Err(Reply::refusal(
            Code::Scope,
            "x-taji-pane is the window's to send",
        ));
    }
    let rows = plugins.rows(&World::default());
    let seated = (rows.iter()).find_map(|row| {
        let ui = row.ui.as_ref()?;
        (row.id == id).then_some((row, ui.trades))
    });
    let Some((row, trades)) = seated else {
        return Err(Reply::refusal(
            Code::Scope,
            format_args!("no seated plugin {id} has a [ui] table"),
        ));
    };
    let written = row.source == crate::plugin::PluginSource::Written;
    // A written plugin goes by the version seated, `<id>@<n>`; any other by its manifest's.
    let version = (row.written.as_ref())
        .and_then(|w| w.seated)
        .filter(|_| written)
        .map_or_else(|| row.version.clone(), |n| n.to_string());
    Ok((
        PaneRef {
            plugin: row.id.clone(),
            version,
            written,
        },
        trades,
    ))
}

/// The pane rule on a verb a pane's request asks (O4): of `trading`, the
/// draft's `stage`, `edit`, `clear` and `place` alone, and those only under
/// `[ui] trades`, a `stage` or `edit` naming no `replaces`; no `strategies`
/// verb at all. Else 403 `scope`.
fn pane_admits(target: &str, body: &[u8], pane: &PaneRef, trades: bool) -> Result<(), Reply> {
    let id = &pane.plugin;
    let segments: Vec<&str> = target.split('/').collect();
    let refused = match segments[..] {
        ["strategies", ..] => Some(format!(
            "a pane neither arms, resumes, halts nor disarms a strategy: plugin {id}'s pane asked `{target}`"
        )),
        ["trading", _, "draft", "stage" | "edit" | "clear" | "place"] if !trades => Some(format!(
            "plugin {id} does not declare [ui] trades: its panes stage and place no order"
        )),
        ["trading", _, "draft", "stage" | "edit"]
            if serde_json::from_slice::<Value>(body)
                .is_ok_and(|body| !body["replaces"].is_null()) =>
        {
            Some(modifies(pane))
        }
        ["trading", _, "draft", "place"]
            if serde_json::from_slice::<Value>(body).is_ok_and(|body| !body["draft"].is_null()) =>
        {
            Some(format!(
                "a pane's order is staged in the ticket, then placed by its rev: plugin {id}'s pane sent its own `draft`"
            ))
        }
        ["trading", _, "draft", "stage" | "edit" | "clear" | "place"] => None,
        ["trading", ..] => Some(format!(
            "a pane's trading verbs are draft/{{stage,edit,clear,place}}, not `{target}`"
        )),
        _ => None,
    };
    refused.map_or(Ok(()), |reason| Err(Reply::refusal(Code::Scope, reason)))
}

/// Why a pane's draft that `replaces` an order is refused (O4, D6).
fn modifies(pane: &PaneRef) -> String {
    format!(
        "plugin {}'s pane stages new orders: a pane does not modify or cancel an order",
        pane.plugin
    )
}

/// What `admits` says of a verb on `scope`, and the scope it admitted as:
/// on the phone's door a device token holds the by-hand `page` scopes and
/// `SHEET`, so where the page's is refused the sheet's is tried.
fn admitted<T>(
    phone: bool,
    scope: Scope,
    admits: impl Fn(Scope) -> Result<T, Reply>,
) -> (Scope, Result<T, Reply>) {
    match admits(scope) {
        Err(refused) if phone => match admits(Scope::Sheet) {
            Ok(admitted) => (Scope::Sheet, Ok(admitted)),
            Err(_) => (scope, Err(refused)),
        },
        admitted => (scope, admitted),
    }
}

/// [`gated`], the one place a token's hand decides an act but consent to a
/// plugin that runs from boot (`plugins/enable`): by hand, none is held. On the phone's door a device token past its five by-hand
/// minutes is 401 `passkey`, nothing parked, for every act [`gated`] would
/// hold or refuse `hand` for the agent's token or the plain page's, and
/// every act the sheet's scope admitted.
fn held(
    gate: Gate,
    request: &Request,
    target: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    phone: bool,
) -> Result<Option<Waits>, Reply> {
    if by_hand(request) {
        return Ok(None);
    }
    if !phone {
        return gated(gate, request, target, answer, request.scope);
    }
    // Asked as the agent, whose ask parks wherever the page's would be refused.
    match gated(gate, request, target, answer, Scope::Agent) {
        Ok(None) if request.scope != Scope::Sheet => Ok(None),
        // Its one 403 is `hand`; any other refusal (404 `account`) is not the hand's.
        Err(refused) if refused.status != 403 => Err(refused),
        _ => Err(Reply::refusal(Code::Passkey, "Face ID again to do this")),
    }
}

/// Why a held act is the user's ([`approvals::why`]), what it reaches of
/// orders Taji did not place ([`outside`]) and what a withdrawal withdraws
/// ([`withdrawn`]).
struct Waits {
    why: String,
    outside: Option<String>,
    withdraws: Option<String>,
}

/// Whether an agent's `desk/<id>/watches/{add,edit}` would leave a watch that starts its turns:
/// its body sets `notify.agent` true, or an `edit` touches a watch whose stored `notify.agent`
/// is true without setting it false.
fn wakes_agent(
    target: &str,
    body: &[u8],
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> bool {
    let ["desk", desk, "watches", verb @ ("add" | "edit")] =
        target.split('/').collect::<Vec<_>>()[..]
    else {
        return false;
    };
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    // `notify: null` on an edit resets it to the default, which is off.
    match body.get("notify").map(|notify| notify.get("agent")) {
        Some(Some(Value::Bool(on))) => return *on,
        Some(None) if body["notify"].is_null() => return false,
        _ if verb == "add" => return false,
        _ => {}
    }
    let Some(id) = body["id"].as_str() else {
        return false;
    };
    // The edit reads both as UUIDs, the read by their text.
    let plain = |id: &str| Uuid::parse_str(id).map_or_else(|_| id.to_string(), |id| id.to_string());
    let stored = answer(in_process(
        "GET",
        format!("/read/desk/{}/watches/{}", plain(desk), plain(id)),
        Vec::new(),
        Scope::Local,
    ))
    .settled();
    stored.status == 200
        && serde_json::from_slice::<Value>(&stored.body)
            .is_ok_and(|row| row["notify"]["agent"] == Value::Bool(true))
}

/// Whether a verb not on the by-hand token is held for approval, the one
/// place a scope decides it: `Always` (also the agent's `ui/settings/set` of
/// a key [`settings::not_the_agents`] names, and its watch that
/// [`wakes_agent`]) the agent's alone, `Hand`
/// always, `Policy` while the account it acts on has approvals on,
/// `Protective` as `Policy` where the request is on the agent's own token and
/// [`withdrawn`] finds a protective exit, and either as `Always` there where
/// [`outside`] finds an order Taji did not place. Where a plain page or the sheet
/// would wait, 409 `not_by_hand`: no page could approve it. `Window` is 403
/// `hand`, but approvals turned on, or off where they are off, and so is
/// `Plain` on a plain page token, whatever scope it asks as. 404 `account`
/// for a handle no `link.accounts` row has.
fn gated(
    gate: Gate,
    request: &Request,
    target: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    scope: Scope,
) -> Result<Option<Waits>, Reply> {
    let agent = scope == Scope::Agent;
    // A pane's place always waits for you (O4), whatever the account; not a gate row.
    if let Some(pane) = &request.pane
        && let ["trading", _, "draft", "place"] = target.split('/').collect::<Vec<_>>()[..]
    {
        approvals_on(account_of(target, &request.body), answer)?;
        let node = target.strip_suffix("/place").unwrap_or(target);
        let draft = answer(in_process(
            "GET",
            format!("/read/{node}"),
            Vec::new(),
            Scope::Agent,
        ))
        .settled();
        if serde_json::from_slice::<Value>(&draft.body).is_ok_and(|d| !d["replaces"].is_null()) {
            return Err(Reply::refusal(Code::Scope, modifies(pane)));
        }
        // The by-hand window relays it and can approve it; a plain page cannot.
        if !request.hand {
            return Err(not_by_hand(&format!(
                "{}'s pane's order waits for your approval",
                pane.who()
            )));
        }
        return Ok(Some(Waits {
            why: approvals::pane_why(pane),
            outside: None,
            withdraws: None,
        }));
    }
    let gate = match gate {
        Gate::None
            if agent && target == "ui/settings/set" && settings::not_the_agents(&request.body) =>
        {
            Gate::Always
        }
        Gate::None if agent && wakes_agent(target, &request.body, answer) => Gate::Always,
        Gate::Window if target.ends_with("/approvals") => {
            let off = serde_json::from_slice::<Value>(&request.body)
                .is_ok_and(|body| body["on"] == Value::Bool(false));
            let handle = target.split('/').nth(2).map(str::to_string);
            if off && approvals_on(handle, answer)?.0 {
                Gate::Window
            } else {
                Gate::None
            }
        }
        gate => gate,
    };
    let mut live = None;
    let mut withdraws = None;
    let outside = match gate {
        Gate::Policy | Gate::Protective if request.scope == Scope::Agent => {
            outside(target, &request.body, answer)
        }
        _ => None,
    };
    let gate = match gate {
        _ if outside.is_none() => gate,
        Gate::Protective => {
            withdraws = withdrawn(target, &request.body, answer);
            Gate::Always
        }
        _ => Gate::Always,
    };
    let (waits, why) = match gate {
        Gate::None => (false, String::new()),
        Gate::Plain if request.scope != Scope::Page => (false, String::new()),
        Gate::Window | Gate::Plain => {
            return Err(Reply::refusal(
                Code::Hand,
                "this is done by hand in Taji's own window: quit Taji and open it again",
            ));
        }

        Gate::Always => (agent, String::new()),
        Gate::Hand => (
            true,
            format!(
                "routing to {} is approved by hand",
                target.split('/').nth(2).unwrap_or_default()
            ),
        ),
        // The agent's own token: the phone's door asks as the agent, but is a hand.
        Gate::Protective if request.scope != Scope::Agent => (false, String::new()),
        Gate::Policy | Gate::Protective => {
            if gate == Gate::Protective {
                withdraws = withdrawn(target, &request.body, answer);
                if withdraws.is_none() {
                    return Ok(None);
                }
            }
            let account = account_of(target, &request.body);
            let why = match &account {
                Some(account) => format!("{account}'s approvals are on"),
                None => "an order naming no account waits for approval".into(),
            };
            let (on, account_live) = approvals_on(account, answer)?;
            live = account_live;
            (on, why)
        }
    };
    if waits && matches!(scope, Scope::Page | Scope::Sheet) {
        return Err(not_by_hand(&why));
    }
    Ok(waits.then(|| Waits {
        why: approvals::why(gate, target, live).to_string(),
        outside,
        withdraws,
    }))
}

/// 409 `not_by_hand`: a page's act that would wait, which no page could approve.
fn not_by_hand(why: &str) -> Reply {
    Reply::refusal(
        Code::NotByHand,
        format_args!(
            "not sent: {why}, and this window cannot send it by hand. Quit Taji and open it again"
        ),
    )
}

/// Whether two ids are one: the same text, or one UUID however each is spelled.
fn same_id(one: &Value, other: &Value) -> bool {
    let uuid = |id: &Value| Uuid::parse_str(id.as_str()?).ok();
    one == other || uuid(one).is_some_and(|id| uuid(other) == Some(id))
}

/// The agent's held act parked ([`approvals::Approvals::park`]), unless no
/// approval could make it succeed. An order door's `place` is previewed
/// first: its refusal is the answer and nothing parks, and the body's
/// `account` becomes the one the preview routed to. A body its route's type
/// does not parse is that 400, and an order or plan it names that is not
/// there ([`resolved`]) its 404. A `plans/arm` parks only over a plan (404 `no_plan`)
/// whose `rev` its `plan_rev` names (409 `rev`), so an edit before the
/// approval is 409 `rev`, and a `draft/place` only as [`held_draft`] finds it
/// would send. A
/// `positions/<symbol>/{close,reverse}` names the net it reads then as
/// `expect` when it names none, so a position that changed before the
/// approval is 409 `moved`, and drops its `expires_ms`, judged as it arrived.
/// A withdrawal's summary names what it withdraws. An order asked for again
/// ([`approvals::Approvals::again`]) is answered before any of that, and again
/// as it parks: no lock is held between, across a preview its venue may keep.
#[allow(
    clippy::too_many_arguments,
    reason = "what the gate holds, passed as it holds it"
)]
fn park(
    target: &str,
    request: &Request,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
    approvals: &approvals::Approvals,
    clock: &dyn Fn() -> jiff::Timestamp,
    window: bool,
    (agent, pane, read): (
        Option<crate::agent::ChatRef>,
        Option<PaneRef>,
        &dyn Fn() -> Vec<Sourced>,
    ),
    held: Waits,
) -> Reply {
    let mut body = match request.body.as_slice() {
        [] => Value::Null,
        bytes => match parse(bytes) {
            Ok(body) => body,
            Err(refused) => return refused,
        },
    };
    let ask = approvals::Ask::of(&body);
    if let Some(ask) = &ask
        && let Some(answered) = approvals.again(target, ask, window, clock().as_second())
    {
        return answered;
    }
    let mut account = account_of(target, &request.body);
    let mut preview = None;
    if let Some(door) = target.strip_suffix("/place")
        && door.starts_with("trading/orders/")
    {
        let previewed = answer(in_process(
            "POST",
            format!("/verb/{door}/preview"),
            request.body.clone(),
            request.scope,
        ))
        .settled();
        if previewed.status != 200 {
            return previewed;
        }
        let answered: Value = serde_json::from_slice(&previewed.body).unwrap_or_default();
        account = answered["account"].as_str().map(str::to_string);
        body["account"] = json!(account);
        preview = Some(answered);
    }
    if let Err(refused) = answers::parses(target, &request.body)
        .and_then(|()| resolved(target, &request.body, answer))
    {
        return refused;
    }
    if let Some(node) = target.strip_suffix("/plans/arm")
        && let Err(refused) = plan_now(node, &request.body, answer)
    {
        return refused;
    }
    let (built, sent) = match target.split('/').collect::<Vec<_>>()[..] {
        ["trading", acct, "draft", "place"] => match held_draft(acct, request, answer) {
            Ok((built, sent)) => (Some(built), sent),
            Err(answered) => return answered,
        },
        _ => (None, None),
    };
    if let ["trading", acct, "positions", symbol, "close" | "reverse"] =
        target.split('/').collect::<Vec<_>>()[..]
        && (body.is_null() || body.is_object())
    {
        if let Some(act) = body.as_object_mut() {
            act.remove("expires_ms");
        }
        if body["expect"].is_null()
            && let Some(net) = net_now(acct, symbol, answer)
        {
            body["expect"] = net;
        }
    }
    let act = target.strip_prefix("trading/").map_or(target, |rest| {
        rest.split_once('/')
            .filter(|(head, _)| Some(*head) == account.as_deref())
            .map_or(rest, |(_, tail)| tail)
    });
    let order = match &built {
        Some(built) => Some(built.kind.clone()),
        None if target.ends_with("/account/market") => market_kind(&body),
        None if preview.is_none() => None,
        None => serde_json::from_value::<OrderKind>(body["kind"].clone()).ok(),
    };
    let reached: Vec<String> = [held.outside, held.withdraws]
        .into_iter()
        .flatten()
        .collect();
    let kernel = |method: &str, path: &str, body: &Value| {
        let body = match body {
            Value::Null => Vec::new(),
            body => body.to_string().into_bytes(),
        };
        let reply = answer(in_process(method, path.into(), body, Scope::Agent)).settled();
        let answered = serde_json::from_slice(&reply.body).unwrap_or_default();
        (reply.status, answered)
    };
    let (stakes, preview) = match &order {
        Some(kind) => {
            let on = account.as_deref();
            let row = on.and_then(|acct| account_row(acct, answer));
            let row = row.unwrap_or_default();
            order_card(kind, on, &row, built.as_ref(), preview, &kernel)
        }
        None => (
            act_card(
                target,
                &body,
                account.as_deref(),
                &reached.join("; "),
                answer,
            ),
            Value::Null,
        ),
    };
    let item = order.as_ref().map(|kind| kind.item().to_string());
    let awaiting = order.as_ref().and_then(|kind| {
        let rev = built.as_ref().and_then(|_| body["rev"].as_str());
        approvals::awaiting(kind, rev.and_then(|rev| rev.parse().ok()))
    });
    let act = (order.as_ref())
        .and_then(|kind| crate::trading::ticket::words(kind, &kind.item()))
        .or_else(|| link_words(target, &body))
        .unwrap_or_else(|| act.to_string());
    let reaches = if reached.is_empty() {
        String::new()
    } else {
        format!(": {}", reached.join("; "))
    };
    let summary = match &account {
        Some(account) => format!("{act} on {account}{reaches}"),
        None => format!("{act}{reaches}"),
    };
    let act = format!("{act}{reaches}");
    let parked = approvals::Parked {
        route: target.to_string(),
        body,
        sent,
        account,
        act,
        summary,
        preview,
        stakes,
        agent,
        client: outside_client(request),
        pane,
        item,
        why: held.why,
        origin: read,
        scope: request.scope,
        key: None,
        order,
        awaiting,
        ask,
    };
    approvals.park(parked, window, clock().as_second())
}

/// The outside client `request` came from. A panel chat's act is the panel's:
/// it names none.
fn outside_client(request: &Request) -> Option<events::ClientRef> {
    (request.client.clone()).filter(|_| request.chat.is_none())
}

/// The account an agent's `draft/stage` or `draft/edit` names: `/verb/trading/<acct>/draft/{stage,edit}`.
fn staged_on(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/verb/trading/")?;
    let account =
        (rest.strip_suffix("/draft/stage")).or_else(|| rest.strip_suffix("/draft/edit"))?;
    (!account.is_empty() && !account.contains('/')).then_some(account)
}

/// The comparison a `draft/{stage,edit}` leaves its draft naming, checked before the
/// draft is heard: a stage's `compare` (400 `bad_ask` off the `agent` token, or naming
/// one the kernel no longer keeps), an edit naming `side` none, any other edit
/// `None`, the one recorded.
fn compare_named(
    request: &Request,
    scope: Scope,
    agents: &agents::Agents,
) -> Result<Option<Option<String>>, Reply> {
    if request.method != "POST" || staged_on(&request.path).is_none() {
        return Ok(None);
    }
    let body = serde_json::from_slice::<Value>(&request.body).unwrap_or_default();
    if request.path.ends_with("/draft/edit") {
        return Ok(body.get("side").map(|_| None));
    }
    let Some(id) = body["compare"].as_str() else {
        return Ok(Some(None));
    };
    if scope != Scope::Agent {
        return Err(bad_ask("compare is the agent's"));
    }
    if agents.compared(id).is_none() {
        return Err(bad_ask(format_args!("no compare {id}: compare again")));
    }
    Ok(Some(Some(id.to_owned())))
}

/// Each mark ([`agents::Agents::take`]) as a [`Sourced`]: a Desk custom's
/// badge as of now off its Desk's stored studies, each Desk's read once; a
/// written plugin's version and hosts as its read served them; a process
/// plugin's id.
fn sourced(marks: &[Served]) -> Vec<Sourced> {
    let desks = desks_dir::desks_dir();
    let mut studies = HashMap::new();
    (marks.iter())
        .map(|served| match served {
            Served::Desk(desk, name) => {
                let studies = studies.entry(*desk).or_insert_with(|| {
                    desks_dir::path_of(desks.as_deref(), &desk.to_string())
                        .map(|dir| crate::study::runs::studies(&dir))
                        .unwrap_or_default()
                });
                let mut sourced = Sourced::yours(name.clone());
                sourced.read(studies);
                sourced
            }
            Served::Written { name, reach } => Sourced::written(name.clone(), reach.clone()),
            Served::Plugin { id, shipped } => Sourced::plugin(id.clone(), *shipped),
        })
        .collect()
}

/// The order a held `account/market` body sends, as `account_verb` builds it.
pub(crate) fn market_kind(body: &Value) -> Option<OrderKind> {
    let order: MarketOrder = serde_json::from_value(body.clone()).ok()?;
    match item(&order.symbol).ok()? {
        Subject::Instrument(instrument) => Some(taji_trading::market_kind(
            instrument,
            order.side.0,
            order.qty,
            None,
        )),
        _ => None,
    }
}

/// A held link or agent-config act in words, off its body's venue or
/// provider word, env and platforms: `link <venue> paper`, `unlink <provider>`,
/// `connect claude-code`.
fn link_words(target: &str, body: &Value) -> Option<String> {
    let verb = match target {
        "link/venue/link" | "link/venue/oauth" | "link/venue/start" | "link/data/link" => "link",
        "link/venue/unlink" | "link/data/unlink" => "unlink",
        "link/data/reopen" => "reopen",
        "link/data/sign_out" => "sign out of",
        "link/venue/redirect" => return Some("finish the sign-in in flight".into()),
        "agent/detect" => return Some("detect the agent platforms".into()),
        "agent/connect" => "connect",
        "agent/disconnect" => "disconnect",
        _ => return None,
    };
    let mut words: Vec<&str> = if target.starts_with("agent/") {
        match body["platforms"].as_array() {
            Some(ids) => ids.iter().filter_map(Value::as_str).collect(),
            None => vec!["every agent platform found"],
        }
    } else {
        [
            body["venue"].as_str().or(body["provider"].as_str()),
            body["env"].as_str(),
        ]
        .into_iter()
        .flatten()
        .collect()
    };
    words.insert(0, verb);
    Some(words.join(" "))
}

/// `kind` without its exits, which not every row previews.
pub(crate) fn entry_of(kind: &OrderKind) -> OrderKind {
    let mut entry = kind.clone();
    let (OrderKind::Order { exits, .. } | OrderKind::Spread { exits, .. }) = &mut entry;
    exits.clear();
    entry
}

/// The card of an act that places no order: its words. `reached` is what the
/// gate found it reaches.
fn act_card(
    target: &str,
    body: &Value,
    account: Option<&str>,
    reached: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> stakes::Stakes {
    let row = |handle: &str| account_row(handle, answer);
    let on = match target.split('/').collect::<Vec<_>>()[..] {
        ["link", "accounts", handle, "approve"] => Some(handle),
        _ => account,
    };
    let side = on.and_then(row).as_ref().and_then(stakes::side_of_row);
    let mut body = body.clone();
    if target == "link/prefer"
        && let Some(alias) = (body["value"].as_str())
            .and_then(row)
            .map(|r| r["alias"].clone())
        && alias.as_str().is_some_and(|a| !a.is_empty())
    {
        body["value"] = alias;
    }
    stakes::of_act(target, &body, side, reached)
}

/// What a card asks the kernel: a method, a path and a body, for a status and
/// an answer.
pub(crate) type Ask<'a> = &'a dyn Fn(&str, &str, &Value) -> (u16, Value);

/// The card of `kind` as `account` is sent it, whoever shows it, and the
/// preview its figures are off: its door's own, else one of its entry asked
/// here. One refused leaves its figures out, its words the reason. `row` is the
/// account's `link.accounts` row; `built` the draft it is.
pub(crate) fn order_card(
    kind: &OrderKind,
    account: Option<&str>,
    row: &Value,
    built: Option<&Built>,
    preview: Option<Value>,
    ask: Ask<'_>,
) -> (stakes::Stakes, Value) {
    let class = kind.class().wire();
    let preview = match (preview, account) {
        (Some(preview), _) => Ok(preview),
        (None, None) => Err(String::new()),
        (None, Some(acct)) => {
            let entry = json!({ "account": acct, "kind": entry_of(kind) });
            match ask(
                "POST",
                &format!("/verb/trading/orders/{class}/preview"),
                &entry,
            ) {
                (200, preview) => Ok(preview),
                (_, refused) => Err(refused["reason"].as_str().unwrap_or_default().to_string()),
            }
        }
    };
    let on = |method: &str, path: &str, body: &Value| {
        let (status, answer) = ask(method, path, body);
        (status == 200).then_some(answer)
    };
    let held = (account)
        .and_then(|acct| {
            on(
                "GET",
                &format!("/read/trading/{acct}/account"),
                &Value::Null,
            )
        })
        .unwrap_or_default();
    let stands = match (built, account) {
        (Some(built), _) => built.stands.clone(),
        (None, None) => stakes::Stands::default(),
        (None, Some(acct)) => on(
            "POST",
            &format!("/verb/trading/{acct}/{DRAFT_STANDS}"),
            &json!(Standing { kind: kind.clone() }),
        )
        .and_then(|stands| serde_json::from_value(stands).ok())
        .unwrap_or_default(),
    };
    let order = built.map(|built| &built.order);
    let card = stakes::of_order(&stakes::OrderInputs {
        kind,
        preview: &preview,
        money: &held["money"],
        account: row,
        stands: &stands,
        taji_holds: built.map_or(&[], |built| &built.taji_holds),
        track: order.and_then(|order| order.track),
        rationale: order.and_then(|order| drafters_reason(&order.actor)),
        replaces: order.is_some_and(|order| order.replaces.is_some()),
        now: taji_types::clock::now(),
    });
    (card, preview.unwrap_or_default())
}

/// The order or plan a held trading act names, read now, as its handler
/// finds it: 404 `no_node` for an `orders/<id>` no node holds (an order of
/// ours, a venue's by its own id, or a plan's leg), 404 `no_plan` for a
/// `plans/discard` of a plan not written, 404 `unknown` for a position's word
/// that names no instrument. Whether the order still works, the plan is still
/// unarmed, or the position is held, is the send's to check.
fn resolved(
    target: &str,
    body: &[u8],
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Result<(), Reply> {
    let read = |path: &str| {
        let reply = answer(in_process(
            "GET",
            format!("/read/{path}"),
            Vec::new(),
            Scope::Agent,
        ))
        .settled();
        (reply.status == 200)
            .then(|| serde_json::from_slice::<Value>(&reply.body).ok())
            .flatten()
    };
    match target.split('/').collect::<Vec<_>>()[..] {
        ["trading", acct, "orders", id, _] => {
            let node = format!("trading/{acct}/orders/{id}");
            let leg = || {
                let plans = read(&format!("trading/{acct}/plans"))?;
                let legs = (plans.as_array()?.iter()).filter_map(|plan| plan["legs"].as_array());
                Some(legs.flatten().any(|leg| same_id(&leg["id"], &json!(id))))
            };
            if read(&node).is_some() || leg() == Some(true) {
                Ok(())
            } else {
                Err(no_node(&node))
            }
        }
        ["trading", acct, "plans", "discard"] => {
            let PlanItem { symbol, .. } = answers::ask(body)?;
            written_plan(&format!("trading/{acct}"), &symbol, "discard", answer).map(drop)
        }
        ["trading", acct, "positions", word, "close" | "reverse"] => {
            position_named(acct, word, answer)
                .map(drop)
                .ok_or_else(|| no_instrument(&taji_trading::unescape(word)))
        }
        _ => Ok(()),
    }
}

/// Whether the plan a `plans/arm` body on `node` (`trading/<acct>`) names
/// reads its `plan_rev` now: 404 `no_plan` with none, 409 `rev` when it
/// reads another, the handler's refusals for a body it would refuse.
fn plan_now(
    node: &str,
    body: &[u8],
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Result<(), Reply> {
    let arming: Arming = answers::ask(body)?;
    if written_plan(node, &arming.symbol, "arm", answer)? != arming.plan_rev {
        return Err(Reply::refusal(
            Code::Rev,
            "the plan changed since it was read; nothing armed",
        ));
    }
    Ok(())
}

/// The order a held `draft/place` on `acct` shows, [`Built`] as its send builds
/// it, and for one the body states what approving sends: that order, whatever
/// the ticket then holds. A staged draft is sent by its `rev`, as it was asked.
/// Else the place's own answer.
fn held_draft(
    acct: &str,
    request: &Request,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Result<(Built, Option<(String, Value)>), Reply> {
    let placing: DraftPlacing = answers::ask(&request.body)?;
    let node = format!("trading/{acct}");
    let mut ask = in_process(
        "POST",
        format!("/verb/{node}/{DRAFT_BUILD}"),
        request.body.clone(),
        request.scope,
    );
    ask.pane.clone_from(&request.pane);
    let answered = answer(ask).settled();
    let built = match serde_json::from_slice::<Built>(&answered.body) {
        Ok(built) if answered.status == 200 => built,
        _ => return Err(answered),
    };
    let sent = placing.intent_id.filter(|_| placing.draft.is_some());
    let sent = sent.map(|intent_id| BuiltPlacing {
        order: built.order.clone(),
        live: placing.assent.live(),
        held: placing.held == Some(true),
        intent_id,
        asked: asked(&parse(&request.body).unwrap_or_default()),
        reduces: built.stands.reduces(&built.kind),
    });
    let sent = sent.map(|sent| (format!("{node}/{DRAFT_PLACE_BUILT}"), json!(sent)));
    Ok((built, sent))
}

/// The reason an agent gave on its draft, `None` for none.
pub(crate) fn drafters_reason(actor: &Actor) -> Option<String> {
    match actor {
        Actor::Agent { rationale, .. } if !rationale.is_empty() => Some(rationale.clone()),
        _ => None,
    }
}

/// The `rev` of the plan on `symbol` under `node` (`trading/<acct>`), read
/// off its node: 404 `no_plan` "no plan on <item> to <verb>" with none.
fn written_plan(
    node: &str,
    symbol: &str,
    verb: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Result<u64, Reply> {
    let item = item(symbol)?;
    let tail = taji_trading::Plan::tail(&item);
    let plan = answer(in_process(
        "GET",
        format!("/read/{node}/{tail}"),
        Vec::new(),
        Scope::Agent,
    ))
    .settled();
    (plan.status == 200)
        .then(|| serde_json::from_slice::<Value>(&plan.body).ok()?["rev"].as_u64())
        .flatten()
        .ok_or_else(|| Reply::refusal(Code::NoPlan, format!("no plan on {item} to {verb}")))
}

/// The symbol of the position a `positions/<word>` target names on `acct`, as
/// [`TradingModel::position_symbol`] reads it; `None` names no instrument.
fn position_named(
    acct: &str,
    word: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Option<String> {
    let row = account_read(acct, &format!("account/positions/{word}"), answer);
    (row["symbol"].as_str().map(str::to_string))
        .or_else(|| taji_trading::position_symbol(&taji_trading::unescape(word)))
}

/// A `positions/<word>` door's refusal of a word that names no instrument.
fn no_instrument(word: &str) -> Reply {
    Reply::refusal(
        Code::Unknown,
        format!("{word} names no instrument; send an item (equity:SPY) or its symbol (SPY)"),
    )
}

/// The signed net `acct` holds on `symbol` now (a position row's `net`), `None` where the read finds none.
fn net_now(
    acct: &str,
    symbol: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Option<Value> {
    let row = answer(in_process(
        "GET",
        format!("/read/trading/{acct}/account/positions/{symbol}"),
        Vec::new(),
        Scope::Agent,
    ))
    .settled();
    (row.status == 200)
        .then(|| {
            serde_json::from_slice::<Value>(&row.body)
                .ok()?
                .get("net")
                .cloned()
        })
        .flatten()
}

/// What the agent's `orders/<id>/cancel`, `orders/cancel_all` or
/// `plans/disarm` on `trading/<acct>` withdraws of the account's protective
/// exits, read now, in words: `withdraws <exit>; …; leaves <n> <symbol>
/// shares bare`; `None` where it withdraws none. A protective exit is a
/// plan's leg (a level Taji holds among them), or an order working, `moving`,
/// held by Taji or held by the venue whose fill would reduce the position in
/// its instrument, an entry carrying exits once any of it filled. The shares
/// an exit leaves bare are those it covers, up to the position.
fn withdrawn(
    target: &str,
    body: &[u8],
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Option<String> {
    let parts: Vec<&str> = target.split('/').collect();
    let ["trading", acct, ref rest @ ..] = parts[..] else {
        return None;
    };
    let read = |path: &str| account_read(acct, path, answer);
    let positions = read("account")["positions"].take();
    let mut exits = Exits {
        nets: (positions.as_array().into_iter().flatten())
            .filter_map(|p| Some((p["symbol"].as_str()?.to_string(), decimal(&p["net"])?)))
            .collect(),
        ..Exits::default()
    };
    match rest {
        ["plans", "disarm"] => {
            let PlanItem { symbol, .. } = answers::ask(body).ok()?;
            let plan = read(&taji_trading::Plan::tail(&item(&symbol).ok()?));
            if plan["armed"] == true {
                exits.legs(&plan, |_| true);
            }
        }
        ["orders", "cancel_all"] => {
            for row in cancel_all_reaches(read) {
                exits.order(&row);
            }
        }
        ["orders", id, "cancel"] => {
            let plans = read("plans");
            let leg = (plans.as_array().into_iter().flatten()).find_map(|plan| {
                let legs = plan["legs"].as_array()?;
                let leg = legs.iter().find(|leg| same_id(&leg["id"], &json!(id)))?;
                Some((plan, leg["tranche"].clone()))
            });
            match leg {
                // A leg's cancel drops its pair.
                Some((plan, tranche)) => exits.legs(plan, |leg| leg["tranche"] == tranche),
                None => {
                    let row = read(&format!("orders/{id}"));
                    // The cancel goes to the order working in `id`'s stead.
                    exits.order(&match row["successor"].as_str() {
                        Some(live) => read(&format!("orders/{live}")),
                        None => row,
                    });
                }
            }
        }
        _ => {}
    }
    exits.words()
}

/// The account's `orders` rows a `cancel_all` cancels, off its `read`: the
/// working ones but the venue-held, which keep their own cancel, and each a
/// move has cancelled while the order in its stead is not listed yet.
fn cancel_all_reaches(read: impl Fn(&str) -> Value) -> Vec<Value> {
    let rows = |query: &str| match read(&format!("orders?{query}"))["rows"].take() {
        Value::Array(rows) => rows,
        _ => Vec::new(),
    };
    // Never acked, a `moving` order is the one placed in another's stead.
    let in_stead = |row: &Value| row["moving"] == true && row["acked_utc"].is_null();
    // Read first: a move that settles between the reads is in one of them.
    let mut moving = rows("limit=10000");
    moving.retain(|row| row["moving"] == true && !in_stead(row));
    let mut reached = rows("working=1");
    reached.retain(|row| row["venue_held"] != true);
    let mut placed: Vec<String> = (reached.iter())
        .filter(|row| in_stead(row))
        .map(order_head)
        .collect();
    moving.retain(|row| {
        let listed = (reached.iter())
            .any(|on| [&row["intent_id"], &row["successor"]].contains(&&on["intent_id"]));
        // `successor` is null until the place is accepted: its order tells it.
        let stood_for = placed.iter().position(|head| *head == order_head(row));
        !listed && stood_for.map(|at| placed.swap_remove(at)).is_none()
    });
    reached.append(&mut moving);
    reached
}

/// What the agent's act on `target` (`trading/<acct>/…`) reaches of orders
/// Taji did not place, read now, in words; `None` where it reaches none. An
/// `orders/<id>/{reprice,cancel}` of a row `venue_held` or `adopted`:
/// `<SIDE> <qty> <symbol> at <price>, placed outside Taji`, a reprice's
/// `… from <price> to <price>[ (<leg>)], …`. What an `orders/cancel_all`
/// (working rows `adopted`) or a `positions/<symbol>/{close,reverse}` (those
/// on `<symbol>`) would cancel: `withdraws <n> orders placed outside Taji
/// (<ids>)`.
fn outside(
    target: &str,
    body: &[u8],
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Option<String> {
    let parts: Vec<&str> = target.split('/').collect();
    let ["trading", acct, ref rest @ ..] = parts[..] else {
        return None;
    };
    let read = |path: &str| account_read(acct, path, answer);
    let withdraws = |ids: Vec<String>| {
        let n = ids.len();
        (n > 0).then(|| {
            let orders = if n == 1 { "order" } else { "orders" };
            format!(
                "withdraws {n} {orders} placed outside Taji ({})",
                ids.join(", ")
            )
        })
    };
    let working = |on: &dyn Fn(&Value) -> bool| {
        let rows = read("orders?working=1")["rows"].take();
        withdraws(
            (rows.as_array().into_iter().flatten())
                .filter(|row| row["adopted"] == true && on(row))
                .filter_map(|row| Some(row["intent_id"].as_str()?.to_string()))
                .collect(),
        )
    };
    match rest {
        ["orders", "cancel_all"] => working(&|_| true),
        ["positions", word, "close" | "reverse"] => {
            let symbol = position_named(acct, word, answer)?;
            working(&|row| match row_kind(row) {
                Ok(OrderKind::Order { instrument, .. }) => instrument.id() == symbol,
                _ => false,
            })
        }
        ["orders", id, act @ ("reprice" | "cancel")] => {
            let row = read(&format!("orders/{id}"));
            let venue_held = row["venue_held"] == true;
            if !venue_held && row["adopted"] != true {
                return None;
            }
            let price = row[if venue_held { "price" } else { "price_now" }].as_str();
            let moves = match *act {
                "reprice" => {
                    let body: Value = serde_json::from_slice(body).unwrap_or_default();
                    let to = match &body["price"] {
                        Value::String(price) => price.clone(),
                        price => price.to_string(),
                    };
                    let from = match body["leg"].as_str() {
                        // The venue-held row serves no member's price.
                        Some(leg) => (row["held"].as_array().into_iter().flatten())
                            .find(|held| {
                                held["leg"] == leg
                                    && held["tranche"].as_u64().unwrap_or(0)
                                        == body["tranche"].as_u64().unwrap_or(0)
                            })
                            .and_then(|held| held["price"].as_str()),
                        None => price,
                    };
                    let from = from.map(|from| format!(" from {from}"));
                    let leg = body["leg"].as_str().map(|leg| format!(" ({leg})"));
                    format!(
                        "{} to {to}{}",
                        from.unwrap_or_default(),
                        leg.unwrap_or_default()
                    )
                }
                _ => price
                    .map(|price| format!(" at {price}"))
                    .unwrap_or_default(),
            };
            Some(format!("{}{moves}, placed outside Taji", order_head(&row)))
        }
        _ => None,
    }
}

/// `GET /read/trading/<acct>/<path>` as the agent, `null` unless 200.
fn account_read(
    acct: &str,
    path: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Value {
    let reply = answer(in_process(
        "GET",
        format!("/read/trading/{acct}/{path}"),
        Vec::new(),
        Scope::Agent,
    ))
    .settled();
    (reply.status == 200)
        .then(|| serde_json::from_slice::<Value>(&reply.body).ok())
        .flatten()
        .unwrap_or_default()
}

/// An `orders` row's side, size and instrument: `BUY 5 AMD`, a spread's
/// `<qty> <item>`, a venue-held row's off its own fields.
fn order_head(row: &Value) -> String {
    let text = |key: &str| row[key].as_str().unwrap_or_default().to_string();
    match row_kind(row) {
        Ok(OrderKind::Order {
            instrument,
            side,
            qty,
            ..
        }) => format!("{} {qty} {}", side_word(side), instrument.id()),
        Ok(OrderKind::Spread { qty, .. }) => format!("{qty} {}", text("item")),
        Err(_) => {
            let side = serde_json::from_value::<Side>(row["side"].clone());
            format!(
                "{} {} {}",
                side.map_or("", side_word),
                text("qty"),
                text("symbol")
            )
        }
    }
}

/// An `orders` row's kind: a placed row carries its intent's, one Taji
/// holds the kind itself.
fn row_kind(row: &Value) -> serde_json::Result<OrderKind> {
    serde_json::from_value(row["intent"].get("kind").unwrap_or(&row["kind"]).clone())
}

/// A side as an order's words spell it.
fn side_word(side: Side) -> &'static str {
    match side {
        Side::Buy => "BUY",
        Side::Sell => "SELL",
    }
}

/// The protective exits [`withdrawn`] finds.
#[derive(Default)]
struct Exits {
    /// Each position's signed net, by its symbol.
    nets: HashMap<String, Decimal>,
    words: Vec<String>,
    /// The shares the exits cover, by symbol.
    covers: BTreeMap<String, Decimal>,
}

impl Exits {
    /// Whether a `side` fill on `symbol` reduces the position.
    fn reduces(&self, symbol: &str, side: Side) -> bool {
        let net = self.nets.get(symbol).copied().unwrap_or_default();
        match side {
            Side::Buy => net < Decimal::ZERO,
            Side::Sell => net > Decimal::ZERO,
        }
    }

    fn cover(&mut self, symbol: String, qty: Decimal) {
        *self.covers.entry(symbol).or_default() += qty;
    }

    /// The legs of `plan` (a `plans` row) that `pick` takes, each tranche's shares once.
    fn legs(&mut self, plan: &Value, pick: impl Fn(&Value) -> bool) {
        let item = plan["symbol"].as_str().unwrap_or_default();
        let symbol = item
            .split_once(':')
            .map_or(item, |(_, key)| key)
            .to_string();
        let mut tranches = HashSet::new();
        for leg in (plan["legs"].as_array().into_iter().flatten()).filter(|leg| pick(leg)) {
            let word = |key: &str| leg[key].as_str().unwrap_or_default().to_string();
            self.words.push(format!(
                "{} {} {} on {symbol}",
                word("label"),
                word("leg").to_lowercase(),
                word("price")
            ));
            if tranches.insert(word("tranche")) {
                self.cover(symbol.clone(), decimal(&leg["qty"]).unwrap_or_default());
            }
        }
    }

    /// One `orders` row, where it is a protective exit still working or `moving`.
    fn order(&mut self, row: &Value) {
        if row["venue_held"] == true {
            let side = serde_json::from_value::<Side>(row["side"].clone());
            if let (Some(symbol), Ok(side), Some(qty)) =
                (row["symbol"].as_str(), side, decimal(&row["qty"]))
                && row["cancelable"] == true
                && self.reduces(symbol, side)
            {
                let id = row["order_id"].as_str().unwrap_or_default();
                self.words.push(format!(
                    "{} {qty} {symbol} (the venue's {id})",
                    side_word(side)
                ));
                self.cover(symbol.to_string(), qty);
            }
            return;
        }
        if row["moving"] != true && (row["ended_utc"].is_number() || !row["why"].is_null()) {
            return;
        }
        let Ok(kind) = row_kind(row) else {
            return;
        };
        let filled = decimal(&row["filled_qty"]).unwrap_or_default();
        let (carries, legs) = match &kind {
            OrderKind::Order {
                instrument,
                side,
                entry,
                exits,
                ..
            } => (
                entry.is_some() && !exits.is_empty(),
                vec![(instrument.id(), *side, Decimal::ONE)],
            ),
            OrderKind::Spread { legs, exits, .. } => (
                !exits.is_empty(),
                (legs.iter())
                    .map(|leg| (leg.instrument.id(), leg.side, Decimal::from(leg.ratio)))
                    .collect(),
            ),
        };
        let covered: Vec<(String, Decimal)> = if carries && filled > Decimal::ZERO {
            (legs.into_iter())
                .map(|(symbol, _, ratio)| (symbol, filled * ratio))
                .collect()
        } else {
            let rests = decimal(&row["resting_qty"]).unwrap_or(kind.qty() - filled);
            (legs.into_iter())
                .filter(|(symbol, side, _)| self.reduces(symbol, *side))
                .map(|(symbol, _, ratio)| (symbol, rests * ratio))
                .collect()
        };
        if covered.is_empty() {
            return;
        }
        let at = row["price_now"]
            .as_str()
            .map(|price| format!(" at {price}"));
        let levels: Vec<String> = match row["held"].as_array() {
            Some(held) => (held.iter())
                .map(|leg| {
                    let word = |key: &str| leg[key].as_str().unwrap_or_default();
                    format!(" {} {}", word("leg"), word("price"))
                })
                .collect(),
            None => (kind.tranches().iter())
                .flat_map(|t| {
                    let take = t.take.map(|take| format!(" take {take}"));
                    take.into_iter().chain([format!(" stop {}", t.stop.price)])
                })
                .collect(),
        };
        let id = row["intent_id"].as_str().unwrap_or_default();
        self.words.push(format!(
            "{}{}{} ({id})",
            order_head(row),
            at.unwrap_or_default(),
            levels.concat()
        ));
        for (symbol, qty) in covered {
            self.cover(symbol, qty);
        }
    }

    /// `withdraws <exit>; …; leaves <n> <symbol> shares bare`, `None` with no exit.
    fn words(self) -> Option<String> {
        if self.words.is_empty() {
            return None;
        }
        let bare: Vec<String> = (self.covers.iter())
            .filter_map(|(symbol, covers)| {
                let net = self.nets.get(symbol).copied().unwrap_or_default().abs();
                let bare = (*covers).min(net).normalize();
                (bare > Decimal::ZERO).then(|| format!("{bare} {symbol} shares"))
            })
            .collect();
        let bare = if bare.is_empty() {
            "no shares".to_string()
        } else {
            bare.join(", ")
        };
        Some(format!(
            "withdraws {}; leaves {bare} bare",
            self.words.join("; ")
        ))
    }
}

/// A decimal a read serves as a string.
fn decimal(value: &Value) -> Option<Decimal> {
    value.as_str()?.parse().ok()
}

/// The wall clock's Unix second.
fn now() -> i64 {
    taji_types::clock::now().as_second()
}

/// A request the wire asks the app itself, as `scope`, with no token.
pub fn in_process(method: &str, path: String, body: Vec<u8>, scope: Scope) -> Request {
    Request {
        method: method.into(),
        path,
        body,
        token: None,
        scope,
        hand: false,
        nonce: None,
        origin: None,
        upgrade: None,
        ws_key: None,
        accept_encoding: None,
        chat: None,
        client: None,
        by: None,
        asked: None,
        pane: None,
    }
}

/// The account a gated trading verb acts on: its `{account}` segment, or
/// the `account` an order door's body names; `None` when it names none.
fn account_of(target: &str, body: &[u8]) -> Option<String> {
    match target.strip_prefix("trading/orders/") {
        Some(door) => {
            placing(order_class(door.split('/').next()?)?, body)
                .ok()?
                .account
        }
        None => Some(
            target
                .strip_prefix("trading/")?
                .split('/')
                .next()?
                .to_string(),
        ),
    }
}

/// `handle`'s row on `GET /read/link/accounts`, `None` where no row has it.
fn account_row(
    handle: &str,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Option<Value> {
    let rows = answer(in_process(
        "GET",
        "/read/link/accounts".into(),
        Vec::new(),
        Scope::Local,
    ))
    .settled();
    let rows: Value = serde_json::from_slice(&rows.body).ok()?;
    (rows.as_array()?.iter())
        .find(|row| row["id"] == handle)
        .cloned()
}

/// Whether `account`'s approvals are on, and whether its row is live, read off
/// `GET /read/link/accounts`: on and `None` for no account, 404 `account` for a
/// handle no row has.
fn approvals_on(
    account: Option<String>,
    answer: &Arc<dyn Fn(Request) -> Reply + Send + Sync>,
) -> Result<(bool, Option<bool>), Reply> {
    let Some(account) = account else {
        return Ok((true, None));
    };
    match account_row(&account, answer) {
        Some(row) => Ok((
            row["approvals"] != Value::Bool(false),
            Some(row["live"] == Value::Bool(true)),
        )),
        None => {
            let (status, refused) = route_refused(&Refusal::Unknown(account));
            Err(Reply::of(status, &refused))
        }
    }
}

/// The window's order-act budget (`packages/plugin/trade/acts.ts`'s `PLACE_BUDGET_MS`)
/// plus clock-skew slack: an `expires_ms` further ahead of the kernel's clock than
/// this is refused so a fast sender clock cannot stretch the give-up window.
const PLACE_BUDGET_MS: i64 = 15_000;
const EXPIRY_SLACK_MS: i64 = 5_000;
const MAX_EXPIRY_AHEAD_MS: i64 = PLACE_BUDGET_MS + EXPIRY_SLACK_MS;

/// 409 `expired` when a trading act reached the kernel after its body's
/// `expires_ms` (Unix ms), or 400 `bad_ask` when `expires_ms` is more than
/// `PLACE_BUDGET_MS + EXPIRY_SLACK_MS` ahead of the kernel's clock. Judged
/// here, before an approval parks it, so the approved send is never refused
/// for the time it waited.
fn expired(target: &str, body: &[u8], now: jiff::Timestamp) -> Option<Reply> {
    let expires_ms = target
        .starts_with("trading/")
        .then(|| serde_json::from_slice::<Value>(body).ok()?["expires_ms"].as_i64())
        .flatten()?;
    let now_ms = now.as_millisecond();
    let late = now_ms.saturating_sub(expires_ms);
    if late > 0 {
        let at = jiff::Timestamp::from_millisecond(expires_ms).unwrap_or(jiff::Timestamp::MIN);
        return Some(Reply::refusal(
            Code::Expired,
            format_args!(
                "expired at {}, arrived {} s late; nothing was sent",
                at.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%H:%M:%S"),
                late.saturating_add(999) / 1000,
            ),
        ));
    }
    let ahead = expires_ms.saturating_sub(now_ms);
    (ahead > MAX_EXPIRY_AHEAD_MS).then(|| {
        Reply::refusal(
            Code::BadAsk,
            format_args!(
                "expires_ms is {} s ahead of the kernel's clock (max {} s); nothing was sent",
                ahead.saturating_add(999) / 1000,
                MAX_EXPIRY_AHEAD_MS / 1000,
            ),
        )
    })
}

/// A `trading/**` verb whose body holds `one_click` (any value but `false`:
/// the user was shown no confirmation) when One-click trading is not `on`:
/// 409 `one_click_off`, whatever the client believed the setting was.
fn one_click_refusal(target: &str, body: &[u8], on: bool) -> Option<Reply> {
    let flagged = target.starts_with("trading/")
        && serde_json::from_slice::<Value>(body).is_ok_and(|body| {
            body.get("one_click")
                .is_some_and(|flag| *flag != Value::Bool(false))
        });
    (flagged && !on).then(|| {
        Reply::refusal(
            Code::OneClickOff,
            "One-click trading is off: confirm the order, or turn it on in the chart's settings",
        )
    })
}

/// Each served line a test's connection logged, in order: `log` has no scoped
/// sink, and the test logger keeps warnings only.
#[cfg(test)]
pub(crate) static SERVED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// [`served`]'s line, at its level.
fn log_served(route: &str, bytes: usize, spent: std::time::Duration) {
    let (level, line) = served(route, bytes, spent);
    #[cfg(test)]
    if let Ok(mut lines) = SERVED.lock() {
        lines.push(line.clone());
    }
    match level {
        log::Level::Info => log::info!("{line}"),
        _ => log::debug!(target: crate::telemetry::TIMING, "{line}"),
    }
}

/// The route a served line names: `GET /` always, the bridge's per-call
/// floor; any other only while `timing` is on.
fn served_route(request: &Request, timing: bool) -> Option<String> {
    let root = request.method == "GET" && request.path == "/";
    (root || timing).then(|| format!("{} {}", request.method, request.path))
}

/// The line one answered request logs, from its read to its last byte
/// written (queueing, the loop's answer and any pending wait in it):
/// `GET /` at info, any other at [`crate::telemetry::TIMING`]'s debug.
fn served(route: &str, bytes: usize, spent: std::time::Duration) -> (log::Level, String) {
    let line = format!(
        "{route} {bytes} bytes in {:.2} ms",
        spent.as_secs_f64() * 1000.0
    );
    let level = if route == "GET /" {
        log::Level::Info
    } else {
        log::Level::Debug
    };
    (level, line)
}

/// [`read_hosted`]'s request alone.
#[cfg(test)]
fn read_request(
    reader: &mut impl BufRead,
    door: &Door,
    heard: impl Fn(&str) -> bool,
) -> Result<Option<Request>, Reply> {
    Ok(read_hosted(reader, door, heard)?.map(|(request, ..)| request))
}

/// A request, its frames host's plugin id and its `x-taji-pane`, as [`read_hosted`] reads them.
type Hosted = (Request, Option<String>, Option<String>);

/// A request, `<id>` of its `Host: <label>.localhost` (the label decoded, `-0` to `_` and `-1` to `-`) on the first door:
/// plugin `<id>`'s own frames host, which [`connection`] judges, and its
/// `x-taji-pane`, which [`connection`] resolves once the token is. `Ok(None)`
/// when the connection said nothing or died; `Err` when it said
/// something this cannot answer for. A token is judged on its head by
/// `heard`, so an unheard one holds no read of its body: the phone's door
/// refuses it here, and on the local door the routes that take no token
/// read no body and the rest refuse it.
fn read_hosted(
    reader: &mut impl BufRead,
    door: &Door,
    heard: impl Fn(&str) -> bool,
) -> Result<Option<Hosted>, Reply> {
    let mut head = std::io::Read::take(reader, MAX_HEAD as u64);
    let mut line = String::new();
    if !head_line(&mut head, &mut line)? {
        return Ok(None);
    }
    let mut words = line.trim_end().split(' ');
    let (Some(method), Some(target), Some(_version)) = (words.next(), words.next(), words.next())
    else {
        return Err(bad_ask("malformed request line"));
    };
    let (method, target) = (method.to_string(), target.to_string());

    let (mut length, mut token, mut nonce) = (0usize, None, None);
    let (mut origin, mut upgrade, mut ws_key, mut chat) = (None, None, None, None);
    let (mut accept_encoding, mut pane) = (None, None);
    let (mut client, mut foreign, mut hosted, mut tokens) = (None, false, false, 0);
    let mut host = None;
    let mut caller = remote::Caller::default();
    loop {
        let mut header = String::new();
        if !head_line(&mut head, &mut header)? {
            return Ok(None);
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("content-length") {
            length = value
                .trim()
                .parse()
                .map_err(|_| bad_ask("content-length is not a length"))?;
        } else if name.eq_ignore_ascii_case("x-taji-token") {
            token = Some(value.trim().to_string());
            tokens += 1;
        } else if name.eq_ignore_ascii_case("x-taji-chat") {
            chat = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("x-taji-pane") {
            pane = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("x-taji-client") {
            client = events::ClientRef::told(value.trim());
        } else if name.eq_ignore_ascii_case("x-taji-nonce") {
            nonce = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("origin") {
            origin = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("upgrade") {
            upgrade = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("sec-websocket-key") {
            ws_key = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("accept-encoding") {
            accept_encoding = Some(value.trim().to_string());
        } else if name.eq_ignore_ascii_case("host") {
            let value = value.trim();
            let framed = (matches!(door, Door::Local).then(|| framed_host(value))).flatten();
            // A frames host is judged against what is installed, so it comes alone.
            foreign |= hosted && (framed.is_some() || host.is_some())
                || framed.is_none() && !door.hears(Some(value));
            host = framed;
            hosted = true;
        } else {
            caller.heard(name, value.trim());
        }
    }
    if let Door::Remote {
        conn: Some(conn), ..
    } = door
    {
        let _ = conn.caller.set(caller);
    }
    if method == "CONNECT" || target.starts_with("http://") || target.starts_with("https://") {
        return Err(Reply::refusal(
            Code::NotAProxy,
            "Taji's wire is not a proxy",
        ));
    }
    if foreign || !hosted && !door.hears(None) {
        let reason = match door {
            Door::Local => "the Host is not loopback".to_string(),
            Door::Remote { host, .. } => format!("the Host is not {host}"),
        };
        return Err(Reply::refusal(Code::Host, reason));
    }
    // The sidecar reads the first, and this the last.
    if tokens > 1 && matches!(door, Door::Remote { .. }) {
        return Err(bad_ask("one x-taji-token"));
    }
    let heard = token.as_deref().is_some_and(heard);
    let remote = matches!(door, Door::Remote { .. });
    if remote {
        match token {
            Some(_) if !heard => return Err(remote::Refused::Token.reply()),
            None if !tokenless(&method, &target, upgrade.as_deref()) => return Err(unheard()),
            _ => {}
        }
    }
    let mut body = Vec::new();
    if heard || remote {
        if length > MAX_BODY {
            return Err(Reply::refusal(
                Code::TooLarge,
                "the body is larger than 16 MiB",
            ));
        }
        body = vec![0u8; length];
        if head.into_inner().read_exact(&mut body).is_err() {
            return Ok(None);
        }
    }
    Ok(Some((
        Request {
            method,
            path: target,
            body,
            token,
            scope: Scope::Agent,
            hand: false,
            nonce,
            origin,
            upgrade,
            ws_key,
            accept_encoding,
            chat,
            client,
            by: None,
            asked: None,
            pane: None,
        },
        host,
        pane,
    )))
}

/// One line of a head off `head` into `line`, `false` once the client has
/// hung up; past the head's cap, 431.
fn head_line(head: &mut std::io::Take<impl BufRead>, line: &mut String) -> Result<bool, Reply> {
    let read = head.read_line(line).unwrap_or(0);
    if head.limit() == 0 && !line.ends_with('\n') {
        return Err(Reply::refusal(
            Code::HeadTooLarge,
            "the head is larger than 64 KiB",
        ));
    }
    Ok(read > 0)
}

/// What the phone's door hears with no token: the sidecar's list
/// (`plugins/tailscale/sidecar/main.go`), sockets included, which auth by
/// their first message.
fn tokenless(method: &str, target: &str, upgrade: Option<&str>) -> bool {
    let path = target.split('?').next().unwrap_or_default();
    match method {
        "GET" => {
            let icon = (path.strip_prefix("/app/icon-"))
                .and_then(|rest| rest.strip_suffix(".png"))
                .is_some_and(|name| !name.contains('/'));
            // Its key is judged where it is served.
            let framed = (path.strip_prefix("/plugin/"))
                .and_then(|rest| rest.split_once('/'))
                .is_some_and(|(id, asked)| {
                    !id.is_empty()
                        && (matches!(asked, "frame" | "mark")
                            || asked
                                .strip_prefix("ui/")
                                .is_some_and(|file| !file.is_empty() && !file.contains('/')))
                });
            matches!(
                path,
                "/app/"
                    | "/app/pair"
                    | "/app/sw.js"
                    | "/app/offline.html"
                    | "/app/manifest.webmanifest"
                    | "/app/frame/kit.css"
            ) || icon
                || framed
                || path.strip_prefix("/app/").is_some_and(app::is_logo)
                || path
                    .strip_prefix("/app/assets/")
                    .is_some_and(|file| !file.is_empty())
                || path.starts_with("/ws/")
                    && upgrade.is_some_and(|upgrade| upgrade.eq_ignore_ascii_case("websocket"))
        }
        "POST" => matches!(
            path,
            "/verb/remote/challenge"
                | "/verb/remote/pair/options"
                | "/verb/remote/pair"
                | routes::APP_TOKEN
        ),
        _ => false,
    }
}

/// The phone's door's answer to what it does not hear: the address is
/// public, so nothing but a 404 with no body.
fn unheard() -> Reply {
    Reply {
        status: 404,
        content_type: "text/plain",
        body: Vec::new(),
        pending: None,
        served: Vec::new(),
        data_origin: Vec::new(),
    }
}

/// The plugin id of a `Host` naming `<label>.localhost`, any port: one label,
/// which Chromium resolves to loopback itself and groups frames by (D1), off
/// `frames_label`'s form alone.
fn framed_host(host: &str) -> Option<String> {
    let name = host.split(':').next().unwrap_or_default();
    let label = name.strip_suffix(".localhost")?;
    let mut id = String::with_capacity(label.len());
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        match c {
            '-' => id.push(match chars.next()? {
                '0' => '_',
                '1' => '-',
                _ => return None,
            }),
            'a'..='z' | '0'..='9' => id.push(c),
            _ => return None,
        }
    }
    (!id.is_empty()).then_some(id)
}

/// Plugin `id`'s frames host label: a CSP host source holds only letters,
/// digits and `-`, and an id may hold `_`, so `_` is `-0` and `-` is `-1`,
/// one label per id (`framesAt` in `packages/plugin/state/wire.ts` too).
fn frames_label(id: &str) -> String {
    id.replace('-', "-1").replace('_', "-0")
}

/// A `Host` naming `127.0.0.1` or `localhost`, any port. The port is not
/// compared: a rebound name changes the name, not the port.
fn loopback(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

/// Every answer's head, the one place one is written: the status, no
/// keep-alive, `Date` (so remote clients can stamp deadlines on the kernel's
/// clock), `nosniff`, no referrer, this kernel's version as `x-taji-version`
/// (which a client built for another refuses on; the bridge does), the wire's
/// as `x-taji-api`, `Strict-Transport-Security` on the phone's door
/// (`remote`), and `Cache-Control: no-store` unless `fields` sets its own
/// `Cache-Control`, then `fields`, each `Name: value\r\n`.
fn head(status: u16, remote: bool, fields: &str) -> String {
    let date = taji_types::clock::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .strftime("%a, %d %b %Y %H:%M:%S GMT");
    let hsts = if remote {
        "Strict-Transport-Security: max-age=31536000\r\n"
    } else {
        ""
    };
    let cache = if fields.contains("Cache-Control:") {
        ""
    } else {
        "Cache-Control: no-store\r\n"
    };
    format!(
        "HTTP/1.1 {status} {}\r\nConnection: close\r\nDate: {date}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nx-taji-version: {}\r\nx-taji-api: {}\r\n{hsts}{cache}{fields}\r\n",
        reason(status),
        crate::VERSION,
        routes::API,
    )
}

fn write_reply(out: &TcpStream, door: &Door, reply: &Reply) -> std::io::Result<()> {
    write_fields(out, door, reply, "")
}

/// [`write_reply`] with `fields`, each line ending `\r\n`, in its head, and
/// `x-taji-untrusted` where it carries a [`DataOrigin`], each entry
/// joined `, `.
fn write_fields(
    mut out: &TcpStream,
    door: &Door,
    reply: &Reply,
    fields: &str,
) -> std::io::Result<()> {
    let head = head(
        reply.status,
        matches!(door, Door::Remote { .. }),
        &format!(
            "{fields}{}Content-Type: {}\r\nContent-Length: {}\r\n",
            if reply.data_origin.is_empty() {
                String::new()
            } else {
                let fields: Vec<String> = reply.data_origin.iter().map(DataOrigin::field).collect();
                format!("x-taji-untrusted: {}\r\n", fields.join(", "))
            },
            reply.content_type,
            reply.body.len(),
        ),
    );
    // The body would wait on the head's acknowledgement, which a client delays.
    out.set_nodelay(true)?;
    out.write_all(head.as_bytes())?;
    out.write_all(&reply.body)?;
    out.flush()?;
    // RFC 9112 §9.6's staged close: closed with request bytes unread, the
    // connection is reset, and on Windows the reset discards the reply the
    // client has not yet read.
    out.shutdown(std::net::Shutdown::Write)?;
    let mut rest = Until {
        stream: out,
        until: Some(std::time::Instant::now() + LINGER),
    };
    let _ = std::io::copy(&mut rest, &mut std::io::sink());
    Ok(())
}

const OFFLINE_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// What the page may load: its own origin, and nothing inline; scripts only
/// from the bundle's `assets/`, under each of `origins` (the names its door
/// answers), since under `'self'` the page would run a plugin's
/// `/plugin/<id>/ui/index.js` with its token; its sockets on each origin, which
/// not every browser reads `'self'` as; `data:` images for `base.css`'s noise
/// and a sent question's images, `blob:` for the ones the page itself holds in
/// the Agent panel's composer; no HTML sink takes a string, and the one Trusted
/// Types policy, `sw`, passes the phone's `/app/sw.js` alone (`ui/src/app.tsx`),
/// a worker from the page's own origin; and where plugin hosts are heard on
/// `hosts`, the port, a frame on any `<label>.localhost` beside its own origin.
fn csp(origins: &[String], hosts: Option<u16>) -> String {
    let scripts: Vec<String> = origins.iter().map(|o| format!("{o}/app/assets/")).collect();
    let sockets: Vec<String> = origins
        .iter()
        .map(|o| o.replacen("http", "ws", 1))
        .collect();
    let frames = hosts.map_or_else(String::new, |port| {
        format!("frame-src 'self' http://*.localhost:{port}; ")
    });
    format!(
        "default-src 'self'; script-src {}; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self' {}; {frames}frame-ancestors 'none'; base-uri 'none'; form-action 'none'; object-src 'none'; worker-src 'self'; require-trusted-types-for 'script'; trusted-types sw",
        scripts.join(" "),
        sockets.join(" "),
    )
}

/// An installed plugin.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstalledPlugin {
    /// The plugin's id, as `GET /read/plugins` rows it.
    pub id: String,
}

/// A plugin to enable, and for one shipped with this build that waits for
/// your consent, the `digest` its row's `consent` carries.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginEnable {
    /// The plugin's id, as `GET /read/plugins` rows it.
    pub id: String,
    /// Its row's `consent.digest`, your consent to its lines; absent for any other plugin.
    #[serde(default)]
    pub digest: Option<String>,
}

/// A fault Taji's window caught in a written plugin's pane.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaneFault {
    /// The plugin's id, as `GET /read/plugins` rows it.
    pub plugin: String,
    /// What the pane threw; its first 200 characters are kept.
    pub message: String,
    /// The throw's stack as the frame's page wrote it: its first frame in the pane's own modules places the fault.
    pub stack: String,
}

/// A plugin's own data budget, set by hand.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginBudget {
    /// The plugin's id, as `GET /read/plugins` rows it.
    pub id: String,
    /// USD, a decimal string ≥ 0.
    pub data_budget: String,
}

/// A registry offer the user consents to install.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginInstall {
    /// The offer's plugin id.
    pub id: String,
    /// The offer's version.
    pub version: String,
    /// The offer's `digest`, the user's consent to its lines.
    pub consent: String,
}

/// A written plugin's next version.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginWrite {
    /// The head the caller read, `null` for a new id.
    pub base: Option<u32>,
    /// The plugin's files, `taji-plugin.toml` among them: 96 at most, 1 MiB of text in all.
    pub files: Vec<crate::written::File>,
    /// What this version changes, kept with it: 1 KiB at most.
    pub note: String,
    /// `<other id>` or `<other id>@<n>`, a written plugin whose files (its head's, or version `n`'s) this write starts from, each of `files` in place of the one its path names, with `base: null`; or a forkable Taji pane's kind (`chain`), whose files it starts from as that, or, with `base` the head of a fork of it, re-bases it, `files` the whole version. `taji-plugin.toml`'s `id` must read this plugin's. `null` when absent.
    pub from: Option<String>,
}

/// Replacements in a written plugin's head, written as its next version.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginEdit {
    /// The head the caller read.
    pub base: u32,
    /// Applied in order, each to its file as the ones before it left it; all or none.
    pub edits: Vec<crate::written::Edit>,
    /// What this version changes, kept with it: 1 KiB at most.
    pub note: String,
}

/// Files to check as a write of them would, storing nothing.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginCheck {
    /// The plugin's files, `taji-plugin.toml` among them: 96 at most, 1 MiB of text in all.
    pub files: Vec<crate::written::File>,
}

/// The version of a written plugin to seat.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginSeat {
    /// The version, as `GET /read/plugins/<id>/versions` lists it.
    pub version: u32,
    /// Whether each new head is seated; `true` when absent.
    #[serde(default = "follows")]
    pub follow: bool,
}

fn follows() -> bool {
    true
}

/// The version of a Desk custom or saved playbook to seat.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeskSeat {
    /// The version, as its `versions` read lists it.
    pub version: u32,
}

/// A Desk custom's or saved playbook's versions, and the one that runs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct DeskVersions {
    /// The newest version; `null` holding none.
    pub head: Option<u32>,
    /// The version that runs: the seated one where it is held, else `head`.
    pub seated: Option<u32>,
    /// Oldest first.
    pub versions: Vec<DeskVersion>,
}

/// One version of a Desk custom or saved playbook.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct DeskVersion {
    /// Its number, the first 1, each write's one above the last.
    pub version: u32,
    /// The note its write carried; empty with none.
    pub note: String,
    /// When it was stored.
    pub at_utc: i64,
    /// Whether it compiled: `false` for a custom's version held uncompiled,
    /// which no seat takes; a playbook's always `true`.
    pub runs: bool,
    /// Kernel-written sentences naming each expected-answer case this version changed or dropped against the one before it; empty for the first version, when none did, and for a playbook's.
    pub expected_changed: Vec<String>,
}

/// `plugins/<id>/{write,edit,check,seat,provisional}`, awaited on the runtime.
fn plugin_written(id: &str, verb: &str, body: &[u8], ctx: &WireCtx<'_>) -> Reply {
    fn answer<T: serde::Serialize>(done: Result<T, Reply>) -> Reply {
        done.map_or_else(|refused| refused, |done| Reply::of(200, &done))
    }
    let (installed, id) = (ctx.installed.clone(), id.to_string());
    match verb {
        "write" => match answers::ask(body) {
            Ok(PluginWrite {
                base,
                files,
                note,
                from,
            }) => awaited(ctx.spawn, async move {
                answer(
                    installed
                        .write(&id, base, files, &note, from.as_deref())
                        .await,
                )
            }),
            Err(reply) => reply,
        },
        "edit" => match answers::ask(body) {
            Ok(PluginEdit { base, edits, note }) => awaited(ctx.spawn, async move {
                answer(installed.edit(&id, base, edits, &note).await)
            }),
            Err(reply) => reply,
        },
        "check" => match answers::ask(body) {
            Ok(PluginCheck { files }) => awaited(ctx.spawn, async move {
                answer(installed.check_files(&id, files).await)
            }),
            Err(reply) => reply,
        },
        "provisional" => match answers::ask(body) {
            Ok(ask) => awaited(ctx.spawn, async move {
                answer(installed.provisional(&id, ask).await)
            }),
            Err(reply) => reply,
        },
        _ => match answers::ask(body) {
            Ok(PluginSeat { version, follow }) => awaited(ctx.spawn, async move {
                answer(installed.seat_version(&id, version, follow).await)
            }),
            Err(reply) => reply,
        },
    }
}

/// `GET /read/plugins/<id>/versions`, `/upstream`, `/<n>/files` and `/health`; `None` for another node.
fn written_read(node: &str, scope: Scope, installed: &crate::install::Installed) -> Option<Reply> {
    let read = match (node.strip_prefix("plugins/")?.split('/')).collect::<Vec<_>>()[..] {
        [id, "versions"] => installed.versions(id).map(|v| Reply::of(200, &v)),
        [id, "upstream"] => installed.upstream(id).map(|u| Reply::of(200, &u)),
        [id, "health"] => installed.health(id, scope).map(|h| Reply::of(200, &h)),
        [id, n, "files"] => match n.parse() {
            Ok(n) => installed.files(id, n).map(|f| Reply::of(200, &f)),
            Err(_) => Err(crate::written::no_version(id, n)),
        },
        _ => return None,
    };
    Some(read.unwrap_or_else(|refused| refused))
}

/// `ui/pane_fault`: a written pane's fault kept in its plugin's health; 204.
fn pane_fault(body: &[u8], ctx: &WireCtx<'_>) -> Reply {
    let PaneFault {
        plugin,
        message,
        stack,
    } = match answers::ask(body) {
        Ok(body) => body,
        Err(reply) => return reply,
    };
    (ctx.installed.pane_fault(&plugin, &message, &stack))
        .map_or_else(|refused| refused, |()| Reply::empty())
}

/// `plugins/enable`, `hand` whether its token is the by-hand one, awaited on the runtime.
fn enable(body: &[u8], hand: bool, ctx: &WireCtx<'_>) -> Reply {
    let PluginEnable { id, digest } = match answers::ask(body) {
        Ok(body) => body,
        Err(reply) => return reply,
    };
    let installed = ctx.installed.clone();
    awaited(ctx.spawn, async move {
        (installed.enable(&id, digest.as_deref(), hand).await)
            .map_or_else(|refused| refused, |row| Reply::of(200, &row))
    })
}

/// `plugins/budget`, which its row's [`Gate::Window`] admits by hand alone: a
/// listed plugin's own data budget written, then its budget and spend as its
/// row reads them.
fn budget(body: &[u8], ctx: &WireCtx<'_>) -> Reply {
    let PluginBudget { id, data_budget } = match answers::ask(body) {
        Ok(body) => body,
        Err(reply) => return reply,
    };
    let Some(usd) = dollars(&data_budget) else {
        return bad_ask("data_budget is missing or malformed");
    };
    let listed = crate::install::listing(ctx.plugins, ctx.installed);
    let Some(row) = listed.0.into_iter().find(|row| row.id == id) else {
        return Reply::refusal(Code::NotFound, format!("no plugin {id}"));
    };
    if let Err(e) = crate::plugin::budget::set(&ctx.installed.host.state, &id, usd) {
        return Reply::refusal(Code::Io, format!("{id}'s data budget was not written: {e}"));
    }
    ctx.plugins.framed("plugins".into());
    Reply::of(
        200,
        &crate::plugin::budget::PluginBudgetSet {
            id,
            data_budget: usd,
            spent_usd: row.spent_usd,
        },
    )
}

/// `plugins/{disable,uninstall}`, awaited on the runtime.
fn installed(verb: &str, body: &[u8], ctx: &WireCtx<'_>) -> Reply {
    let InstalledPlugin { id } = match answers::ask(body) {
        Ok(body) => body,
        Err(reply) => return reply,
    };
    let (installed, verb) = (ctx.installed.clone(), verb.to_string());
    awaited(ctx.spawn, async move {
        let done = match verb.as_str() {
            "disable" => installed.disable(&id).await.map(|row| Reply::of(200, &row)),
            _ => installed
                .uninstall(&id)
                .await
                .map(|gone| Reply::of(200, &gone)),
        };
        done.unwrap_or_else(|refused| refused)
    })
}

/// `plugins/install`, awaited on the runtime.
fn install(body: &[u8], root: &dyn RootSource, ctx: &WireCtx<'_>) -> Reply {
    let PluginInstall {
        id,
        version,
        consent,
    } = match answers::ask(body) {
        Ok(body) => body,
        Err(reply) => return reply,
    };
    let installed = ctx.installed.clone();
    let desks = crate::install::desks(root.listings(), root.indicators());
    awaited(ctx.spawn, async move {
        match installed.install(&id, &version, &consent, &desks).await {
            Ok(row) => Reply::of(200, &row),
            Err(refused) => refused,
        }
    })
}

/// Who a trading verb acts as: the agent token's acts are the agent's, a
/// pane's its plugin's, every other token's the user's.
fn actor(scope: Scope, pane: Option<&PaneRef>) -> Actor {
    match (scope, pane) {
        (Scope::Agent, _) => Actor::Agent {
            session_id: "agent".into(),
            rationale: String::new(),
        },
        (_, Some(pane)) => Actor::Pane(pane.clone()),
        _ => Actor::Human,
    }
}

fn verb(
    root: &dyn RootSource,
    tree: &dyn TreeSource,
    target: &str,
    body: &[u8],
    (scope, hand): (Scope, bool),
    (pane, request): (Option<&PaneRef>, Option<&Asked>),
    ctx: &mut WireCtx<'_>,
) -> Reply {
    let by = &actor(scope, pane);
    match target {
        "plugins/install" => return install(body, root, ctx),
        "plugins/enable" => return enable(body, hand, ctx),
        "plugins/budget" => return budget(body, ctx),
        "plugins/disable" => return installed("disable", body, ctx),
        "plugins/uninstall" => return installed("uninstall", body, ctx),
        "ui/pane_fault" => return pane_fault(body, ctx),
        _ => {}
    }
    if let Some(asked) = strategies::verb(target, body, (scope, hand)) {
        let reply = asked
            .and_then(|verb| (ctx.app)(verb).map(|body| Reply::of(200, &body)))
            .unwrap_or_else(|reply| reply);
        if target == "plugins/live" && reply.status == 200 {
            ctx.plugins.framed("plugins".into());
        }
        return reply;
    }
    if let ["desk", desk, "instruments", "compare"] = target.split('/').collect::<Vec<_>>()[..] {
        return compare::answer(root, desk, body, ctx.spawn);
    }
    if let [
        "plugins",
        id,
        verb @ ("write" | "edit" | "check" | "seat" | "provisional"),
    ] = target.split('/').collect::<Vec<_>>()[..]
    {
        return plugin_written(id, verb, body, ctx);
    }
    // A plugin's route first: the registry refuses a disabled plugin's verb
    // itself, so no handler checks.
    if let Some(reply) = ctx.plugins.dispatch(target, body, scope, ctx.spawn) {
        return reply;
    }
    let Some((node, verb)) = target.rsplit_once('/') else {
        return no_route();
    };
    let spawn = ctx.spawn;
    // A Desk, the list or the window is the app's to act on, and none of the
    // three is gated on the tree — the tree is the ACTIVE Desk only.
    if let Some(reply) = app_verb(node, verb, body, scope, request, root, ctx.app) {
        return reply;
    }
    // The window's own shape: `layout`'s four verbs, whichever Desk they
    // name — which Desk is the app's to answer, as it is for a Desk verb.
    if let ["desk", id, "layout"] = node.split('/').collect::<Vec<_>>().as_slice() {
        let Ok(uuid) = Uuid::parse_str(id) else {
            return no_node(node);
        };
        if !LAYOUT_VERBS.contains(&verb) {
            return Reply::refusal(Code::NoVerb, format!("{node} has no verb {verb}"));
        }
        return layout_verb(DeskId(uuid), node, verb, body, ctx.layout);
    }
    // `chart` is the Desk tree's; `trading` is the root's.
    if node.split('/').nth(2) == Some("chart") {
        let Some(index) = tree.index() else {
            return no_node(node);
        };
        return chart_verb(&index, node, verb, body, ctx.chart);
    }
    if target == "trading/resume" {
        return resume_trading(root, body, spawn);
    }
    // A row the root has no model for exists all the same: 409, not a 404.
    let Some(trading) = root.trading() else {
        return not_bound(root, node).unwrap_or_else(|| no_node(node));
    };
    // The order doors name no account: they ANSWER one.
    if let Some(class) = node.strip_prefix("trading/orders/") {
        return match order_class(class) {
            Some(class) => order_verb(root, trading, class, verb, body, by, spawn),
            None => no_node(node),
        };
    }
    let aliased = venue_alias(trading, node).filter(|_| trading.read(node).is_none());
    let node = aliased.as_deref().unwrap_or(node);
    let live = live_order(trading, node);
    let node = live.as_deref().unwrap_or(node);
    // The account in the path decides which book acts: one process holds
    // several, and a verb reaches the one it names or nothing at all.
    let Some((model, tail)) = trading.model_of(node) else {
        return not_bound(root, node).unwrap_or_else(|| no_node(node));
    };
    // The seated model is the existence check: no read of its orders gates the panic button.
    if tail == "orders" && verb == "cancel_all" {
        return match answers::ask::<OneClick>(body) {
            Ok(_) => cancel_all(model, node, spawn),
            Err(reply) => reply,
        };
    }
    // A position closes whether or not it is held: flat is a 409, not a 404.
    if let Some(symbol) = tail
        .strip_prefix("positions/")
        .filter(|s| !s.is_empty() && !s.contains('/'))
    {
        // A future option's spelling carries a space (`NQZ26%20C30750`).
        let symbol = taji_trading::unescape(symbol);
        return position_verb(model, node, &symbol, verb, body, by, spawn);
    }
    // An order id left empty (`orders//cancel`) names no order: never a book's or a venue's call.
    if tail == "orders/" {
        return bad_ask(format!("{node} names no order"));
    }
    // An unknown break is a 409, not a 404: it may have converged since it was read.
    if let Some(id) = tail
        .strip_prefix("breaks/")
        .filter(|s| !s.is_empty() && !s.contains('/'))
    {
        return break_verb(model, node, id, verb, body, spawn);
    }
    // `read` is the existence check — it answers for a bound account and
    // nothing else, so an id or a symbol is never parsed for existence here.
    // `plans/legs` is the one node with no body of its own (a leg reads by
    // label under its plan), so it stands on `plans`; a plan leg's
    // `orders/<id>` stands on its plan's leg.
    let seated = match node.strip_suffix("/legs") {
        Some(plans) if tail == "plans/legs" => plans.to_string(),
        _ => match tail
            .strip_prefix("orders/")
            .and_then(|id| model.plan_leg_of(Uuid::parse_str(id).ok()?))
        {
            Some((item, leg)) => format!(
                "{}{}/legs/{}",
                node.strip_suffix(tail).unwrap_or(node),
                taji_trading::Plan::tail(&item),
                leg.label
            ),
            None => node.to_string(),
        },
    };
    if trading.read(&seated).is_none() {
        return match tail.strip_prefix("orders/").filter(|id| !id.contains('/')) {
            Some(id) => Reply::refusal(
                Code::NoNode,
                format!("no order {id} on {}", model.account()),
            ),
            None => no_node(node),
        };
    }
    let acted = match tail.split('/').collect::<Vec<_>>().as_slice() {
        ["draft"] => draft_verb(model, verb, body, by, spawn),
        // An intent id names an order of OURS, or a plan leg; anything else
        // the `read` gate above let through is the venue's own id on a
        // venue-held row.
        ["orders", id] => match Uuid::parse_str(id)
            .ok()
            .filter(|u| model.order_is_ours(*u) || model.plan_leg_of(*u).is_some())
        {
            Some(id) => working_verb(model, id, verb, body, by, spawn),
            None => venue_order_verb(model, id, verb, body, by, spawn),
        },
        ["account"] => account_verb(model, node, verb, body, by, spawn),
        ["plans"] => plan_verb(model, node, verb, body, by, spawn),
        ["plans", "legs"] => leg_create(model, node, verb, body, spawn),
        ["groups"] => return groups_verb(model, node, verb, body, spawn),
        _ => return no_node(node),
    };
    match acted {
        Some(Ok(status)) => Reply::of(status, &Changed::at(node)),
        Some(Err(reply)) => reply,
        None => Reply::refusal(Code::NoVerb, format!("{node} has no verb {verb}")),
    }
}

/// The verbs the app answers, and `None` for a node that is not the app's.
/// The uuid is parsed here and nowhere else; whether a Desk by that id exists
/// is the app's own answer.
fn app_verb(
    node: &str,
    verb: &str,
    body: &[u8],
    scope: Scope,
    request: Option<&Asked>,
    root: &dyn RootSource,
    app: &mut App<'_>,
) -> Option<Reply> {
    let asked = match (node.split('/').collect::<Vec<_>>().as_slice(), verb) {
        (["desks"], "new") => founding(body),
        (["desks"], "order") => desk_ordering(body),
        (["ui"], "display_tz") => zone(body).map(AppVerb::DisplayTz),
        (["ui"], "stage") => stage_word(body).map(AppVerb::Stage),
        (["ui"], "cursor") => cursor(body),
        (["ui"], "point") => point(body),
        (["ui"], "takeaway") => takeaway(body),
        (["ui"], "sources") => sources(body),
        (["ui"], "snapshot") => recording(body).map(|dir| AppVerb::Snapshot { dir }),
        (["ui"], "quit") => quitting(body, scope),
        (["ui"], "gone") => gone(body),
        (["report"], "write") => crate::report::asked(body).map(AppVerb::Report),
        (["agent"], "undo") => answers::ask(body)
            .map(|TakingBack { request, redo }| AppVerb::TakeBack { request, redo }),
        (["desk", id, "chart"], "undo" | "redo") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask::<answers::Nothing>(body).map(|_| AppVerb::Undo {
                desk: DeskId(uuid),
                redo: verb == "redo",
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["plugins", id], "dismiss") => {
            answers::ask::<answers::Nothing>(body).map(|_| AppVerb::DismissDraft {
                id: (*id).to_string(),
            })
        }
        // The user's ⌘W, not the agent's `remove_pane`: no schema, no plan.
        (["desk", id, "layout"], "close_pane") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask::<PaneClosing>(body).map(|closing| AppVerb::ClosePane {
                desk: DeskId(uuid),
                pane: closing.pane_id,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "layout"], "keep") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask::<PaneKeeping>(body).map(|keeping| AppVerb::Keep {
                desk: DeskId(uuid),
                keeping,
            }),
            Err(_) => return Some(no_node(node)),
        },
        // No row, so no client reaches it: `provisional` asks it before a draft's files are written.
        (["desk", id, "layout"], "keepable") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask::<PaneKeeping>(body).map(|keeping| AppVerb::Keepable {
                desk: DeskId(uuid),
                keeping,
            }),
            Err(_) => return Some(no_node(node)),
        },
        // No row, so no client reaches it: a playbook run's alone.
        (["desk", id, "answers", pane], "succeed") => {
            match (Uuid::parse_str(id), pane.parse::<u32>()) {
                (Ok(uuid), Ok(pane)) => parse(body).map(|by| AppVerb::Succeed {
                    desk: DeskId(uuid),
                    pane,
                    by,
                    chat: None,
                }),
                _ => return Some(no_node(node)),
            }
        }
        (["desk", id, "layout"], "set_props") => match Uuid::parse_str(id) {
            Ok(uuid) => props_setting(DeskId(uuid), body, scope),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "layout"], "set_sync") => match Uuid::parse_str(id) {
            Ok(uuid) => syncing(body).map(|patch| AppVerb::SetSync {
                desk: DeskId(uuid),
                patch,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "layout"], "set_link") => match Uuid::parse_str(id) {
            Ok(uuid) => {
                answers::ask::<PaneLink>(body).map(|PaneLink { pane_id, link }| AppVerb::SetLink {
                    desk: DeskId(uuid),
                    pane: pane_id,
                    link,
                })
            }
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "chart"], "set_view") => match Uuid::parse_str(id) {
            Ok(uuid) => viewing(DeskId(uuid), None, body),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "chart"], "set_width") => match Uuid::parse_str(id) {
            Ok(uuid) => widths(DeskId(uuid), None, body),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "chart", pane], "set_width") => {
            match (Uuid::parse_str(id), pane.parse::<u32>()) {
                (Ok(uuid), Ok(pane)) => widths(DeskId(uuid), Some(pane), body),
                _ => return Some(no_node(node)),
            }
        }
        (["desk", id, "chart"], "set_provider") => match Uuid::parse_str(id) {
            Ok(uuid) => providing(DeskId(uuid), None, body),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "chart", pane], "set_provider") => {
            match (Uuid::parse_str(id), pane.parse::<u32>()) {
                (Ok(uuid), Ok(pane)) => providing(DeskId(uuid), Some(pane), body),
                _ => return Some(no_node(node)),
            }
        }
        (["desk", id, "chart", pane], "set_view") => {
            match (Uuid::parse_str(id), pane.parse::<u32>()) {
                (Ok(uuid), Ok(pane)) => viewing(DeskId(uuid), Some(pane), body),
                _ => return Some(no_node(node)),
            }
        }
        (["desk", id], "switch" | "rename" | "delete" | "write")
        | (["desk", id, "notes"], "add") => match Uuid::parse_str(id) {
            Ok(uuid) => desk_verb(DeskId(uuid), verb, body, scope),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "series"], "add") => match Uuid::parse_str(id) {
            Ok(uuid) => series::adding(body).map(|(pane_id, dataset, column)| AppVerb::SeriesAdd {
                desk: DeskId(uuid),
                pane_id,
                dataset,
                column,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "series"], "remove") => match Uuid::parse_str(id) {
            Ok(uuid) => series::removing(body).map(|id| AppVerb::SeriesRemove {
                desk: DeskId(uuid),
                id,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "watches"], "add") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask(body).map(|body| AppVerb::WatchAdd {
                desk: DeskId(uuid),
                body: Box::new(body),
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "watches"], "edit") => match Uuid::parse_str(id) {
            Ok(uuid) => {
                answers::ask(body).map(|edit: crate::watches::AlertEdit| AppVerb::WatchEdit {
                    desk: DeskId(uuid),
                    id: edit.id,
                    patch: Box::new(edit.changes),
                })
            }
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "watches"], "pause") => match Uuid::parse_str(id) {
            Ok(uuid) => watches::removing(body).map(|id| AppVerb::WatchPause {
                desk: DeskId(uuid),
                id,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "watches"], "remove") => match Uuid::parse_str(id) {
            Ok(uuid) => watches::removing(body).map(|id| AppVerb::WatchRemove {
                desk: DeskId(uuid),
                id,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "watches"], "clone") => match Uuid::parse_str(id) {
            Ok(uuid) => watches::cloning(body).map(|ids| AppVerb::WatchClone {
                desk: DeskId(uuid),
                ids,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "watches"], "read") => match Uuid::parse_str(id) {
            Ok(uuid) => watches::reading(body).map(|(ids, at_utc)| AppVerb::WatchRead {
                desk: DeskId(uuid),
                ids,
                at_utc,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "watches"], "clear_log") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask::<answers::Nothing>(body)
                .map(|_| AppVerb::WatchClearLog { desk: DeskId(uuid) }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "playbooks"], "run") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask(body).map(|inline| AppVerb::PlaybookRun {
                desk: DeskId(uuid),
                run: Box::new(crate::playbooks::Asked::Inline(inline)),
                chat: None,
                asked: request.cloned(),
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "playbooks"], "write") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask(body).map(|written| AppVerb::PlaybookWrite {
                desk: DeskId(uuid),
                written: Box::new(written),
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "playbooks", playbook], "seat") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask(body).map(|DeskSeat { version }| AppVerb::PlaybookSeat {
                desk: DeskId(uuid),
                playbook: (*playbook).to_owned(),
                version,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "indicators", name], "seat") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask(body).map(|DeskSeat { version }| AppVerb::IndicatorSeat {
                desk: DeskId(uuid),
                name: (*name).to_owned(),
                version,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "playbooks", playbook], "run") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask(body).map(|asked: crate::playbooks::PlaybookParams| {
                AppVerb::PlaybookRun {
                    desk: DeskId(uuid),
                    run: Box::new(crate::playbooks::Asked::Named {
                        id: (*playbook).to_owned(),
                        params: asked.params,
                    }),
                    chat: None,
                    asked: request.cloned(),
                }
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "studies"], "run") => match Uuid::parse_str(id) {
            Ok(uuid) => answers::ask(body).map(|spec| AppVerb::StudyRun {
                desk: DeskId(uuid),
                spec: Box::new(spec),
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "studies", study], "cancel") => {
            match (Uuid::parse_str(id), Uuid::parse_str(study)) {
                (Ok(uuid), Ok(study)) => {
                    answers::ask::<answers::Nothing>(body).map(|_| AppVerb::StudyCancel {
                        desk: DeskId(uuid),
                        id: study,
                    })
                }
                _ => return Some(no_node(node)),
            }
        }
        (["desk", id, "tables", table], "cancel") => {
            match (Uuid::parse_str(id), Uuid::parse_str(table)) {
                (Ok(uuid), Ok(table)) => {
                    answers::ask::<answers::Nothing>(body).map(|_| AppVerb::TableCancel {
                        desk: DeskId(uuid),
                        id: table,
                    })
                }
                _ => return Some(no_node(node)),
            }
        }
        (
            ["desk", id, "watchlist"],
            "add" | "remove" | "set" | "create" | "rename" | "pick" | "flag" | "unflag_all"
            | "copy" | "clear" | "delete",
        ) => match Uuid::parse_str(id) {
            Ok(uuid) => crate::watchlist::editing(verb, body).map(|edit| AppVerb::Watchlist {
                desk: DeskId(uuid),
                edit,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "symbol_notes"], "add" | "edit" | "remove") => match Uuid::parse_str(id) {
            Ok(uuid) => crate::symbol_notes::editing(verb, body).map(|edit| AppVerb::SymbolNotes {
                desk: DeskId(uuid),
                edit,
            }),
            Err(_) => return Some(no_node(node)),
        },
        (["desk", id, "layouts"], "add" | "pick" | "rename" | "remove" | "copy" | "order") => {
            match Uuid::parse_str(id) {
                Ok(uuid) => laying(DeskId(uuid), verb, body, scope),
                Err(_) => return Some(no_node(node)),
            }
        }
        (["desk", id, "indicators"], "write" | "check" | "compare") => match Uuid::parse_str(id) {
            Ok(uuid) => indicating(root.indicators(), DeskId(uuid), verb, body),
            Err(_) => return Some(no_node(node)),
        },
        (["link"], "prefer") => answers::ask(body).and_then(|preference: Preference| {
            let kind = filled(&preference.kind, "kind")?;
            Ok(AppVerb::Link(LinkVerb::Prefer {
                class: preference.over(&kind)?,
                kind,
                value: match preference.value {
                    PreferenceValue::Word(word) => Value::String(word),
                    PreferenceValue::Words(words) => json!(words),
                },
            }))
        }),
        (["link", "accounts", id], "approve") => {
            answers::ask(body).map(|RoutingConsent { approved }| {
                AppVerb::Link(LinkVerb::AccountApprove {
                    id: (*id).to_string(),
                    approved,
                })
            })
        }
        (["link", "accounts", id], "approvals") => {
            answers::ask(body).map(|ApprovalsSwitch { on }| {
                AppVerb::Link(LinkVerb::AccountApprovals {
                    id: (*id).to_string(),
                    on,
                })
            })
        }
        (["link", half], verb) => {
            let asked = link_verb(half, verb, body)?;
            asked.map(AppVerb::Link)
        }
        _ => return None,
    };
    Some(match asked.and_then(app) {
        Ok(value) => Reply::json(200, &value),
        Err(reply) => reply,
    })
}

/// The `link` node's two halves and their verbs; `None` is a word this node
/// does not know, which is the caller's 404. A body missing a word is 400 and
/// the message is the word — never the value, which is a secret.
pub(crate) fn link_verb(half: &str, verb: &str, body: &[u8]) -> Option<Result<LinkVerb, Reply>> {
    Some(match (half, verb) {
        ("vault", "mint") => answers::ask(body).and_then(|Sealing { password, device }| {
            Ok(LinkVerb::Mint {
                password: filled_secret(password, "password")?,
                device,
            })
        }),
        ("vault", "lock") => answers::ask(body).map(|answers::Nothing {}| LinkVerb::Lock),
        ("vault", "forget") => answers::ask(body).map(|answers::Nothing {}| LinkVerb::Forget),
        ("vault", "unlock_device") => {
            answers::ask(body).map(|answers::Nothing {}| LinkVerb::UnlockDevice)
        }
        // A missing password is refused as a wrong one, on the derive.
        ("vault", "enroll_device") => answers::ask(body).and_then(|PasswordProof { password }| {
            Ok(LinkVerb::EnrollDevice {
                password: filled_secret(password, "password")?,
            })
        }),
        ("vault", "unlock") => answers::ask(body).and_then(|Unlocking { password }| {
            Ok(LinkVerb::Unlock {
                password: filled(password.as_str(), "password")?,
            })
        }),
        ("vault", "rekey") => answers::ask(body).and_then(|Rekeying { current, password }| {
            Ok(LinkVerb::Rekey {
                // Missing is refused as a wrong one, on the derive.
                current: filled_secret(current, "current")?,
                password: filled(password.as_str(), "password")?,
            })
        }),
        // A missing password is refused as a wrong one, on the derive.
        ("vault", "prove") => answers::ask(body).and_then(|PasswordProof { password }| {
            Ok(LinkVerb::Prove {
                password: filled_secret(password, "password")?,
            })
        }),
        ("vault", "ttl") => answers::ask(body).and_then(|LockAfter { hours }| match hours {
            None => Ok(LinkVerb::Ttl { hours: None }),
            Some(crate::entitlements::vault::TTL_HOURS) => Ok(LinkVerb::Ttl {
                hours: Some(crate::entitlements::vault::TTL_HOURS),
            }),
            Some(_) => Err(bad_ask("hours is missing or malformed")),
        }),
        // Over what the venue declares: its records name the envs it has, its
        // link how it links and what is typed.
        ("venue", "link") => answers::ask(body).and_then(|ask: VenueLink| {
            use taji_plugin::vendor::LinkMethod;
            use taji_trading::Env;
            let VenueLink {
                venue,
                env,
                live,
                key,
                secret,
                mut fields,
            } = ask;
            let venue = taji_types::Venue::from_wire(&venue)
                .ok_or_else(|| bad_ask("venue is not a venue Taji links"))?;
            let facts = taji_trading::venues::facts(venue);
            let has = |env| taji_trading::config::key_record(env, venue).is_some();
            let env = match env {
                None | Some(LinkEnv::Paper) if has(Env::Paper) => Env::Paper,
                None | Some(LinkEnv::Live) => Env::Live,
                // Refused rather than silently moved to live.
                Some(LinkEnv::Paper) => {
                    return Err(bad_ask("env is live: this venue has no paper account"));
                }
            };
            let link = facts.link;
            let typed_here = link.is_none_or(|link| link.method != LinkMethod::Oauth);
            if env == Env::Live && !(has(Env::Live) && (typed_here || facts.public_client)) {
                return Err(bad_ask("env is paper: this venue's live account signs in"));
            }
            let typed = match link {
                Some(link) if link.method == LinkMethod::Gateway => {
                    gateway_link(live.unwrap_or(false), key, secret, env)?
                        .map(|(key, secret)| vec![("key", key), ("secret", secret)])
                        .unwrap_or_default()
                }
                Some(link) if link.method == LinkMethod::Login => (link.typed.iter())
                    .map(|&name| Ok((name, required_secret(fields.remove(name), name)?)))
                    .collect::<Result<_, Reply>>()?,
                _ => vec![
                    ("key", required_secret(key, "key")?),
                    ("secret", required_secret(secret, "secret")?),
                ],
            };
            if let Some(name) = fields.keys().next() {
                return Err(bad_ask(format!("unknown field `{name}`")));
            }
            Ok(LinkVerb::Venue {
                venue,
                env,
                typed: Typed(typed),
            })
        }),
        // The user's app key and secret; the venue's own sign-in page takes the
        // login, and the code comes back to Taji's listener.
        ("venue", "oauth") => answers::ask(body).and_then(|ask: VenueSignIn| {
            let venue = taji_types::Venue::from_wire(&ask.venue)
                .ok_or_else(|| bad_ask("venue is not a venue Taji links"))?;
            let facts = taji_trading::venues::facts(venue).link;
            if ask.refresh_token.is_some() && !facts.is_some_and(|link| link.refresh_given) {
                return Err(bad_ask("refresh_token is for a venue that takes one"));
            }
            // Neither `key` nor `secret` signs in again off the sealed record,
            // only where the venue bounds a sign-in's life.
            let again = facts.is_some_and(|link| link.lapses_s.is_some())
                && ask.key.is_none()
                && ask.secret.is_none();
            let (key, secret) = if again {
                (None, None)
            } else {
                (
                    Some(required_secret(ask.key, "key")?),
                    Some(required_secret(ask.secret, "secret")?),
                )
            };
            Ok(LinkVerb::VenueOauth {
                venue,
                key,
                secret,
                callback: ask.callback,
                refresh_token: ask.refresh_token.map(|token| token.as_str().to_string()),
            })
        }),
        ("plugin", "oauth") => answers::ask(body).and_then(|ask: PluginSignIn| {
            use taji_brokerage::ProviderId;
            let provider = ProviderId::from_wire(&ask.plugin)
                .filter(|p| crate::plugin::signs_in(*p) == Some(SignInKind::Oauth))
                .ok_or_else(|| bad_ask("plugin is not a plugin that signs in by OAuth"))?;
            Ok(LinkVerb::PluginOauth {
                provider,
                client_id: filled(ask.client_id.as_str(), "client_id")?,
                client_secret: filled(ask.client_secret.as_str(), "client_secret")?,
            })
        }),
        // The sign-in a browser hands over unasked: a public client's.
        ("venue", "start") => answers::ask(body).and_then(|ask: SignInStart| {
            taji_types::Venue::from_wire(&ask.venue)
                .filter(|&venue| {
                    let facts = taji_trading::venues::facts(venue);
                    facts.public_client
                        && facts.link.is_some_and(|link| {
                            link.method == taji_plugin::vendor::LinkMethod::Oauth
                        })
                })
                .map(|venue| LinkVerb::VenueStart { venue })
                .ok_or_else(|| bad_ask("venue is not a venue that signs in as a public client"))
        }),
        ("venue", "redirect") => answers::ask(body).and_then(|ask: SignInRedirect| {
            Ok(LinkVerb::VenueRedirect {
                url: filled(ask.url.as_str(), "url")?,
            })
        }),
        ("venue", "cancel") => {
            answers::ask::<answers::Nothing>(body).map(|_| LinkVerb::VenueCancel)
        }
        ("venue", "unlink") => answers::ask(body).and_then(|ask: VenueUnlink| {
            Ok(LinkVerb::VenueUnlink {
                venue: taji_types::Venue::from_wire(&ask.venue)
                    .ok_or_else(|| bad_ask("venue is missing or malformed"))?,
                env: ask.env.map(|env| match env {
                    LinkEnv::Paper => taji_trading::Env::Paper,
                    LinkEnv::Live => taji_trading::Env::Live,
                }),
            })
        }),
        ("venue", "redetect") => {
            answers::ask::<answers::Nothing>(body).map(|_| LinkVerb::VenueRedetect)
        }
        ("data", "link") => answers::ask(body).and_then(|DataKey { provider, key }| {
            Ok(LinkVerb::DataLink {
                provider: data_provider(&provider, &[SignInKind::Key])?,
                key: filled(key.as_str(), "key")?,
            })
        }),
        ("data", "unlink") => answers::ask(body).and_then(|DataSource { provider }| {
            Ok(LinkVerb::DataUnlink {
                provider: data_provider(&provider, &[SignInKind::Key, SignInKind::Oauth])?,
            })
        }),
        ("data", "reopen") => answers::ask(body).and_then(|Reopening { provider }| {
            Ok(LinkVerb::DataReopen {
                provider: taji_brokerage::ProviderId::from_wire(&provider)
                    .ok_or_else(|| bad_ask("provider is not a provider's word"))?,
            })
        }),
        ("data", "sign_out") => answers::ask(body).and_then(|SigningOut { provider, option }| {
            let provider = taji_brokerage::ProviderId::from_wire(&provider)
                .ok_or_else(|| bad_ask("provider is not a provider's word"))?;
            let option = (taji_trading::hub::options(provider).iter())
                .find(|declared| declared.key == option)
                .ok_or_else(|| bad_ask("option is not one the provider declares"))?;
            Ok(LinkVerb::DataSignOut {
                provider,
                option: option.key,
            })
        }),
        ("data", "budget") => answers::ask(body).and_then(|DataBudget { data_budget }| {
            Ok(LinkVerb::DataBudget {
                usd: dollars(&data_budget)
                    .ok_or_else(|| bad_ask("data_budget is missing or malformed"))?,
            })
        }),
        // The only `link` verb that names a row. Whether the id is one this
        // device holds, and whether the alias is another row's, are the
        // operation's own checks.
        ("account", "alias") => answers::ask(body).and_then(|AccountAlias { id, alias }| {
            Ok(LinkVerb::AccountAlias {
                id: filled(&id, "id")?.trim().to_string(),
                alias: filled(&alias, "alias")?,
            })
        }),
        _ => return None,
    })
}

/// A vault sealed for the first time.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sealing {
    /// The backup password to seal under; absent or `null` mints one. Blank is 400.
    #[serde(default)]
    pub password: Option<answers::Secret>,
    /// `true` seals a device slot too, the kernel asking the device first.
    #[serde(default)]
    pub device: bool,
}

/// The backup password that opens the vault.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unlocking {
    /// Blank is 400.
    pub password: answers::Secret,
}

/// The backup password, proven against the open vault's password slot.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordProof {
    /// Blank is 400; absent or `null` is 409 `wrong password`.
    #[serde(default)]
    pub password: Option<answers::Secret>,
}

/// Every record re-sealed under a new backup password.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rekeying {
    /// The backup password now; blank is 400, absent or `null` 409 `wrong password`.
    #[serde(default)]
    pub current: Option<answers::Secret>,
    /// The new backup password; blank is 400.
    pub password: answers::Secret,
}

/// The absolute lock after an unlock.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LockAfter {
    /// `12` locks 12 hours after an unlock, `null` never; any other is 400 `hours`.
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    #[schemars(required, extend("type" = ["integer", "null"]))]
    pub hours: Option<u64>,
}

/// A data provider's key into the vault.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataKey {
    /// The provider's wire word: a metered, keyed or series source, or a
    /// plugin whose `[sign_in]` is a key.
    pub provider: String,
    /// The provider's API key. Blank is 400.
    pub key: answers::Secret,
}

/// The data provider whose key, or plugin sign-in, leaves the vault.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataSource {
    /// The provider's wire word, as `link/data/link` takes it.
    pub provider: String,
}

/// The data provider whose source starts again.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reopening {
    /// The provider's wire word, as a bars status's `down` names it.
    pub provider: String,
}

/// The option whose kept sign-in is forgotten.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SigningOut {
    /// The provider's wire word.
    pub provider: String,
    /// The option's key, as `link.data.<provider>.options[].key` names it.
    pub option: String,
}

/// The device's data budget, which holds every fetch.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataBudget {
    /// USD, a decimal string ≥ 0; 0 counts as set.
    pub data_budget: String,
}

/// What the user reads an account as.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AccountAlias {
    /// The row's handle, as `link.accounts` reads it.
    pub id: String,
    /// The new name: not blank, 64 characters at most, no other row's.
    pub alias: String,
}

/// Whether the router may choose a live row for an order that names no account.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutingConsent {
    /// The click is the consent; a paper or sim row takes it and stays approved.
    pub approved: bool,
}

/// Whether the trading verbs that can send an order on a row wait for the user's approval.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApprovalsSwitch {
    /// Turning approvals off that are on is the by-hand token's alone.
    pub on: bool,
}

/// The standing per-class answer to "which account, which provider", or
/// whether the router may choose at all.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    /// `orders`, `data` or `routing`; any other is 409 `kind`.
    pub kind: String,
    /// A class word, that half's (`orders` has no `index`); read for every `kind` but `routing`. `data` takes this or `product`, exactly one.
    #[serde(default)]
    pub class: Option<String>,
    /// For `data` alone: a data product's word (`news`, `bars`), the list then its order in every class, ahead of the class's.
    #[serde(default)]
    pub product: Option<String>,
    /// What the class, the product or the router is set to.
    pub value: PreferenceValue,
}

impl Preference {
    /// What `kind`'s value is for: `None` for `routing`, one switch over every
    /// class.
    fn over(&self, kind: &str) -> Result<Option<Over>, Reply> {
        let refused = |why: &str| Err(Reply::refusal(Code::Value, why));
        match (kind, &self.class, &self.product) {
            ("routing", _, None) => Ok(None),
            ("data", None, None) | ("data", Some(_), Some(_)) => {
                refused("data takes exactly one of class and product")
            }
            ("data", None, Some(word)) => DataProduct::of_wire(word)
                .map(|product| Some(Over::Product(product)))
                .ok_or_else(|| bad_ask("product is malformed")),
            (_, _, Some(_)) => refused("only data takes a product"),
            (_, class, None) => (class.as_deref())
                .and_then(InstrumentClass::of_wire)
                .map(|class| Some(Over::Class(class)))
                .ok_or_else(|| bad_ask("class is missing or malformed")),
        }
    }
}

/// For `orders` `"intelligent"` or a handle off `link.accounts`; for `data` a
/// list, each a data provider's wire word or a handle, `[]` the hub's rule
/// alone; for `routing` `auto` or `explicit`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum PreferenceValue {
    Word(String),
    Words(Vec<String>),
}

/// A Gateway link's own checks, before the vault: the live-intent rule's `live` names the
/// env (409 `live_intent` for live without it, `not_live` for it on paper), and
/// the pair is the scripted `{key: host:port, secret: client id}` or absent,
/// when the ceremony finds the Gateway on this machine.
fn gateway_link(
    live: bool,
    key: Option<answers::Secret>,
    secret: Option<answers::Secret>,
    env: taji_trading::Env,
) -> Result<Option<(String, String)>, Reply> {
    match (env, live) {
        (taji_trading::Env::Live, false) => {
            return Err(Reply::refusal(
                Code::LiveIntent,
                "a gateway link to a live account sends live: true",
            ));
        }
        (taji_trading::Env::Paper, true) => {
            return Err(Reply::refusal(
                Code::NotLive,
                "live: true on a paper gateway link",
            ));
        }
        _ => {}
    }
    if key.is_none() && secret.is_none() {
        return Ok(None);
    }
    Ok(Some((
        required_secret(key, "key")?,
        required_secret(secret, "secret")?,
    )))
}

/// A venue's credential, sealed under its record for `env`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
pub struct VenueLink {
    /// A venue this build links, as `link.venues` keys it.
    pub venue: String,
    /// Absent: `paper` where the venue has a paper account, else `live`; on the
    /// agentic venue it is live either way.
    #[serde(default)]
    pub env: Option<LinkEnv>,
    /// A gateway venue's the live-intent rule: `true` is the user's yes to a live link, and
    /// refused on paper.
    #[serde(default)]
    pub live: Option<bool>,
    /// The API key; a gateway's scripted `host:port`, the agentic venue's
    /// refresh token. Absent with `secret` on a gateway: the ceremony finds it.
    #[serde(default)]
    pub key: Option<answers::Secret>,
    /// The API secret; a gateway's client id, the agentic venue's DCR client id.
    #[serde(default)]
    pub secret: Option<answers::Secret>,
    /// A login venue's own fields in place of the pair, its `[[link]]` form's
    /// field names, each required; no other venue takes one.
    #[serde(flatten, deserialize_with = "login_fields")]
    pub fields: BTreeMap<String, answers::Secret>,
}

/// [`VenueLink::fields`]: every member [`VenueLink`] does not name, each a
/// string; the check of which names the venue takes follows the parse.
fn login_fields<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, answers::Secret>, D::Error> {
    use serde::Deserialize;
    use serde::de::Error;
    (BTreeMap::<String, Value>::deserialize(deserializer)?.into_iter())
        .map(|(name, value)| {
            let secret = answers::Secret::deserialize(value)
                .map_err(|_| D::Error::custom(format!("`{name}` is a JSON string")))?;
            Ok((name, secret))
        })
        .collect()
}

/// The user's own app on an OAuth venue, signed in in the browser.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VenueSignIn {
    /// A venue this build signs in by OAuth, as `link.venues` keys it.
    pub venue: String,
    /// The user's API key, the sign-in's `client_id`. Absent with `secret` on
    /// a venue that bounds a sign-in's life: the sealed record's key, secret
    /// and callback sign in again.
    #[serde(default)]
    pub key: Option<answers::Secret>,
    /// The user's API secret, the sign-in's `client_secret`.
    #[serde(default)]
    pub secret: Option<answers::Secret>,
    /// The callback registered with the user's app, `https://127.0.0.1:<port>`
    /// and an optional path, on a venue that takes one (default
    /// `https://127.0.0.1:8182`).
    #[serde(default)]
    pub callback: Option<String>,
    /// A refresh token the user already holds, on the venue that takes one:
    /// the sign-in page and the loopback are skipped.
    #[serde(default)]
    pub refresh_token: Option<answers::Secret>,
}

/// A process plugin's OAuth sign-in on the user's own app.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginSignIn {
    /// A plugin whose `[sign_in]` is `oauth`.
    pub plugin: String,
    /// The user's app's client id.
    pub client_id: answers::Secret,
    /// The user's app's client secret.
    pub client_secret: answers::Secret,
}

/// The sign-in a browser hands over unasked.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignInStart {
    /// A venue that signs in as a public client.
    pub venue: String,
}

/// The address an OAuth sign-in's browser stopped on.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignInRedirect {
    /// The address bar's URL after the sign-in, its `https://127.0.0.1` page
    /// never loaded; it carries the code, so it is never echoed or logged.
    pub url: answers::Secret,
}

/// A venue's credential to take out of the vault.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VenueUnlink {
    /// A `link.venues` key.
    pub venue: String,
    /// That env's record alone; absent, every env's.
    #[serde(default)]
    pub env: Option<LinkEnv>,
}

/// A Rust indicator, checked and stored on a Desk.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CustomIndicator {
    /// `[a-z][a-z0-9_]*`, 64 at most, and no registered indicator's, but one the Desk already holds.
    pub name: String,
    /// A Rust indicator: one file, `use taji::*;`, compiled on this machine to wasm, 256 KiB at most.
    pub source: String,
    /// What this version changes, kept with it: 1 KiB at most.
    #[serde(default)]
    pub note: Option<String>,
    /// The answers this version must give, each run on its own bars before it is stored: 16 cases and 256 KiB at most. Unset carries the newest version's over, a list replaces them, `[]` drops them.
    #[serde(default)]
    pub expected: Option<Vec<IndicatorAnswer>>,
}

/// A Rust indicator compiled and checked on the fixture without storing.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IndicatorCheck {
    /// A Rust indicator: one file, `use taji::*;`, compiled on this machine to wasm, 256 KiB at most.
    pub source: String,
    /// The Desk's indicator whose newest version's `expected` it is held to where `expected` is unset.
    #[serde(default)]
    pub name: Option<String>,
    /// The answers it is held to, as `write`'s.
    #[serde(default)]
    pub expected: Option<Vec<IndicatorAnswer>>,
}

fn check_script(text: &str, key: &'static str) -> Result<(), Reply> {
    if text.len() > desks_dir::MAX_SCRIPT {
        return Err(bad_ask(format!("{key} is past 256 KiB")));
    }
    Ok(())
}

fn check_expected(cases: Option<&Vec<IndicatorAnswer>>) -> Result<(), Reply> {
    cases.map_or(Ok(()), |cases| {
        crate::expected::validate_indicator(cases)
            .map_err(|why| bad_ask(format!("expected: {why}")))
    })
}

/// A `name` is [`crate::customs::named`]'s.
fn indicating(
    host: &taji_indicators_host::IndicatorHost,
    desk: DeskId,
    verb: &str,
    body: &[u8],
) -> Result<AppVerb, Reply> {
    Ok(match verb {
        "write" => {
            let CustomIndicator {
                name,
                source,
                note,
                expected,
            } = answers::ask(body)?;
            crate::customs::named(host, desk, &name).map_err(bad_ask)?;
            check_script(&source, "source")?;
            check_expected(expected.as_ref())?;
            AppVerb::IndicatorWrite {
                desk,
                name,
                source,
                note: note.unwrap_or_default(),
                expected,
            }
        }
        "compare" => AppVerb::IndicatorCompare {
            desk,
            ask: Box::new(answers::ask(body)?),
        },
        _ => {
            let IndicatorCheck {
                source,
                name,
                expected,
            } = answers::ask(body)?;
            check_script(&source, "source")?;
            check_expected(expected.as_ref())?;
            AppVerb::IndicatorCheck {
                desk,
                source,
                name,
                expected,
            }
        }
    })
}

/// `provider`, else 400: a word this build does not have, or one that takes no
/// key. A source seated on a record reads off its own key, and a plugin that signs in by a kind in `kinds` off its own record.
fn data_provider(
    provider: &str,
    kinds: &[SignInKind],
) -> Result<taji_brokerage::ProviderId, Reply> {
    use taji_brokerage::ProviderId;
    ProviderId::from_wire(provider)
        .filter(|provider| {
            taji_trading::hub::seat(*provider).is_some_and(Seat::record)
                || crate::plugin::signs_in(*provider).is_some_and(|kind| kinds.contains(&kind))
        })
        .ok_or_else(|| bad_ask("provider is not one that links a key or signs in"))
}

/// A typed body's word, verbatim; blank is missing. The value never reaches
/// the refusal: half of these are secrets.
fn filled(word: &str, name: &str) -> Result<String, Reply> {
    if word.trim().is_empty() {
        return Err(bad_ask(format!("{name} is missing or malformed")));
    }
    Ok(word.to_string())
}

/// A secret a body may leave out or null: blank is refused, never read as
/// left out.
fn filled_secret(secret: Option<answers::Secret>, name: &str) -> Result<Option<String>, Reply> {
    secret
        .map(|secret| filled(secret.as_str(), name))
        .transpose()
}

/// A secret a body must hold, refused as [`filled`] refuses a blank one.
fn required_secret(secret: Option<answers::Secret>, name: &str) -> Result<String, Reply> {
    filled_secret(secret, name)?.ok_or_else(|| bad_ask(format!("{name} is missing or malformed")))
}

/// The five verbs one Desk answers, whichever Desk the tree is, on `scope`'s token.
fn desk_verb(desk: DeskId, verb: &str, body: &[u8], scope: Scope) -> Result<AppVerb, Reply> {
    Ok(match verb {
        "write" => {
            let DeskFile { file, body } = answers::ask(body)?;
            AppVerb::Write { desk, file, body }
        }
        "add" => {
            let (author, text) = noted(body, scope)?;
            AppVerb::Note { desk, author, text }
        }
        "switch" => {
            let _: answers::Nothing = answers::ask(body)?;
            AppVerb::Switch { desk }
        }
        "rename" => AppVerb::Rename {
            desk,
            name: rename(body)?,
        },
        "delete" => {
            let _: answers::Nothing = answers::ask(body)?;
            AppVerb::Delete { desk }
        }
        // Unreachable: the caller's match named these five.
        _ => return Err(no_route()),
    })
}

/// A budget's dollars: a decimal string ≥ 0.
fn dollars(usd: &str) -> Option<Decimal> {
    usd.parse::<Decimal>()
        .ok()
        .filter(|usd| !usd.is_sign_negative())
}

/// The pane a user's ⌘W closes.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaneClosing {
    /// The pane's id, as `RemovePaneCmd.pane_id` is.
    pub pane_id: taji_chart::PaneId,
}

/// The answer `layout/keep` docks, and where.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaneKeeping {
    /// The answer's id, as the layout read's `answers[].pane_id` gives it.
    pub pane: taji_chart::PaneId,
    /// The pane it lands against, as `add_pane`'s; absent, the focused pane.
    #[serde(default)]
    pub anchor_pane_id: Option<taji_chart::PaneId>,
    /// As `add_pane`'s; absent, `right`.
    #[serde(default)]
    pub position: Option<taji_chart_objects::AgentPanePosition>,
    /// When a card's study or a table it docks runs again: `close`, absent, at each close of its bars; `pre_open`, at 09:00 New York on each US equities session day.
    #[serde(default)]
    pub due: crate::study::runs::Due,
}

/// A pane's props for `layout/set_props`: exactly one of `props` and `edits`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PropsSetting {
    /// A pane of the active layout, or an answer.
    pub pane: taji_chart::PaneId,
    /// The props whole, replacing the ones it holds; held to the pane kind's `props` schema, as `GET /read/plugins` lists it.
    #[serde(default, deserialize_with = "nullable")]
    pub props: Option<Option<Value>>,
    /// A JSON Patch (RFC 6902) of the props it holds, a `path` from their root (`/params/days/default`), every edit or none; what it makes is held to the same schema.
    #[serde(default)]
    pub edits: Option<Vec<json_patch::PatchOperation>>,
}

/// A `layout/set_props` body on `scope`'s token.
fn props_setting(desk: DeskId, body: &[u8], scope: Scope) -> Result<AppVerb, Reply> {
    let PropsSetting { pane, props, edits } = answers::ask(body)?;
    let write = match (props, edits) {
        (Some(props), None) => PropsWrite::Whole(props.unwrap_or_default()),
        (None, Some(edits)) => PropsWrite::Edits(edits),
        _ => return Err(bad_ask("exactly one of props and edits")),
    };
    Ok(AppVerb::SetProps {
        desk,
        pane,
        write,
        scope,
        chat: None,
    })
}

/// What `layout/set_props` answers: the layout, and what the view it wrote lacks.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct PropsSet {
    #[serde(flatten)]
    pub changed: Changed,
    /// Each part with no data of the `taji.view` it wrote; empty where every part has its data, and for another kind.
    pub short: Vec<crate::stock_panes::ShortPart>,
}

/// What `layout/keep` answers: the layout, and each lease layer it dropped.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Kept {
    /// `desk/<id>/layout`.
    pub node: String,
    /// The definitions of the lease's layers not bound: every one where the lease's chart is not a chart of the active layout, else each `add_indicator` refused.
    pub released: Vec<String>,
}

/// The link group `set_link` puts a pane in.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PaneLink {
    /// The pane's id, a pane of the active layout, the popup included, of any kind.
    pub pane_id: taji_chart::PaneId,
    /// The group; `null` or absent leaves the one it is in.
    #[serde(default)]
    pub link: Option<taji_pane_layout::Link>,
}

/// A new layout on a Desk, optionally shaped by `set_layout`'s preset and slot bindings.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutAddition {
    /// The layout's name; blank is 400, absent `Layout <id>`.
    #[serde(default)]
    pub name: Option<String>,
    /// The named grid preset to apply.
    #[serde(default)]
    pub preset: Option<taji_chart_objects::AgentLayoutPreset>,
    /// Per-slot bindings (row-major indices into the preset).
    #[serde(default)]
    pub panes: Option<Vec<taji_chart_objects::agent_command::SetLayoutSlot>>,
}

/// A copy of the active layout on a Desk.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutCopy {
    /// The new layout's name; blank is 400, absent `<the active name> copy`.
    #[serde(default)]
    pub name: Option<String>,
}

/// A layout on a Desk, named by its numeric id.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutId {
    /// The layout's numeric id.
    pub id: u32,
}

/// A layout on a Desk, renamed.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutRenaming {
    /// The layout's numeric id.
    pub id: u32,
    /// The layout's new name; blank is 400.
    pub name: String,
}

/// A desk's layouts in the strip order the window set.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutOrdering {
    /// Every layout's numeric id once, in the new order; else 400 and nothing moves.
    pub ids: Vec<u32>,
}

fn layout_name(name: Option<String>) -> Result<Option<String>, Reply> {
    match name {
        None => Ok(None),
        Some(name) => {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                Err(bad_ask("name is missing or malformed"))
            } else {
                Ok(Some(trimmed.to_string()))
            }
        }
    }
}

/// A `layouts` verb's body on `scope`'s token; a name is trimmed and never blank.
fn laying(desk: DeskId, verb: &str, body: &[u8], scope: Scope) -> Result<AppVerb, Reply> {
    Ok(match verb {
        "add" => {
            let LayoutAddition {
                name,
                preset,
                panes,
            } = answers::ask(body)?;
            let name = layout_name(name)?;
            let arrangement = (preset.is_some() || panes.is_some()).then(|| {
                let raw: Value = if body.is_empty() {
                    json!({})
                } else {
                    serde_json::from_slice(body).unwrap_or_else(|_| json!({}))
                };
                let mut input = serde_json::Map::new();
                for key in ["preset", "panes"] {
                    if !raw[key].is_null() {
                        input.insert(key.to_string(), raw[key].clone());
                    }
                }
                Value::Object(input)
            });
            AppVerb::LayoutAdd {
                desk,
                name,
                arrangement,
                scope,
            }
        }
        "pick" => {
            let LayoutId { id } = answers::ask(body)?;
            AppVerb::LayoutPick { desk, id }
        }
        "rename" => {
            let LayoutRenaming { id, name } = answers::ask(body)?;
            let name = layout_name(Some(name))?.unwrap_or_default();
            AppVerb::LayoutRename { desk, id, name }
        }
        "copy" => {
            let LayoutCopy { name } = answers::ask(body)?;
            AppVerb::LayoutCopy {
                desk,
                name: layout_name(name)?,
            }
        }
        "order" => {
            let LayoutOrdering { ids } = answers::ask(body)?;
            AppVerb::LayoutOrder { desk, ids }
        }
        _ => {
            let LayoutId { id } = answers::ask(body)?;
            AppVerb::LayoutRemove { desk, id }
        }
    })
}

/// `set_sync`'s toggles, the active layout's, at least one; an absent one keeps its value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SyncPatch {
    /// A `set_symbol` on one chart pane moves the Desk's other chart panes too, each keeping its own interval.
    pub symbol: Option<bool>,
    /// A `set_timeframe` on one chart pane moves the others too, each keeping its own symbol.
    pub interval: Option<bool>,
    /// The hovered time draws on every pane in the window.
    pub crosshair: Option<bool>,
    /// The others scroll to a scrolled chart's right-edge time (the window's).
    pub time: Option<bool>,
    /// The others take a preset's or zoom's visible dates (the window's).
    pub date_range: Option<bool>,
}

impl SyncPatch {
    pub fn apply(&self, sync: &mut taji_pane_layout::Sync) {
        sync.symbol = self.symbol.unwrap_or(sync.symbol);
        sync.interval = self.interval.unwrap_or(sync.interval);
        sync.crosshair = self.crosshair.unwrap_or(sync.crosshair);
        sync.time = self.time.unwrap_or(sync.time);
        sync.date_range = self.date_range.unwrap_or(sync.date_range);
    }
}

fn syncing(body: &[u8]) -> Result<SyncPatch, Reply> {
    let patch: SyncPatch = answers::ask(body)?;
    if patch == SyncPatch::default() {
        return Err(bad_ask("symbol, interval, crosshair, time or date_range"));
    }
    Ok(patch)
}

/// The styles built on ticks, which Taji's 1m-and-up bars cannot draw.
const TICK_STYLES: [&str; 3] = ["volume_footprint", "tpo", "session_volume_profile"];

/// A pane's measure, posted when the pane is measured and on resize: kept with the pane's view, it sizes the pane's later loads (a first paint one viewport + 100 bars, the reach and a scroll-back three viewports each; 300 bars a viewport while no window has said).
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Width {
    /// The plot's width in px, > 0.
    pub width: f64,
    /// The default frame's px a bar, > 0.
    pub spacing: f64,
}

fn widths(desk: DeskId, pane: Option<u32>, body: &[u8]) -> Result<AppVerb, Reply> {
    let Width { width, spacing } = answers::ask(body)?;
    if !(width > 0.0 && spacing > 0.0) {
        return Err(bad_ask("width and spacing are positive numbers of px"));
    }
    Ok(AppVerb::SetWidth {
        desk,
        pane,
        width,
        spacing,
    })
}

/// A pane or an answer whose reads take a pin, pinned to one provider, which `desk/<id>/layout` serves as its `provider`; a chart's bars load again on it (`view`'s `pin`).
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pinning {
    /// The pane's id, the path's where it names one: a pane of the active layout, the popup included, or an answer; absent, the path's, else the Desk's chart pane.
    #[serde(default)]
    pub pane_id: Option<u32>,
    /// A provider or an account handle, linked and on; `null` returns to the hub's ranking. Kept until then or the pane's end, the provider since unlinked or switched off included.
    #[serde(deserialize_with = "serde::Deserialize::deserialize")]
    #[schemars(schema_with = "required_pin")]
    pub provider: Option<String>,
}

/// `provider` is nullable but not optional: an absent one is 400.
fn required_pin(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    <Option<String> as schemars::JsonSchema>::json_schema(generator)
}

fn providing(desk: DeskId, path: Option<u32>, body: &[u8]) -> Result<AppVerb, Reply> {
    let Pinning { pane_id, provider } = answers::ask(body)?;
    let pane = match pane_id {
        Some(pane) if path.is_none_or(|path| path == pane) => Some(pane),
        Some(_) => {
            return Err(bad_ask(
                "pane_id is a pane's id, the path's where it names one",
            ));
        }
        None => path,
    };
    let state_dir = taji_persist::state_dir();
    let provider = (provider.as_deref())
        .map(|word| data::provider_word(&state_dir, word))
        .transpose()?;
    Ok(AppVerb::SetProvider {
        desk,
        pane,
        provider,
    })
}

/// A pane's view picks, the `view` node's words: at least one. An absent one keeps its value.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewPicks {
    /// The price scale.
    #[serde(default)]
    pub scale: Option<Scale>,
    /// The chart style; the tick styles (`volume_footprint`, `tpo`, `session_volume_profile`) are refused: they need tick data.
    #[serde(default, deserialize_with = "style_word")]
    pub style: Option<ChartStyle>,
    /// A renko, kagi or point-and-figure box size, > 0; `null` returns to the ATR box.
    #[serde(default, rename = "box", deserialize_with = "nullable")]
    pub box_size: Option<Option<f64>>,
    /// Items compared on the pane, at most 3, replacing the list whole (`[]` clears); not the pane's own symbol.
    #[serde(default)]
    pub compare: Option<Vec<String>>,
    /// The volume profile.
    #[serde(default)]
    pub profile: Option<bool>,
    /// A spread's legs drawn apart; a pane that is not a spread refuses it.
    #[serde(default)]
    pub legs: Option<bool>,
    /// The stack of panes, replaced whole (`[]` the default stack): exactly one `main`, each `share` > 0, at most one `maximized`, no indicator id twice, `log` off the main pane.
    #[serde(default)]
    pub panes: Option<Vec<StackedPane>>,
    /// The price axis inverted.
    #[serde(default)]
    pub invert: Option<bool>,
    /// The price-to-bar ratio, > 0; `null` unlocks it.
    #[serde(default, deserialize_with = "nullable")]
    pub ratio: Option<Option<f64>>,
    /// The side of the price axis.
    #[serde(default)]
    pub axis: Option<Axis>,
    /// The pane settings' own fields to set, each at its own words; the rest keep their values. One undo step (`edit settings`).
    #[serde(default)]
    pub settings: Option<serde_json::Map<String, Value>>,
    /// The pane's link group; `null` leaves it.
    #[serde(default, deserialize_with = "nullable")]
    pub link: Option<Option<taji_pane_layout::Link>>,
    /// A stock's bars on the provider's dividend-adjusted basis (`split-dividend-spinoff`, stored apart; Taji computes none; another class keeps its provider's own); the pane loads again. Refused on a frozen window pane.
    #[serde(default)]
    pub adjust_dividends: Option<bool>,
    /// The bars' session, as `/ws/market` reads it; the pane loads again. Refused on a pane that is not an intraday stock's or future's, or a frozen window.
    #[serde(default)]
    pub session: Option<taji_brokerage::EquitySession>,
}

/// One pane of a chart's stack, top to bottom: the price's (`main`) or indicators' own, each with its price axis. `ViewPane` as a body, whose absent members default.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StackedPane {
    /// The price's own pane.
    #[serde(default)]
    pub main: bool,
    /// The indicator ids drawn in it.
    #[serde(default)]
    pub indicators: Vec<String>,
    /// Its height against the others' (its stretch factor), > 0.
    pub share: f64,
    /// Collapsed; the price pane never is, and some pane stays open.
    #[serde(default)]
    pub collapsed: bool,
    /// Drawn alone, filling the stack; at most one pane is.
    #[serde(default)]
    pub maximized: bool,
    /// An indicator pane's own log scale (its axis foot's `L`); the price pane's is `scale`.
    #[serde(default)]
    pub log: bool,
}

impl From<StackedPane> for taji_pane_layout::ViewPane {
    fn from(pane: StackedPane) -> Self {
        Self {
            main: pane.main,
            indicators: pane.indicators,
            share: pane.share,
            collapsed: pane.collapsed,
            maximized: pane.maximized,
            log: pane.log,
        }
    }
}

/// `null` as `Some(None)`, an absent member (its `default`) as `None`.
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(deserializer).map(Some)
}

/// A style word, a tick style refused in its own words.
fn style_word<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ChartStyle>, D::Error> {
    use serde::de::Error as _;
    let Some(word) = <Option<String> as serde::Deserialize>::deserialize(deserializer)? else {
        return Ok(None);
    };
    if TICK_STYLES.contains(&word.as_str()) {
        return Err(D::Error::custom(format_args!("{word}: needs tick data")));
    }
    serde::Deserialize::deserialize(serde::de::value::StringDeserializer::new(word)).map(Some)
}

fn viewing(desk: DeskId, pane: Option<u32>, body: &[u8]) -> Result<AppVerb, Reply> {
    let picks: ViewPicks = answers::ask(body)?;
    if picks.scale.is_none()
        && picks.style.is_none()
        && picks.box_size.is_none()
        && picks.compare.is_none()
        && picks.profile.is_none()
        && picks.legs.is_none()
        && picks.panes.is_none()
        && picks.invert.is_none()
        && picks.ratio.is_none()
        && picks.axis.is_none()
        && picks.settings.is_none()
        && picks.link.is_none()
        && picks.adjust_dividends.is_none()
        && picks.session.is_none()
    {
        return Err(bad_ask(
            "scale, style, box, compare, profile, legs, panes, invert, ratio, axis, settings, link, adjust_dividends or session",
        ));
    }
    let box_size = picks.box_size;
    if box_size.flatten().is_some_and(|size| size <= 0.0) {
        return Err(bad_ask("box is a number > 0, or null"));
    }
    let ratio = picks.ratio;
    if ratio.flatten().is_some_and(|ratio| ratio <= 0.0) {
        return Err(bad_ask("ratio is a number > 0, or null"));
    }
    let compare = picks
        .compare
        .map(|items| {
            let items = (items.iter())
                .map(|item| {
                    taji_brokerage::parse_item(item)
                        .map_err(|why| bad_ask(format!("compare: {why}")))
                })
                .collect::<Result<Vec<_>, _>>()?;
            if items.len() > 3 {
                return Err(bad_ask("at most 3 compared"));
            }
            Ok(items)
        })
        .transpose()?;
    let panes = (picks.panes)
        .map(|panes| stacked(panes.into_iter().map(Into::into).collect()))
        .transpose()?;
    let settings = picks
        .settings
        .map(|patch| {
            taji_pane_layout::ChartSettings::default()
                .patched(&patch)
                .map_err(|why| bad_ask(format!("settings: {why}")))?;
            Ok::<_, Reply>(patch)
        })
        .transpose()?;
    Ok(AppVerb::SetView {
        desk,
        pane,
        scale: picks.scale,
        style: picks.style,
        box_size,
        compare,
        profile: picks.profile,
        legs: picks.legs,
        panes,
        invert: picks.invert,
        ratio,
        axis: picks.axis,
        settings,
        link: picks.link,
        adjust_dividends: picks.adjust_dividends,
        session: picks.session,
    })
}

/// `view.panes`: `[]`, or one `main` pane among panes of positive `share`,
/// at most one `maximized`, no indicator id twice, `log` off the main pane.
fn stacked(
    panes: Vec<taji_pane_layout::ViewPane>,
) -> Result<Vec<taji_pane_layout::ViewPane>, Reply> {
    if panes.is_empty() {
        return Ok(panes);
    }
    let refuse = |why: &str| Err(bad_ask(format!("panes: {why}")));
    if panes.iter().filter(|p| p.main).count() != 1 {
        return refuse("exactly one main pane");
    }
    if panes.iter().filter(|p| p.maximized).count() > 1 {
        return refuse("at most one maximized pane");
    }
    if !panes.iter().all(|p| p.share.is_finite() && p.share > 0.0) {
        return refuse("each share is a number > 0");
    }
    if panes.iter().any(|p| p.main && p.log) {
        return refuse("log is an indicator pane's; the price's is scale");
    }
    let mut ids: Vec<&String> = panes.iter().flat_map(|p| &p.indicators).collect();
    let all = ids.len();
    ids.sort();
    ids.dedup();
    if ids.len() != all {
        return refuse("an indicator in two panes");
    }
    Ok(panes)
}

/// The chart tools a client may perform. The pane-structure tools are the
/// `layout` node's ([`LAYOUT_VERBS`]) and answer 404 here.
const CHART_VERBS: [&str; 10] = [
    "add_annotation",
    "update_annotation",
    "delete_object",
    "set_anchors",
    "add_indicator",
    "update_indicator",
    "remove_indicator",
    "set_symbol",
    "set_timeframe",
    "set_visible_range",
];

/// The pane-structure commands, which are the `layout` node's rather than
/// a chart's: they shape the window, not one pane's contents. Ingested as the
/// chart tools they are named after (`chart.set_layout`), applied on the App's
/// pane-plan path.
const LAYOUT_VERBS: [&str; 8] = [
    "set_layout",
    "add_pane",
    "remove_pane",
    "focus_pane",
    "set_kind",
    "move_pane",
    "resize",
    "popup",
];

/// A chart or layout tool's body: the tool's own input (`taji_chart_objects`'
/// `*Cmd`) flattened, closed to any member it lacks. `ingest_chart_command`
/// stays the one check of the input's members ([`closed`] runs after it).
macro_rules! tool_body {
    ($($(#[$meta:meta])* $name:ident($cmd:ty);)*) => {$(
        #[derive(serde::Deserialize, schemars::JsonSchema)]
        #[serde(deny_unknown_fields)]
        $(#[$meta])*
        pub struct $name {
            #[serde(flatten)]
            pub cmd: $cmd,
        }
    )*};
}

tool_body! {
    /// A drawing added to a chart pane.
    #[schemars(transform = pane_is_the_paths)]
    NewAnnotation(taji_chart_objects::AddAnnotationCmd);
    /// A drawing's style or label changed.
    #[schemars(transform = pane_is_the_paths)]
    AnnotationEdit(taji_chart_objects::UpdateAnnotationCmd);
    /// A drawing or an indicator deleted.
    #[schemars(transform = pane_is_the_paths)]
    ObjectDeletion(taji_chart_objects::DeleteObjectCmd);
    /// A drawing's geometry set whole.
    #[schemars(transform = pane_is_the_paths)]
    Anchoring(taji_chart_objects::SetAnchorsCmd);
    /// A catalog indicator bound to a chart pane.
    #[schemars(transform = pane_is_the_paths)]
    NewIndicator(taji_chart_objects::AddIndicatorCmd);
    /// An indicator removed from a chart pane.
    #[schemars(transform = pane_is_the_paths)]
    IndicatorRemoval(taji_chart_objects::RemoveIndicatorCmd);
    /// A chart pane's symbol.
    #[schemars(transform = pane_is_the_paths)]
    SymbolPick(taji_chart_objects::SetSymbolCmd);
    /// A chart pane's timeframe.
    #[schemars(transform = pane_is_the_paths)]
    TimeframePick(taji_chart_objects::SetTimeframeCmd);
    /// A layout arranged: a preset and its slots.
    LayoutReshape(taji_chart_objects::agent_command::SetLayoutCmd);
    /// A pane added beside an anchor pane.
    NewPane(taji_chart_objects::agent_command::AddPaneCmd);
    /// A pane the agent created, removed.
    PaneRemoval(taji_chart_objects::agent_command::RemovePaneCmd);
    /// A pane focused.
    PaneFocus(taji_chart_objects::agent_command::FocusPaneCmd);
    /// A pane rekinded in place.
    PaneRekind(taji_chart_objects::agent_command::SetKindCmd);
    /// A pane moved beside, or into, another's stack.
    PaneMove(taji_chart_objects::agent_command::MovePaneCmd);
    /// A split's line moved.
    SplitResize(taji_chart_objects::agent_command::ResizeCmd);
    /// A pane of a kind brought up, else popped up over the canvas.
    PanePopup(taji_chart_objects::agent_command::PopupCmd);
}

/// An indicator's params changed, beside the window's own members.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = pane_is_the_paths)]
pub struct IndicatorEdit {
    #[serde(flatten)]
    pub cmd: taji_chart_objects::UpdateIndicatorCmd,
    /// The settings dialog previewing an edit: applied and framed, no undo step. The first on a binding opens a lease on its params before, owned by `client`, which Ok, any recorded update, the binding's removal, an undo or redo that moves it or a preview of those params back ends; when that connection closes the lease passes to the open connection that previewed last, else reverts the binding to them, no undo step, expecting what it last previewed, so any change since stands; one no open connection owns reverts after 10 minutes with no post.
    #[serde(default)]
    pub preview: bool,
    /// The params its one recorded step returns to, refused as the indicator refuses params.
    #[serde(default)]
    pub was: Option<Value>,
    /// The params it believes the binding holds: otherwise 409 `changed`, nothing applied.
    #[serde(default)]
    pub expect: Option<Value>,
    /// A `/ws/live` hello's `client`, owner of a preview's lease.
    #[serde(default)]
    pub client: Option<String>,
}

/// A chart pane's visible window, beside the window's own `pan`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(transform = pane_is_the_paths)]
pub struct RangePick {
    #[serde(flatten)]
    pub cmd: taji_chart_objects::SetVisibleRangeCmd,
    /// Whether the window's last move was a pan, the one move older history is read on: within a viewport of the oldest bar.
    #[serde(default)]
    pub pan: bool,
}

/// A chart tool's `pane_id` is the path's: a body may echo it, never differ, so the schema does not require it.
fn pane_is_the_paths(schema: &mut schemars::Schema) {
    if let Some(Value::Array(required)) = schema.get_mut("required") {
        required.retain(|name| name != "pane_id");
    }
}

/// `input`, the ingest gate having passed it, holds no member `tool`'s body lacks.
fn closed(tool: &str, input: &Value) -> Result<(), Reply> {
    let body = input.to_string();
    let body = body.as_bytes();
    match tool {
        "add_annotation" => answers::ask::<NewAnnotation>(body).map(drop),
        "update_annotation" => answers::ask::<AnnotationEdit>(body).map(drop),
        "delete_object" => answers::ask::<ObjectDeletion>(body).map(drop),
        "set_anchors" => answers::ask::<Anchoring>(body).map(drop),
        "add_indicator" => answers::ask::<NewIndicator>(body).map(drop),
        "update_indicator" => answers::ask::<IndicatorEdit>(body).map(drop),
        "remove_indicator" => answers::ask::<IndicatorRemoval>(body).map(drop),
        "set_symbol" => answers::ask::<SymbolPick>(body).map(drop),
        "set_timeframe" => answers::ask::<TimeframePick>(body).map(drop),
        "set_visible_range" => answers::ask::<RangePick>(body).map(drop),
        "set_layout" => answers::ask::<LayoutReshape>(body).map(drop),
        "add_pane" => answers::ask::<NewPane>(body).map(drop),
        "remove_pane" => answers::ask::<PaneRemoval>(body).map(drop),
        "focus_pane" => answers::ask::<PaneFocus>(body).map(drop),
        "set_kind" => answers::ask::<PaneRekind>(body).map(drop),
        "move_pane" => answers::ask::<PaneMove>(body).map(drop),
        "resize" => answers::ask::<SplitResize>(body).map(drop),
        "popup" => answers::ask::<PanePopup>(body).map(drop),
        _ => unreachable!("{tool} is no chart or layout tool"),
    }
}

/// One layout verb over the wire: the generated schema's own input, through the
/// same ingest gate the agent's tool call goes through, then the App's
/// pane-plan path. The answer is [`Panes`]. A body the
/// schema refuses is 400 (the client's to fix), a pane or split the Desk has
/// none of 404 `unknown_pane` or `unknown_split`, a split with no room 409
/// `no_room`, a popup of another kind 409 `popup_open`, any other refusal of
/// the plan or the apply 409 `declined`.
fn layout_verb(
    desk: DeskId,
    node: &str,
    tool: &str,
    body: &[u8],
    layout: &mut Layout<'_>,
) -> Reply {
    let input = if body.is_empty() {
        json!({})
    } else {
        match parse(body) {
            Ok(input) => input,
            Err(reply) => return reply,
        }
    };
    let command = match ingest_chart_command(&format!("chart.{tool}"), &input) {
        Ok(command) => command,
        Err(rejection) => return refused(&rejection),
    };
    if let Err(refused) = closed(tool, &input) {
        return refused;
    }
    match layout(desk, command) {
        Ok((pane_ids, short)) => Reply::of(
            200,
            &Panes {
                node: node.to_string(),
                pane_ids,
                short,
            },
        ),
        Err(refusal) => layout_refusal(&refusal),
    }
}

/// A layout apply's refusal in the engine's words (`<code>: <reason>`) as the
/// wire answers it: a code the layout verbs name keeps it, a lease layer
/// refused is the client's to fix, any other is 409 `declined`.
#[must_use]
pub fn layout_refusal(refusal: &str) -> Reply {
    let (code, reason) = refusal.split_once(": ").unwrap_or(("", refusal));
    match code {
        "unknown_pane" => Reply::refusal(Code::UnknownPane, reason),
        "unknown_split" => Reply::refusal(Code::UnknownSplit, reason),
        // As `layouts/pick` answers an unknown layout.
        "unknown_layout" => Reply::refusal(Code::Layout, reason),
        "no_room" => Reply::refusal(Code::NoRoom, reason),
        "popup_open" => Reply::refusal(Code::PopupOpen, reason),
        "bad_props" => Reply::refusal(Code::BadProps, reason),
        "no_props" => Reply::refusal(Code::NoProps, reason),
        "invalid_params" | "unknown_indicator" => bad_ask(reason),
        _ => declined(refusal),
    }
}

/// One chart tool over the wire: the tool's own input with `pane_id` taken
/// from the path, through the same ingest gate an agent's tool call goes
/// through. A verb goes to the apply seam and the answer names the node that
/// changed; a read goes to the app's read fork and the answer is its value.
fn chart_verb(
    index: &ChartIndex,
    node: &str,
    tool: &str,
    body: &[u8],
    chart: &mut Chart<'_>,
) -> Reply {
    let Some(pane_id) = index.chart_pane(node) else {
        return unnamed(node, index.unnamed_chart(node));
    };
    if !CHART_VERBS.contains(&tool) {
        return Reply::refusal(Code::NoVerb, format!("{node} has no verb {tool}"));
    }
    let mut input = if body.is_empty() {
        json!({})
    } else {
        match parse(body) {
            Ok(input) => input,
            Err(reply) => return reply,
        }
    };
    let Some(fields) = input.as_object_mut() else {
        return bad_ask("a tool input is an object");
    };
    // The path IS the routing key; a body may echo it but never disagree.
    if fields
        .get("pane_id")
        .is_some_and(|id| id.as_u64() != Some(u64::from(pane_id)))
    {
        return bad_ask("pane_id is the path's");
    }
    fields.insert("pane_id".to_string(), json!(pane_id));
    if tool == "set_visible_range" {
        for key in ["from", "to"] {
            let Some(word) = fields.get(key).filter(|word| !word.is_null()).cloned() else {
                continue;
            };
            match data::fetch_instant(key, &word, false) {
                Ok(Some(seconds)) => fields.insert(key.to_string(), json!(seconds)),
                Ok(None) => None,
                Err(refused) => return refused,
            };
        }
    }

    let command = match ingest_chart_command(&format!("chart.{tool}"), &input) {
        Ok(command) => command,
        Err(rejection) => return refused(&rejection),
    };
    if let Err(refused) = closed(tool, &input) {
        return refused;
    }
    let target = command.target_object_id();
    match chart(command) {
        Ok(Charted::Applied(outcome, seq)) => Reply::of(
            200,
            &Changed::at(index.chart_path(pane_id, &changed_tail(target, &outcome))).sequenced(seq),
        ),
        Ok(Charted::Loading) => Reply::of(202, &Changed::at(index.chart_path(pane_id, "view"))),
        Err(reply) => reply,
    }
}

/// The ticket's route for its draft (`intent`, which names its row): the
/// status and the body `trading/orders/<class>/route` answers, over the
/// instrument facts `asset` its row's last render read (the default is none,
/// which refuses nothing) and each row's measured `sample`.
#[must_use]
pub fn route_answer(
    link: &Value,
    holders: &[String],
    intent: &RouteIntent,
    money: &dyn Fn(&str) -> Option<Value>,
    asset: &AssetFacts,
    sample: &dyn Fn(&str) -> Sample,
) -> TicketRoute {
    match route_of(
        link,
        holders,
        &|_| None,
        &|account| account_flags(money(account).as_ref()),
        &|_| asset.clone(),
        sample,
        intent,
    ) {
        Ok(routed) => TicketRoute::Routed(routed),
        Err(refusal) => TicketRoute::Refused(route_refused(&refusal).1),
    }
}

/// What the ticket's `route` carries: the route, or its refusal.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum TicketRoute {
    Routed(Route),
    Refused(RouteRefusal),
}

/// `trading/<account>/account`'s `money`, `None` for a row with no book here.
fn money_of(trading: &TradingNode, account: &str) -> Option<Value> {
    Some(trading.read(&format!("trading/{account}/account"))?["money"].clone())
}

/// A row's own flags: shorting enabled and the options level's digit, each
/// `None` unknown.
type Flags = (Option<bool>, Option<u8>);

/// A row's [`Flags`] off its `money`.
fn account_flags(money: Option<&Value>) -> Flags {
    let Some(money) = money else {
        return (None, None);
    };
    let level = money["options_level"]
        .as_str()
        .and_then(|level| level.chars().find(char::is_ascii_digit))
        .and_then(|digit| digit.to_digit(10))
        .map(|digit| digit as u8);
    (money["shorting_enabled"].as_bool(), level)
}

/// `venue`'s provider's facts in `facts`, else unknown.
fn facts_of(
    facts: &HashMap<taji_brokerage::ProviderId, AssetFacts>,
    venue: Option<taji_types::Venue>,
) -> AssetFacts {
    venue
        .and_then(taji_trading::venues::provider)
        .and_then(|provider| facts.get(&provider).cloned())
        .unwrap_or_default()
}

/// The one route every order door takes, `route`, `preview` and `place`: the
/// account rows off `link`, whether each row's own adapter trades the class
/// (`classes`) and what its venue (or the sim) declares for it, who already holds the
/// symbol (`holders`, rule 2's owners), each row's buying power
/// (`buying_power`, [`buying_power`] off the book), the venue's flags on the
/// symbol (`asset`, per venue), each row's own flags (`flags`,
/// [`account_flags`]), each row's measured sample for the class (`sample`,
/// [`sample_of`]), the standing preference and the routing switch, then
/// `taji_trading::route`, where approval and `explicit` are checked.
///
/// # Errors
/// The rule's [`Refusal`].
pub fn route_of(
    link: &Value,
    holders: &[String],
    buying_power: &dyn Fn(&str) -> Option<Decimal>,
    flags: &dyn Fn(&str) -> Flags,
    asset: &dyn Fn(Option<taji_types::Venue>) -> AssetFacts,
    sample: &dyn Fn(&str) -> Sample,
    intent: &RouteIntent,
) -> Result<Route, Refusal> {
    let rows: Vec<RouteRow> = link["accounts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|row| {
            let account = row["id"].as_str().unwrap_or_default().to_string();
            let venue = row["brokerage"]
                .as_str()
                .and_then(taji_types::Venue::from_wire);
            let (shorting_enabled, options_level) = flags(&account);
            RouteRow {
                sample: sample(&account),
                can: Capable {
                    trade: Some(trades(row, intent.class)),
                    ..coverage::capable(venue, intent.class)
                },
                holds: holders.contains(&account),
                buying_power: buying_power(&account),
                asset: asset(venue),
                shorting_enabled,
                options_level,
                account,
                alias: row["alias"].as_str().unwrap_or_default().to_string(),
                venue,
                live: row["live"].as_bool().unwrap_or_default(),
                bound: row["bound"].as_bool().unwrap_or_default(),
                approved: row["approved"].as_bool().unwrap_or_default(),
            }
        })
        .collect();
    taji_trading::route::route(
        intent,
        &rows,
        link["prefer"]["orders"][intent.class.wire()].as_str(),
        link["prefer"]["routing"] == "explicit",
        taji_trading::config::venue_fee,
    )
}

/// Whether `row` of `link.accounts` lists `class` in its `classes`.
fn trades(row: &Value, class: InstrumentClass) -> bool {
    row["classes"]
        .as_array()
        .is_some_and(|classes| classes.iter().any(|word| word == class.wire()))
}

/// `trading/<account>/account`'s buying power for `class`, what the route
/// weighs ([`taji_trading::buying_power_of`]). `None` for a row with no book
/// here or none polled yet.
#[must_use]
pub fn buying_power(
    trading: &TradingNode,
    account: &str,
    class: InstrumentClass,
) -> Option<Decimal> {
    taji_trading::buying_power_of(
        &trading.read(&format!("trading/{account}/account"))?["money"],
        class,
    )
}

/// `account`'s measured sample for `class` off its journal fold, empty for a
/// row with no model here.
pub fn sample_of(trading: &TradingNode, account: &str, class: InstrumentClass) -> Sample {
    trading
        .model_of(&format!("trading/{account}/"))
        .map(|(model, _)| model.sample(class))
        .unwrap_or_default()
}

/// What `orders/<class>/route` answers: where the order would land, and who
/// on that row holds its `activate` rules.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct RouteAnswer {
    #[serde(flatten)]
    pub route: Route,
    /// Present where `kind` carries `constraints.activate`.
    #[serde(flatten)]
    pub hold: Option<ActivateHold>,
}

/// Who on the routed row holds an order's `activate` rules.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct ActivateHold {
    /// `taji` for a rule naming `judge`, else the row's `capability.activate` for the order; `null` beside `refusal`.
    pub held_by: Option<taji_brokerage::Holder>,
    /// `<acct> does not hold <words>`; absent where the row holds them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

/// What `orders/<class>/preview` answers: the route, and the routed row's preview beside it.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Previewed {
    #[serde(flatten)]
    pub route: RouteAnswer,
    #[serde(flatten)]
    pub preview: taji_brokerage::Preview,
}

/// What `orders/<class>/place` answers: the routed row's orders node, and the row and rule the route chose.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct OrderRouted {
    #[serde(flatten)]
    pub sent: IntentSent,
    /// The handle of the row the route chose.
    pub account: String,
    pub rule: taji_trading::route::Rule,
}

/// Where `kind` carries `activate` rules, who on `account` holds them.
fn held_by(trading: &TradingNode, account: &str, kind: &OrderKind) -> Option<ActivateHold> {
    if kind.constraints().is_none_or(|c| c.activate.is_empty()) {
        return None;
    }
    let node = format!("trading/{account}/orders");
    let (model, _) = trading.model_of(&node)?;
    Some(match model.holder(kind) {
        Ok(holder) => ActivateHold {
            held_by: Some(holder),
            refusal: None,
        },
        Err(tail) => ActivateHold {
            held_by: None,
            refusal: Some(format!("{account} does not hold {tail}")),
        },
    })
}

/// A route's refusal as its body reads, beyond the envelope.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct RouteRefusal {
    /// The refusal's code, such as `account`, `not_bound`, `ambiguous`, `no_route` or `account_required`.
    pub error: Code,
    /// The refusal in a sentence.
    pub reason: String,
    /// `no_route`'s verdict per row, or `account_required`'s bound handles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<RefusedRows>,
    /// `ambiguous`'s two holders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holders: Option<Vec<String>>,
}

/// The rows a route's refusal names.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum RefusedRows {
    Verdicts(Vec<taji_trading::route::Verdict>),
    Handles(Vec<String>),
}

/// A route's refusal: its status, and the body naming its rows.
fn route_refused(refusal: &Refusal) -> (u16, RouteRefusal) {
    let error = match refusal {
        Refusal::Unknown(_) => Code::Account,
        Refusal::NotBound(_) => Code::NotBound,
        Refusal::LiveIntent { word, .. } => (*word).into(),
        Refusal::Ambiguous { .. } => Code::Ambiguous,
        Refusal::NoRoute { .. } => Code::NoRoute,
        Refusal::AccountRequired { .. } => Code::AccountRequired,
    };
    let mut answer = RouteRefusal {
        error,
        reason: refusal.to_string(),
        rows: None,
        holders: None,
    };
    match refusal {
        Refusal::NoRoute { rows, .. } => answer.rows = Some(RefusedRows::Verdicts(rows.clone())),
        Refusal::Ambiguous { holders } => answer.holders = Some(holders.clone()),
        Refusal::AccountRequired { rows, .. } => {
            answer.rows = Some(RefusedRows::Handles(rows.clone()));
        }
        _ => {}
    }
    (error.status(), answer)
}

/// The gate's or the dispatcher's own rejection, structured: the client is a
/// program and the violations are the message. A `changed` one (another
/// client's edit since the window's `expect`) is 409 `changed`, not the
/// client's to fix but to read again.
pub fn refused(rejection: &IngestRejection) -> Reply {
    let changed = rejection
        .violations
        .iter()
        .any(|violation| violation.code == taji_chart_objects::ViolationCode::Changed);
    let mut body = json!(rejection);
    body["error"] = json!(if changed { "changed" } else { "bad_ask" });
    body["reason"] = json!(
        rejection
            .violations
            .iter()
            .map(|violation| violation.message.as_str())
            .collect::<Vec<_>>()
            .join("; ")
    );
    Reply::json(if changed { 409 } else { 400 }, &body)
}

/// 409 `declined`: the trading model or the pane apply refused an ask that
/// parsed, in its own words.
fn declined(why: impl std::fmt::Display) -> Reply {
    Reply::refusal(Code::Declined, why)
}

fn draft_verb(
    model: &TradingModel,
    verb: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Acted {
    Some(match verb {
        "stage" => Err(stage(model, body, by, spawn).unwrap_or_else(|refused| refused)),
        "edit" => Err(edit(model, body, by, spawn).unwrap_or_else(|refused| refused)),
        "clear" => answers::ask::<OneClick>(body)
            .and_then(|_| model.clear_draft(by).map_err(seated).map(|()| 200)),
        "place" => Err(place(model, body, by, spawn).unwrap_or_else(|refused| refused)),
        "build" => Err(build(model, body, by, spawn).unwrap_or_else(|refused| refused)),
        "stands" => Err(answers::ask::<Standing>(body).map_or_else(
            |refused| refused,
            |Standing { kind }| Reply::of(200, &stakes::Stands::of(model, &kind, None)),
        )),
        "place_built" => match answers::ask::<BuiltPlacing>(body) {
            Ok(placing) => {
                let (model, by) = (model.clone(), by.clone());
                Err(awaited(spawn, async move {
                    send_built(&model, placing, by).await
                }))
            }
            Err(refused) => Err(refused),
        },
        _ => return None,
    })
}

/// `draft/place`: the order [`built`], sent. 202 means it is journaled, or was
/// placed; a place that ends unjournaled answers its refusal. The body's `live`
/// alone authorizes a live account, never a staged draft's own.
fn place(model: &TradingModel, body: &[u8], by: &Actor, spawn: &Spawn<'_>) -> Result<Reply, Reply> {
    let placing: DraftPlacing = answers::ask(body)?;
    let asked = asked(&parse(body)?);
    let (rev, live, held) = (
        placing.rev,
        placing.assent.live(),
        placing.held == Some(true),
    );
    let intent_id = placing.intent_id;
    let (model, by) = (model.clone(), by.clone());
    Ok(awaited(spawn, async move {
        let built = match built_or_known(&model, placing, asked, &by).await {
            Ok(built) => built,
            Err(answer) => return answer,
        };
        let reduces = built.stands.reduces(&built.kind);
        let order = built.order;
        let id = intent_id.unwrap_or_else(|| taji_types::ids::mint("intent"));
        let Some(rev) = rev else {
            let placing = BuiltPlacing {
                order,
                live,
                held,
                intent_id: id,
                asked,
                reduces,
            };
            return send_built(&model, placing, by).await;
        };
        let claim = match intent_id {
            Some(id) => match claimed(&model, id, &by, &order.kind(), asked).await {
                Ok(claim) => Some(claim),
                Err(answer) => return answer,
            },
            None => None,
        };
        // Still the draft built above, or it is not placed.
        let Some(draft) = model.claim_draft(rev) else {
            return stale_draft();
        };
        let node = format!("trading/{}/draft", model.account());
        let replaces = draft.replaces.is_some();
        let placing = model.clone();
        let place = async move { placing.place_staged(draft, live, by, id).await };
        sent(&model, id, claim, node, replaces, place).await
    }))
}

/// `draft/build`, in process alone ([`DRAFT_BUILD`]): what `draft/place` of the
/// same body would send, [`Built`], or its answer; nothing is written or held.
fn build(model: &TradingModel, body: &[u8], by: &Actor, spawn: &Spawn<'_>) -> Result<Reply, Reply> {
    let placing: DraftPlacing = answers::ask(body)?;
    let asked = asked(&parse(body)?);
    let (model, by) = (model.clone(), by.clone());
    Ok(awaited(spawn, async move {
        match built_or_known(&model, placing, asked, &by).await {
            Ok(built) => Reply::of(200, &built),
            Err(answer) => answer,
        }
    }))
}

/// What a place asks for, which a repeat of its `intent_id` asks again: the
/// staged draft's `rev`, else a UUIDv5 of the body as it is read ([`spelt`])
/// without what changes no order: its `intent_id` and `expires_ms`, a draft's
/// `rationale`, and its `spot` where it states a price.
fn asked(body: &Value) -> Uuid {
    use serde::Deserialize as _;
    if let Some(rev) = body["rev"].as_str().and_then(|rev| rev.parse().ok()) {
        return rev;
    }
    let mut body = spelt(body);
    if let Some(terms) = body.as_object_mut() {
        terms.remove("intent_id");
        terms.remove("expires_ms");
    }
    if let Some(draft) = body.get_mut("draft").and_then(Value::as_object_mut) {
        draft.remove("rationale");
        let word = (draft.get("order_type")).and_then(|word| OrderType::deserialize(word).ok());
        let exec = order_type(word, None).ok().flatten();
        if draft.contains_key("legs") || exec.is_some_and(Exec::priced) {
            draft.remove("spot");
        }
    }
    Uuid::new_v5(&Uuid::NAMESPACE_OID, body.to_string().as_bytes())
}

/// `value` in the one spelling of what it is read as: a member `null` left out,
/// a side in lower case, an item as its node names it, and a decimal a string
/// without the zeros that end it.
fn spelt(value: &Value) -> Value {
    let decimal = |value: &Value| {
        let read = serde_json::from_value::<Decimal>(value.clone());
        read.map_or_else(|_| value.clone(), |read| json!(read.normalize()))
    };
    match value {
        Value::Object(members) => (members.iter())
            .filter(|(_, member)| !member.is_null())
            .map(|(name, member)| {
                let side = (member.as_str()).filter(|_| name == "side");
                let member = side.map_or_else(|| spelt(member), |s| json!(s.to_lowercase()));
                (name.clone(), member)
            })
            .collect(),
        Value::Array(values) => values.iter().map(spelt).collect(),
        Value::Number(_) => decimal(value),
        Value::String(text) => match taji_brokerage::parse_item(text) {
            Ok(item) => json!(item.to_string()),
            Err(_) if text.contains('.') => decimal(value),
            Err(_) => value.clone(),
        },
        Value::Bool(_) | Value::Null => value.clone(),
    }
}

/// An order as `draft/place` sends it, its card shows it and an approval holds it.
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Built {
    pub(crate) order: Draft,
    /// The order with its exits, whoever holds them.
    pub(crate) kind: OrderKind,
    /// The legs only Taji would hold.
    pub(crate) taji_holds: Vec<String>,
    pub(crate) stands: stakes::Stands,
}

/// [`built`], the journal asked first: a repeat is told of its own order
/// whatever has changed since it was sent.
async fn built_or_known(
    model: &TradingModel,
    placing: DraftPlacing,
    asked: Uuid,
    by: &Actor,
) -> Result<Built, Reply> {
    live_ok(model, placing.assent.live())?;
    if let Some(id) = minted(placing.intent_id)? {
        let names = match &placing.draft {
            Some(terms) => named_order(terms),
            // The staged draft the place names: its repeat, once placed, names none.
            None => (model.draft())
                .filter(|draft| placing.rev == Some(draft.rev))
                .map(|draft| draft.kind()),
        };
        let legs = names.as_ref().map(order_legs);
        let on = Some(model.account());
        if let Some(said) = (model.known(id, by, on, legs.as_deref(), Some(asked))).await {
            return Err(known(id, said));
        }
    }
    built(model, placing, by)
}

/// An order on what `terms` trade and the side they trade it on, all
/// [`order_legs`] reads of one: a repeat is judged by it before its order is
/// built, which the market may since refuse. `None` for an item that is none.
fn named_order(terms: &DraftStaging) -> Option<OrderKind> {
    let side = (terms.terms.side).map_or(Side::Buy, |SideWord(side)| side);
    let mut order = Draft::human(item(&terms.symbol).ok()?, Decimal::ONE, Decimal::ONE, side);
    order.legs = terms.terms.legs.value().cloned().unwrap_or_default();
    Some(order.kind())
}

/// `id` held for one place of `kind`, asked as `asked`, else the answer of what
/// it is placed as already: taken since [`built_or_known`], or since the order
/// an approval sends was built.
async fn claimed(
    model: &TradingModel,
    id: Uuid,
    by: &Actor,
    kind: &OrderKind,
    asked: Uuid,
) -> Result<Claim, Reply> {
    let (legs, on) = (order_legs(kind), Some(model.account()));
    match model.claim(id, by, on, Some(&legs)).await {
        Ok(claim) => Ok(claim),
        Err(said) => {
            let judged = (model.known(id, by, on, Some(&legs), Some(asked))).await;
            Err(known(id, judged.unwrap_or(said)))
        }
    }
}

/// The order a `draft/place` names or states, checked as it is sent and
/// written nowhere: its `draft`, which is [`whole`], fitted as a seat fits it
/// but for the clock; or the staged draft its `rev` names, left unclaimed.
fn built(model: &TradingModel, placing: DraftPlacing, by: &Actor) -> Result<Built, Reply> {
    let held = placing.held == Some(true);
    let order = match (placing.rev, placing.draft) {
        (None, Some(terms)) => {
            if placing.intent_id.is_none() {
                return Err(bad_ask(
                    "draft needs an intent_id, so a repeat is not a second order",
                ));
            }
            whole(&terms).map_err(bad_ask)?;
            let (mut order, _) = shaped(model, terms, by)?;
            // Never the clock's: the order sent is the one shown, at any minute.
            order
                .session
                .get_or_insert(taji_brokerage::EquitySession::Regular);
            let order = model.fitted(order).map_err(seated)?;
            sized(&order, model.per_point(&order.symbol)).map_err(bad_ask)?;
            order
        }
        (Some(rev), None) => {
            let staged = model.draft().ok_or_else(nothing_staged)?;
            if staged.rev != rev {
                return Err(stale_draft());
            }
            staged.yields_to(by).map_err(seated)?;
            staged
        }
        _ => {
            return Err(bad_ask(
                "draft/place takes the rev of a staged draft, or the order's terms as draft",
            ));
        }
    };
    let taji_holds = placeable(model, &order, held, placing.rev.is_none())?;
    let kind = order.kind();
    Ok(Built {
        stands: stakes::Stands::of(model, &kind, order.replaces),
        kind,
        taji_holds,
        order,
    })
}

/// What a place refuses before anything is sent, whoever asks and whenever: the
/// legs only Taji would hold, `held` accepting them. `own` is an order that is
/// not the ticket's, whose bracket would write over a plan the ticket's may.
fn placeable(
    model: &TradingModel,
    draft: &Draft,
    held: bool,
    own: bool,
) -> Result<Vec<String>, Reply> {
    let symbol = draft.symbol.key();
    tradable(&draft.order(model.account()).kind)?;
    if let Some(detail) = (draft.replaces).and_then(|id| model.unreplaceable(id, &symbol)) {
        return Err(Reply::refusal(Code::NotWorking, detail));
    }
    if !draft.pairs.is_empty() {
        if own && model.plan(&symbol).is_some() {
            return Err(declined(format!("{symbol} has a plan; nothing was sent")));
        }
        if let Some(crate::trading::ticket::Unsent::Dropped(words)) = crate::trading::ticket::drops(
            draft,
            &model.protection(&symbol),
            model.account(),
            !model.symbol(&symbol).position_qty.is_zero(),
        ) {
            return Err(declined(format!("{words}; clear the pairs")));
        }
    }
    match model.placing_check(draft, false) {
        Ok(()) => Ok(Vec::new()),
        Err(taji_trading::TradingError::HeldExits { legs, .. }) if held => Ok(legs),
        Err(err) => Err(held_worded(err)),
    }
}

/// Why a `draft`'s terms leave Taji a choice, carry a staged draft's, or are
/// [`dropped`]: an order that is not in the ticket says all of itself.
fn whole(draft: &DraftStaging) -> Result<(), String> {
    let DraftStaging {
        object,
        replaces,
        compare,
        terms,
        assent,
        ..
    } = draft;
    for (stated, word) in [
        (terms.track.value().is_some(), "track"),
        (replaces.is_some(), "replaces"),
        (object.is_some(), "object"),
        (compare.is_some(), "compare"),
    ] {
        if stated {
            return Err(format!("{word} is a staged draft's"));
        }
    }
    let spread = terms.legs.value();
    let limit = matches!(terms.order_type, Some(OrderType::Limit));
    let market = matches!(terms.order_type, Some(OrderType::Market));
    let pairs = terms.pairs.value().into_iter().flatten();
    let pairs: Vec<&PairPoints> = pairs
        .chain(terms.exits.value().into_iter().flatten())
        .collect();
    let distance = |stop: &StopPoint| matches!(stop, StopPoint::At(ExitPoint::Distance(_)));
    let sizes = [
        terms.qty.value().is_some(),
        terms.sizes.is_some(),
        terms.risk_budget.value().is_some(),
        terms.notional.value().is_some(),
    ];
    let words = if assent.live.is_some() {
        "live goes beside draft"
    } else if assent.one_click.is_some() {
        "one_click goes beside draft"
    } else if spread.is_none() && terms.order_type.is_none() {
        "draft states its order_type"
    } else if matches!(terms.order_type, Some(OrderType::StopLimit))
        && terms.limit.value().is_none()
    {
        "a stop_limit states its limit"
    } else if spread.is_some_and(|legs| {
        terms.net.value().is_none() || legs.iter().any(|leg| leg.effect.is_none())
    }) {
        "a spread states its net and each leg's effect"
    } else if terms.risk_pct.is_some() || terms.funds_pct.is_some() {
        "draft states its size, not a percent"
    } else if sizes.into_iter().filter(|stated| *stated).count() != 1 {
        "draft states one size: qty, sizes, risk_budget or notional"
    } else if market && terms.notional.value().is_some() {
        "a market order states qty, not notional"
    } else if terms.stop.value().is_some_and(distance)
        || (pairs.iter())
            .any(|pair| distance(&pair.stop) || matches!(pair.take, Some(ExitPoint::Distance(_))))
    {
        "draft states each exit as a price"
    } else if terms.takes.value().is_some() && terms.runner.is_none() {
        "takes states runner: whether part of the size rides the stop alone"
    } else if spread.is_none()
        && !(limit || market)
        && (terms.stop.value().is_some() || !pairs.is_empty())
    {
        "exits ride a limit or market entry"
    } else if let Some(words) = dropped(draft) {
        words
    } else {
        return Ok(());
    };
    Err(words.into())
}

/// The first term a `draft` states that an order of its type and class goes out without.
fn dropped(draft: &DraftStaging) -> Option<&'static str> {
    let DraftStaging {
        symbol,
        spot,
        terms,
        ..
    } = draft;
    let spread = terms.legs.value().is_some();
    let typed = terms.order_type;
    let class = item(symbol).ok().and_then(|item| item.class());
    let off_regular = matches!(
        terms.session.value(),
        Some(DraftSession::Extended | DraftSession::H24)
    );
    [
        (
            terms.limit.value().is_some() && !matches!(typed, Some(OrderType::StopLimit)),
            "limit is a stop_limit's",
        ),
        (
            terms.trail.is_some() && !matches!(typed, Some(OrderType::TrailingStop)),
            "trail is a trailing_stop's",
        ),
        (
            terms.runner.is_some() && terms.stop.value().is_none() && terms.takes.value().is_none(),
            "runner goes with stop and takes",
        ),
        (
            !spread && terms.net.value().is_some(),
            "net is a spread's; a single leg takes price",
        ),
        (
            spread && terms.price.value().is_some(),
            "price is a single leg's; a spread takes net",
        ),
        (
            spread && terms.side.is_some(),
            "side is a single leg's; a spread's legs state theirs",
        ),
        (
            spread && typed.is_some(),
            "order_type is a single leg's; a spread rests at its net",
        ),
        (
            matches!(
                typed,
                Some(OrderType::Market | OrderType::Moo | OrderType::Moc | OrderType::TrailingStop)
            ) && terms.price.value().is_some_and(|price| price != spot),
            "a market, moo, moc or trailing_stop order rests at no price: price is its spot",
        ),
        (
            off_regular
                && class.is_some_and(|class| {
                    !matches!(class, InstrumentClass::Equity | InstrumentClass::Option)
                }),
            "a session off regular is an equity or option order's",
        ),
    ]
    .into_iter()
    .find_map(|(dropped, words)| dropped.then_some(words))
}

/// Why a `draft`'s size, now fitted, is not one it states: a budget Taji
/// would size at the clip, nothing, or exits it would round.
fn sized(order: &Draft, per_point: Option<Decimal>) -> Result<(), &'static str> {
    if order.risk_budget.is_some()
        && (order.pairs.is_empty() || !order.inferred.exec.priced() || per_point.is_none())
    {
        return Err("risk_budget needs a stop, an entry price and a known point value; send qty");
    }
    if order.qty.is_zero() {
        return Err("the draft sizes nothing to send");
    }
    let exits = order.pairs.len().max(order.exits.len());
    if exits > 0 && (!order.qty.fract().is_zero() || order.qty < Decimal::from(exits)) {
        return Err("each exit covers at least one whole share");
    }
    Ok(())
}

/// The in-process `POST` target on a `trading/<acct>/draft` node that answers
/// what `draft/place` of its body would send: no row of [`routes::CORE`], so no
/// client reaches it, as [`DRAFT_PLACE_BUILT`].
pub(crate) const DRAFT_BUILD: &str = "draft/build";

/// The in-process `POST` target that answers how an order door's kind stands on
/// the account ([`stakes::Stands`]), as [`Built`] says it of a draft's.
const DRAFT_STANDS: &str = "draft/stands";

/// What [`DRAFT_STANDS`] is asked of.
#[derive(serde::Serialize, serde::Deserialize)]
struct Standing {
    kind: OrderKind,
}

/// The in-process `POST` target that sends a [`BuiltPlacing`].
const DRAFT_PLACE_BUILT: &str = "draft/place_built";

/// An order built for a `draft/place`, sent as it was built.
#[derive(serde::Serialize, serde::Deserialize)]
struct BuiltPlacing {
    order: Draft,
    live: bool,
    held: bool,
    intent_id: Uuid,
    /// [`asked`] of the place it was built for.
    asked: Uuid,
    /// The symbols whose position its card said it reduces, which it still must
    /// as it is sent.
    reduces: Vec<String>,
}

/// The one send of an order that is not in the ticket, whoever asks: its id
/// claimed, what may have changed since it was built judged again, and the
/// order itself never built again.
async fn send_built(model: &TradingModel, placing: BuiltPlacing, by: Actor) -> Reply {
    let BuiltPlacing {
        order,
        live,
        held,
        intent_id: id,
        asked,
        reduces,
    } = placing;
    let refused = live_ok(model, live).and_then(|()| minted(Some(id)).map(|_| ()));
    if let Err(refused) = refused {
        return refused;
    }
    let claim = match claimed(model, id, &by, &order.kind(), asked).await {
        Ok(claim) => claim,
        Err(answer) => return answer,
    };
    if let Err(refused) = placeable(model, &order, held, true) {
        let said = serde_json::from_slice::<Value>(&refused.body).unwrap_or_default();
        let why = said["reason"].as_str().unwrap_or_default().to_string();
        model.refused(id, order.kind(), why).await;
        return refused;
    }
    let node = format!("trading/{}/orders/{id}", model.account());
    let placing = model.clone();
    let place =
        async move { (placing.place_built(order, live, by, id, Some(asked), &reduces)).await };
    sent(model, id, Some(claim), node, false, place).await
}

/// The answer of `place`, the place of `id`, `claim` held until the journal
/// answers for the id or nothing will: 202 and the order's id, or what refused
/// it, in its notice's words. One whose answer was lost was sent, unconfirmed.
async fn sent(
    model: &TradingModel,
    id: Uuid,
    claim: Option<Claim>,
    node: String,
    replaces: bool,
    place: impl Future<Output = Result<Uuid, taji_trading::TradingError>> + Send + 'static,
) -> Reply {
    let ended = model.launch(id, Box::pin(place)).await;
    drop(claim);
    let (node, id) = match ended {
        // A modify the venue takes in place keeps the replaced order's id.
        Some(Ok(moved)) if replaces => {
            (format!("trading/{}/orders/{moved}", model.account()), moved)
        }
        Some(Err(taji_trading::TradingError::Refused(why))) => return declined(why),
        Some(Err(refused))
            if !matches!(refused, taji_trading::TradingError::AmbiguousSubmit { .. }) =>
        {
            return held_worded(refused);
        }
        _ => (node, id),
    };
    Reply::of(202, &IntentSent::at(node, id))
}

/// What `draft/place`, `account/market` and a position's `close` and `reverse` answer, and an order door's repeat of an `intent_id`: the node, and the id the order goes out under.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct IntentSent {
    #[serde(flatten)]
    pub changed: Changed,
    /// The id the order goes out under, whatever comes of it: one refused after the 202 reads at `orders/<intent_id>`. A modify the venue replaces keeps the replaced order's, and a reverse's is its closing order's, or its opening one's where another order had closed the position first.
    pub intent_id: Uuid,
}

impl IntentSent {
    fn at(node: impl Into<String>, intent_id: Uuid) -> Self {
        Self {
            changed: Changed::at(node),
            intent_id,
        }
    }
}

/// An order door's `intent_id`: 400 `bad_ask` for any version but 7.
fn minted(intent_id: Option<Uuid>) -> Result<Option<Uuid>, Reply> {
    match intent_id {
        Some(id) if id.get_version_num() != 7 => {
            Err(bad_ask("intent_id is a UUIDv7 the sender mints"))
        }
        id => Ok(id),
    }
}

/// An order door's answer for an `intent_id` it places nothing under.
fn known(id: Uuid, known: Known) -> Reply {
    match known {
        Known::InFlight => Reply::refusal(
            Code::InFlight,
            format!("an order under {id} is being placed; send it again once that answers"),
        ),
        Known::Placed { account } => Reply::of(
            200,
            &IntentSent::at(format!("trading/{account}/orders/{id}"), id),
        ),
        Known::Reused(why) => Reply::refusal(Code::IntentIdReused, why),
    }
}

fn working_verb(
    model: &TradingModel,
    id: Uuid,
    verb: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Acted {
    Some(match verb {
        "cancel" => answers::ask::<OneClick>(body).and_then(|_| {
            if model.ended(id) {
                return Err(Reply::refusal(
                    Code::NotWorking,
                    format!("{id} is no longer working on {}", model.account()),
                ));
            }
            let model = model.clone();
            started(spawn, async move {
                let _ = model.cancel(id).await;
            })
        }),
        "reprice" => match answers::ask(body).and_then(|repricing: Repricing| {
            let live = repricing.assent.live();
            live_ok(model, live)?;
            Ok((repricing.priced()?, live, repricing.held_at()?))
        }) {
            Ok(_) if model.held_by_taji(id) => Err(Reply::refusal(
                Code::Held,
                "held by Taji; cancel and place again",
            )),
            Ok((_, _, at)) if !model.repriceable(id, at) => Err(Reply::refusal(
                Code::NotWorking,
                format!("{id} is no longer working on {}", model.account()),
            )),
            Ok((_, _, at))
                if let Some(taji_trading::TradingError::Break { word, detail }) =
                    model.partly_filled(id, at) =>
            {
                Err(Reply::refusal(word.into(), detail))
            }
            Ok((price, ..)) if let Some(why) = model.off_tick(id, price) => Err(declined(why)),
            Ok((price, live, at)) => {
                let (model, by) = (model.clone(), by.clone());
                started(spawn, async move {
                    let _ = model.reprice(id, at, price, live, by).await;
                })
            }
            Err(reply) => Err(reply),
        },
        _ => return None,
    })
}

/// `trading/<acct>/orders/<venue id>` as `orders/<intent id>` for a venue id an
/// order of ours was acked, replaced or adopted under; the caller asks it only
/// where no node holds the id.
fn venue_alias(trading: &TradingNode, node: &str) -> Option<String> {
    let (model, tail) = trading.model_of(node)?;
    let id = tail
        .strip_prefix("orders/")
        .filter(|id| !id.is_empty() && !id.contains('/'))?;
    let intent = model.order_by_venue_id(id)?;
    Some(format!("{}{intent}", node.strip_suffix(id)?))
}

/// `trading/<acct>/orders/<id>` as the node of the order working in `<id>`'s
/// stead, where a reprice placed one.
fn live_order(trading: &TradingNode, node: &str) -> Option<String> {
    let (model, tail) = trading.model_of(node)?;
    let id = tail.strip_prefix("orders/")?;
    let live = model.successor(Uuid::parse_str(id).ok()?)?;
    Some(format!("{}{live}", node.strip_suffix(id)?))
}

/// A venue-held ORDER, by the venue's own id: `reprice` and `cancel` adopt it
/// into the journal as ours, then act as on an order of ours; a row that
/// cannot adopt still cancels at the venue.
fn venue_order_verb(
    model: &TradingModel,
    order_id: &str,
    verb: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Acted {
    if order_id.is_empty() {
        return Some(Err(bad_ask("no order id")));
    }
    let (model, order_id, by) = (model.clone(), order_id.to_string(), by.clone());
    Some(match verb {
        "cancel" => answers::ask::<OneClick>(body).and_then(|_| {
            started(spawn, async move {
                let _ = model.cancel_venue_held(&order_id).await;
            })
        }),
        "reprice" => match answers::ask(body).and_then(|repricing: Repricing| {
            let live = repricing.assent.live();
            live_ok(&model, live)?;
            Ok((repricing.priced()?, live, repricing.held_at()?))
        }) {
            Ok((price, live, at)) => match model.venue_repriceable(&order_id, at, price) {
                Ok(()) => started(spawn, async move {
                    let _ = model
                        .reprice_venue_held(&order_id, at, price, live, by)
                        .await;
                }),
                Err(taji_trading::TradingError::Break { word, detail }) => {
                    Err(Reply::refusal(word.into(), detail))
                }
                Err(taji_trading::TradingError::Refused(why)) => Err(declined(why)),
                Err(err) => Err(declined(err)),
            },
            Err(reply) => Err(reply),
        },
        _ => return None,
    })
}

fn account_verb(
    model: &TradingModel,
    node: &str,
    verb: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Acted {
    Some(match verb {
        // The account's one verb: it opens a position, adds to one, and reduces
        // one on the opposing side.
        "market" => match answers::ask(body).and_then(|order: MarketOrder| {
            let live = order.assent.live();
            live_ok(model, live)?;
            let intent_id = minted(order.intent_id)?;
            Ok((
                item(&order.symbol)?,
                order.side.0,
                order.qty,
                live,
                intent_id,
            ))
        }) {
            Ok((symbol, side, qty, live, intent_id)) => {
                let (model, by, node) = (model.clone(), by.clone(), node.to_string());
                Err(awaited(spawn, async move {
                    let claim = match intent_id {
                        Some(id) => {
                            let leg = match &symbol {
                                Subject::Instrument(instrument) => Some([(instrument, side)]),
                                _ => None,
                            };
                            let legs = leg.as_ref().map(<[_; 1]>::as_slice);
                            match model.claim(id, &by, Some(model.account()), legs).await {
                                Ok(claim) => Some(claim),
                                Err(said) => return known(id, said),
                            }
                        }
                        None => None,
                    };
                    // Minted before the place so the 202 names the order, refused or not.
                    let id = intent_id.unwrap_or_else(|| taji_types::ids::mint("intent"));
                    let placing = model.clone();
                    let place = async move {
                        let _ = placing
                            .place_at_market_by(&symbol, side, qty, live, &by, id)
                            .await;
                    };
                    model.launch(id, Box::pin(place)).await;
                    drop(claim);
                    Reply::of(202, &IntentSent::at(node, id))
                }))
            }
            Err(reply) => Err(reply),
        },
        _ => return None,
    })
}

/// `orders/cancel_all`: every working order of ours, on every symbol, and
/// what each cancel did, once every one has resolved.
fn cancel_all(model: &TradingModel, node: &str, spawn: &Spawn<'_>) -> Reply {
    let (model, node) = (model.clone(), node.to_string());
    awaited(spawn, async move {
        let all = model.cancel_all().await;
        let asked =
            all.cancelled.len() + all.filled.len() + all.unresolved.len() + all.refused.len();
        let why = |rows: Vec<(Uuid, String)>| -> Vec<NotCancelled> {
            rows.into_iter()
                .map(|(id, reason)| NotCancelled { id, reason })
                .collect()
        };
        Reply::of(
            200,
            &Cancellations {
                changed: Changed::at(node),
                answer: format!("CANCELLED {} of {asked}", all.cancelled.len()),
                cancelled: all.cancelled,
                filled: all.filled,
                unresolved: why(all.unresolved),
                refused: why(all.refused),
            },
        )
    })
}

/// What `orders/cancel_all` answers once every cancel resolved.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Cancellations {
    #[serde(flatten)]
    pub changed: Changed,
    /// `CANCELLED <c> of <n>`: `n` the orders asked, `c` how many the venue confirmed.
    pub answer: String,
    /// The ids the venue confirmed cancelled.
    pub cancelled: Vec<Uuid>,
    /// The ids filled before the cancel landed.
    pub filled: Vec<Uuid>,
    /// No terminal within the cancel's wait: the order may still rest; reconcile reads the venue.
    pub unresolved: Vec<NotCancelled>,
    /// The venue's or the book's words.
    pub refused: Vec<NotCancelled>,
}

/// An order a cancel did not end, and why.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct NotCancelled {
    /// The order's id.
    pub id: Uuid,
    /// Why the cancel did not end it: the venue's or the book's words.
    pub reason: String,
}

/// What `breaks/<break_id>/adopt` answers once the adoption is recorded.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct BreakAdopted {
    #[serde(flatten)]
    pub changed: Changed,
    /// `ADOPTED <instrument> <expected> -> <actual>`.
    pub answer: String,
}

/// What `draft/stage` and `draft/edit` answer: the draft's node and the `rev` it was seated under.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DraftSeated {
    #[serde(flatten)]
    pub changed: Changed,
    /// The uuid naming the draft's terms, which the draft node and the ticket carry: a seat that changes no field keeps it, any other mints a new one, and none outlives a restart.
    pub rev: Uuid,
}

/// `positions/<word>/{close,reverse}`, `word` as [`TradingModel::position_symbol`]
/// reads it: every order of ours the venue still works or Taji holds there withdrawn, then
/// the net left at market; `reverse` then sends that net the other way.
/// 202 only once the journal holds the order; a close that sends none says why ([`unclosed`]).
fn position_verb(
    model: &TradingModel,
    node: &str,
    word: &str,
    verb: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Reply {
    if verb == "exercise" {
        return exercise(model, word, body, by, spawn);
    }
    let reverse = match verb {
        "close" => false,
        "reverse" => true,
        _ => return Reply::refusal(Code::NoVerb, format!("{node} has no verb {verb}")),
    };
    let act = match answers::ask::<PositionAct>(body) {
        Ok(act) => act,
        Err(reply) => return reply,
    };
    let (live, expect) = (act.assent.live(), act.expect);
    let expires = (act.expires_ms).and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok());
    let Some(symbol) = model.position_symbol(word) else {
        return no_instrument(word);
    };
    match model.closing(&symbol, live) {
        Ok(net) if let Some(shown) = expect.filter(|shown| *shown != net) => Reply::refusal(
            Code::Moved,
            format!(
                "{symbol} on {} is now {net}, not {shown} as shown; nothing was sent",
                model.account()
            ),
        ),
        Ok(_) => {
            let id = taji_types::ids::mint("intent");
            let (model, by) = (model.clone(), by.clone());
            let node = node.to_string();
            awaited(spawn, async move {
                let (closing, held) = (model.clone(), symbol.clone());
                let close = async move {
                    if reverse {
                        (closing.reverse_position_by(&held, live, &by, id, expires)).await
                    } else {
                        (closing.close_position_by(&held, live, &by, id, expires)).await
                    }
                };
                let ended = model.launch(id, Box::pin(close)).await;
                match ended {
                    None => Reply::of(202, &IntentSent::at(node, id)),
                    Some(Err(err)) => unclosed(&model, &symbol, err),
                    Some(Ok(())) => Reply::refusal(
                        Code::Flat,
                        format!(
                            "another order closed {symbol} on {} first; nothing was sent",
                            model.account()
                        ),
                    ),
                }
            })
        }
        Err(err) => unclosed(model, &symbol, err),
    }
}

/// Why a close or reverse of `symbol` sent nothing.
fn unclosed(model: &TradingModel, symbol: &str, err: taji_trading::TradingError) -> Reply {
    let account = model.account();
    let (word, detail) = match err {
        taji_trading::TradingError::LiveIntent { word, detail } => (word.into(), detail),
        taji_trading::TradingError::Unsupported(detail) => (Code::Unsupported, detail),
        taji_trading::TradingError::Expired(detail) => (Code::Expired, detail),
        taji_trading::TradingError::Config(word) if word == "flat" => (
            Code::Flat,
            format!("nothing is held on {symbol} on {account}"),
        ),
        taji_trading::TradingError::Config(word) if word == "closing" => (
            Code::Closing,
            format!("a close of {symbol} on {account} is in flight"),
        ),
        taji_trading::TradingError::Config(word) if word == "venue closed" => (
            Code::VenueClosed,
            // A held position's symbol is untyped text.
            if InstrumentClass::of_symbol(symbol) == InstrumentClass::Option {
                "the venue is closed and an option closes at market in regular hours only; place a limit, DAY or GTC".to_string()
            } else {
                format!("{symbol} is outside its Globex session; close it when the session opens")
            },
        ),
        err => return worded(err),
    };
    Reply::refusal(word, detail)
}

/// `trading/resume`, off any seated model: the halts it lifts stop every account's orders.
fn resume_trading(root: &dyn RootSource, body: &[u8], spawn: &Spawn<'_>) -> Reply {
    let Resuming { reason } = match answers::ask(body) {
        Ok(asked) => asked,
        Err(reply) => return reply,
    };
    let Some(model) = root.trading().and_then(TradingNode::seated).cloned() else {
        return Reply::refusal(
            Code::NotBound,
            "no account is connected yet; resume once one is",
        );
    };
    awaited(spawn, async move {
        match model.resume_trading(&reason).await {
            Ok(()) => Reply::of(200, &Changed::at("trading")),
            Err(err) => worded(err),
        }
    })
}

/// `breaks/<break_id>/adopt`: `{reason, class?}`, answered once the journal has.
fn break_verb(
    model: &TradingModel,
    node: &str,
    id: &str,
    verb: &str,
    body: &[u8],
    spawn: &Spawn<'_>,
) -> Reply {
    if verb != "adopt" {
        return Reply::refusal(Code::NoVerb, format!("{node} has no verb {verb}"));
    }
    let Adoption { reason, class, .. } = match answers::ask(body) {
        Ok(adoption) => adoption,
        Err(reply) => return reply,
    };
    let reason = reason.unwrap_or_default();
    let class = match class {
        None => None,
        Some(word) => match order_class(&word) {
            Some(class) => Some(class),
            None => return bad_ask(format!("class: not an order class: {word:?}")),
        },
    };
    let open = model.read(&format!("trading/{}/breaks/{id}", model.account()));
    let Some((id, open)) = Uuid::parse_str(id).ok().zip(open) else {
        return Reply::refusal(
            Code::NotOpen,
            format!("break {id} is not open on {}", model.account()),
        );
    };
    let (model, node) = (model.clone(), node.to_string());
    awaited(spawn, async move {
        match model.adopt_break(id, &reason, class).await {
            Ok(()) => Reply::of(
                200,
                &BreakAdopted {
                    changed: Changed::at(node),
                    answer: format!(
                        "ADOPTED {} {} -> {}",
                        open["instrument"].as_str().unwrap_or_default(),
                        open["expected"].as_str().unwrap_or_default(),
                        open["actual"].as_str().unwrap_or_default(),
                    ),
                },
            ),
            Err(taji_trading::TradingError::Break { word, detail }) => {
                let detail = if word == taji_trading::Word::NotConfirmed {
                    format!("{detail} (sightings {})", open["sightings"])
                } else {
                    detail
                };
                Reply::refusal(word.into(), detail)
            }
            Err(err) => declined(err),
        }
    })
}

/// `positions/<contract>/exercise`, answered once the venue has.
fn exercise(
    model: &TradingModel,
    contract: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Reply {
    let asked = match answers::ask::<Exercising>(body) {
        Ok(asked) => asked,
        Err(reply) => return reply,
    };
    let qty = match asked.qty {
        None => None,
        Some(qty) if qty > Decimal::ZERO => Some(qty),
        Some(_) => return bad_ask("qty is not a quantity"),
    };
    let action = asked.action.unwrap_or(ExerciseAction::Exercise);
    let force = asked.force.unwrap_or(false);
    let live = asked.assent.live();
    if let Err(reply) = live_ok(model, live) {
        return reply;
    }
    let (model, contract, by) = (model.clone(), contract.to_string(), by.clone());
    awaited(spawn, async move {
        let (word, detail) = match model
            .exercise(&contract, qty, action, force, live, &by)
            .await
        {
            Ok(()) => {
                let answer = match (action, qty) {
                    (ExerciseAction::Exercise, Some(qty)) => format!("EXERCISED {qty} {contract}"),
                    (ExerciseAction::Exercise, None) => format!("EXERCISED {contract}"),
                    (ExerciseAction::DoNotExercise, _) => format!("DNE {contract}"),
                };
                return Reply::of(200, &Exercised { answer });
            }
            Err(
                taji_trading::TradingError::LiveIntent { word, detail }
                | taji_trading::TradingError::Break { word, detail },
            ) => (word.into(), detail),
            Err(taji_trading::TradingError::Unsupported(detail)) => (Code::Unsupported, detail),
            Err(err) => (Code::Refused, err.to_string()),
        };
        Reply::refusal(word, detail)
    })
}

/// What `positions/<contract>/exercise` answers once the venue has.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Exercised {
    /// `EXERCISED <qty> <contract>`, `EXERCISED <contract>` without `qty`, `DNE <contract>` for `do_not_exercise`.
    pub answer: String,
}

/// `groups/{create,update,split,merge}`: the account's groups changed by
/// their holder, answered once it has.
fn groups_verb(
    model: &TradingModel,
    node: &str,
    verb: &str,
    body: &[u8],
    spawn: &Spawn<'_>,
) -> Reply {
    use taji_brokerage::GroupEdit;
    let edit = match verb {
        "create" => answers::ask::<GroupCreation>(body).and_then(|asked| {
            Ok(GroupEdit::Create {
                members: members(&asked.members)?,
            })
        }),
        "update" => answers::ask::<GroupUpdate>(body).and_then(|asked| {
            Ok(GroupEdit::Update {
                members: members(&asked.members)?,
                id: asked.id,
            })
        }),
        "split" => answers::ask::<GroupSplit>(body).and_then(|asked| {
            Ok(GroupEdit::Split {
                parts: (asked.parts.iter())
                    .map(|part| members(part))
                    .collect::<Result<_, _>>()?,
                id: asked.id,
            })
        }),
        "merge" => {
            answers::ask::<GroupMerge>(body).map(|asked| GroupEdit::Merge { ids: asked.ids })
        }
        _ => return Reply::refusal(Code::NoVerb, format!("{node} has no verb {verb}")),
    };
    let edit = match edit {
        Ok(edit) => edit,
        Err(reply) => return reply,
    };
    let model = model.clone();
    awaited(spawn, async move {
        match model.regroup(&edit).await {
            Ok(ids) => Reply::of(200, &Regrouped { ids }),
            Err(refusal) => Reply::refusal(Code::from(&refusal), refusal),
        }
    })
}

/// Each member's item as the held row's symbol, which the holder keys on.
fn members(asked: &[taji_trading::GroupMember]) -> Result<Vec<taji_brokerage::Member>, Reply> {
    (asked.iter())
        .map(|m| match taji_brokerage::parse_item(&m.item) {
            Ok(Subject::Instrument(instrument)) => Ok(taji_brokerage::Member {
                instrument_id: instrument.id(),
                qty: m.qty,
            }),
            Ok(_) => Err(bad_ask(format!("{}: not one instrument", m.item))),
            Err(why) => Err(bad_ask(format!("item {why}"))),
        })
        .collect()
}

/// What `groups/{create,update,split,merge}` answer once the holder has.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Regrouped {
    /// The ids of the groups the edit left; `[]` where it left none.
    pub ids: Vec<String>,
}

/// A door's class word, `None` for one that is not
/// [`InstrumentClass::orderable`]: each orderable class has one door,
/// `trading/orders/<class>/{place,preview}` and `/describe/trading/orders/<class>`.
fn order_class(word: &str) -> Option<InstrumentClass> {
    InstrumentClass::of_wire(word).filter(|class| class.orderable())
}

/// `OrderKind` as JSON Schema, the same at every order door, every subschema
/// inlined but `Exec`, which recurses through a vol hedge and rides in
/// `$defs`.
#[must_use]
pub fn order_schema() -> Value {
    let mut settings = schemars::generate::SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    let mut schema = serde_json::to_value(
        settings
            .into_generator()
            .into_root_schema_for::<OrderKind>(),
    )
    .unwrap_or_default();
    unkeyed(&mut schema);
    schema
}

/// Drops every `$schema` key, at any depth: a strict MCP client refuses one
/// inside a tool's input schema.
fn unkeyed(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("$schema");
            map.values_mut().for_each(unkeyed);
        }
        Value::Array(items) => items.iter_mut().for_each(unkeyed),
        _ => {}
    }
}

/// `trading/orders/<class>/{route,preview,place}`: any shape of `class` the
/// intent model spells, routed by the kernel — `account` in the body names the
/// row, which the kernel still refuses an order its venue certainly refuses.
/// `route` answers where it would land and sends nothing;
/// `place` routes again rather than trusting either, and a place the venue
/// then refuses is never re-sent.
fn order_verb(
    root: &dyn RootSource,
    trading: &TradingNode,
    class: InstrumentClass,
    verb: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Reply {
    if !matches!(verb, "route" | "preview" | "place") {
        return Reply::refusal(
            Code::NoVerb,
            format!("trading/orders/{} has no verb {verb}", class.wire()),
        );
    }
    let asked = match placing(class, body) {
        Ok(asked) => asked,
        Err(reply) => return reply,
    };
    if asked.account.is_none()
        && let Some(reply) = connecting(root.link(), asked.live)
    {
        return reply;
    }
    let holders = trading.holders(&crate::trading::underlying(&asked.kind));
    let intent = RouteIntent::of(&asked.kind, &holders, asked.live, asked.account.clone());
    let item = facts_item(&asked.kind);
    let providers = item
        .as_ref()
        .map(|_| providers_of(root.link(), class, &intent, &holders))
        .unwrap_or_default();
    if providers.is_empty() && verb != "place" {
        let routed = order_routed(
            root.link(),
            trading,
            verb,
            asked,
            (&holders, &intent),
            &HashMap::new(),
            by,
        );
        return match routed {
            Routed::Now(reply) => reply,
            Routed::Later(reply) => awaited(spawn, reply),
        };
    }
    // The facts are vendor reads and a place answers once journaled: both off this thread.
    let (link, trading, verb) = (root.link().clone(), trading.clone(), verb.to_string());
    let (item, by) = (item.unwrap_or_default(), by.clone());
    awaited(spawn, async move {
        let mut asked = asked;
        if verb == "place"
            && let Some(id) = asked.intent_id
        {
            let legs = order_legs(&asked.kind);
            match trading
                .claim(id, &by, asked.account.as_deref(), Some(&legs))
                .await
            {
                Ok(claim) => asked.claim = claim,
                Err(said) => return known(id, said),
            }
        }
        let facts = if providers.is_empty() {
            HashMap::new()
        } else {
            instrument_facts(&trading, &providers, class, &item).await
        };
        let routed = order_routed(
            &link,
            &trading,
            &verb,
            asked,
            (&holders, &intent),
            &facts,
            &by,
        );
        match routed {
            Routed::Now(reply) => reply,
            Routed::Later(reply) => reply.await,
        }
    })
}

/// How long an order waits on its candidate venues' `get/instrument`; a read
/// past it passes, as an unknown fact does.
pub(crate) const FACTS_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// The item whose `get/instrument` facts an order is weighed on: a single
/// order's instrument, a spread's none (its legs are each a venue's own).
pub(crate) fn facts_item(kind: &OrderKind) -> Option<String> {
    matches!(kind, OrderKind::Order { .. }).then(|| kind.instrument().id())
}

/// The providers whose facts the route will weigh, once each: the named row's
/// (rule 3), else the bound holders' (rule 2), else those behind the bound
/// rows on the intent's side (a live one approved) that trade `class` (rule 4).
fn providers_of(
    link: &Value,
    class: InstrumentClass,
    intent: &RouteIntent,
    holders: &[String],
) -> Vec<taji_brokerage::ProviderId> {
    let bound = |row: &&Value| row["bound"].as_bool() == Some(true);
    let accounts = link["accounts"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let rows: Vec<&Value> = if let Some(named) = &intent.account {
        accounts
            .iter()
            .filter(|row| row["id"].as_str() == Some(named))
            .collect()
    } else if intent.owned {
        accounts
            .iter()
            .filter(|row| {
                row["id"]
                    .as_str()
                    .is_some_and(|id| holders.iter().any(|h| h == id))
            })
            .collect()
    } else {
        accounts
            .iter()
            .filter(|row| {
                let live = row["live"].as_bool() == Some(true);
                live == intent.live && (!live || row["approved"].as_bool() == Some(true))
            })
            .collect()
    };
    let mut providers = Vec::new();
    for row in rows.into_iter().filter(bound) {
        let venue = row["brokerage"]
            .as_str()
            .and_then(taji_types::Venue::from_wire);
        if let Some(provider) = venue.and_then(taji_trading::venues::provider)
            && trades(row, class)
            && !providers.contains(&provider)
        {
            providers.push(provider);
        }
    }
    providers
}

/// Each provider's `get/instrument` facts on `symbol`, read in parallel
/// under one [`FACTS_WAIT`] deadline; a refusal, a panic or the deadline is
/// the default, which passes.
async fn instrument_facts(
    trading: &TradingNode,
    providers: &[taji_brokerage::ProviderId],
    class: InstrumentClass,
    symbol: &str,
) -> HashMap<taji_brokerage::ProviderId, AssetFacts> {
    let reads: Vec<_> = providers
        .iter()
        .map(|&provider| {
            let (trading, symbol) = (trading.clone(), symbol.to_string());
            let read =
                tokio::spawn(async move { trading.instrument(provider, class, &symbol).await });
            (provider, read)
        })
        .collect();
    let deadline = tokio::time::Instant::now() + FACTS_WAIT;
    let mut facts = HashMap::new();
    for (provider, read) in reads {
        let row = tokio::time::timeout_at(deadline, read).await;
        let known = match row {
            Ok(Ok(Some(row))) => AssetFacts::of(&row),
            _ => AssetFacts::default(),
        };
        facts.insert(provider, known);
    }
    facts
}

/// An order door's answer: at once, or after a read (a preview, a spread's
/// net).
enum Routed {
    Now(Reply),
    Later(Pin<Box<dyn Future<Output = Reply> + Send>>),
}

/// The route of `intent` over `facts`, then the verb on the chosen row.
fn order_routed(
    link: &Value,
    trading: &TradingNode,
    verb: &str,
    asked: Placing,
    (holders, intent): (&[String], &RouteIntent),
    facts: &HashMap<taji_brokerage::ProviderId, AssetFacts>,
    by: &Actor,
) -> Routed {
    let Placing {
        kind,
        ref_price,
        live,
        intent_id,
        claim,
        ..
    } = asked;
    let routed = route_of(
        link,
        holders,
        &|account| buying_power(trading, account, intent.class),
        &|account| account_flags(money_of(trading, account).as_ref()),
        &|venue| facts_of(facts, venue),
        &|account| sample_of(trading, account, intent.class),
        intent,
    );
    let routed = match (verb, routed) {
        (_, Ok(routed)) => routed,
        // The would-be choice, shown before the caller names a row.
        ("route" | "preview", Err(Refusal::AccountRequired { would, .. })) => Route {
            rule: taji_trading::route::Rule::Explicit,
            ..*would
        },
        (_, Err(Refusal::NotBound(account))) => {
            return Routed::Now(Reply::refusal(Code::NotBound, unbound_why(link, &account)));
        }
        (_, Err(refusal)) => {
            let (status, answer) = route_refused(&refusal);
            return Routed::Now(Reply::of(status, &answer));
        }
    };
    let answer = RouteAnswer {
        hold: held_by(trading, &routed.account, &kind),
        route: routed.clone(),
    };
    if verb == "route" {
        return Routed::Now(Reply::of(200, &answer));
    }
    let node = format!("trading/{}/orders", routed.account);
    let Some((model, _)) = trading.model_of(&node) else {
        if verb == "preview" {
            let preview = taji_brokerage::Preview {
                venue: taji_brokerage::VenuePreview::Error {
                    error: unbound_why(link, &routed.account),
                },
                fill: None,
                net: None,
                natural: None,
                payoff: None,
                contract: None,
                notional: None,
                warnings: Vec::new(),
                greeks: None,
                feed: None,
            };
            return Routed::Now(Reply::of(
                200,
                &Previewed {
                    route: answer,
                    preview,
                },
            ));
        }
        return Routed::Now(settling(link, &routed.account).unwrap_or_else(|| {
            Reply::refusal(Code::NotBound, unbound_why(link, &routed.account))
        }));
    };
    if let Err(refused) = model.chaseable(&kind) {
        return Routed::Now(bad_ask(refused));
    }
    let model = model.clone();
    if verb == "preview" {
        return Routed::Later(Box::pin(async move {
            if let Err(refused) = model.chase_tick(&kind).await {
                return bad_ask(refused);
            }
            match model.preview_order(kind, ref_price, live).await {
                Ok(preview) => Reply::of(
                    200,
                    &Previewed {
                        route: answer,
                        preview,
                    },
                ),
                Err(
                    refused @ taji_trading::TradingError::Intent(
                        taji_brokerage::intent::IntentError::NetSign { .. },
                    ),
                ) => bad_ask(refused),
                Err(refused) => declined(refused),
            }
        }));
    }
    if let Err(reply) = live_ok(&model, live) {
        return Routed::Now(reply);
    }
    let id = intent_id.unwrap_or_else(|| taji_types::ids::mint("intent"));
    let placed = OrderRouted {
        sent: IntentSent::at(node, id),
        account: routed.account,
        rule: routed.rule,
    };
    let why = routed.why;
    let (placing, checked, by) = (model.clone(), kind.clone(), by.clone());
    let place = async move {
        let _ = placing
            .place_order(kind, ref_price, by, live, Some(why), id)
            .await;
    };
    Routed::Later(Box::pin(async move {
        // A spread's net word is held to its legs' quote, and a chase's step
        // to the venue's tick, before the place.
        if matches!(checked, OrderKind::Spread { .. }) || checked.chase().is_some() {
            if let Err(refused) = model.net_sign_of(&checked).await {
                return bad_ask(refused);
            }
            if let Err(refused) = model.chase_tick(&checked).await {
                return bad_ask(refused);
            }
        }
        model.launch(id, Box::pin(place)).await;
        drop(claim);
        Reply::of(202, &placed)
    }))
}

/// One order door's body, parsed.
struct Placing {
    kind: OrderKind,
    ref_price: Option<Decimal>,
    live: bool,
    account: Option<String>,
    intent_id: Option<Uuid>,
    /// `intent_id` held for this place, once the door claimed it.
    claim: Option<Claim>,
}

/// An order at a class's door, routed by the kernel unless `account` names the row.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrderPlacing {
    /// `OrderKind` as its serde JSON, externally tagged, its class its instrument's and this door's: `{"Order": {…}}` or `{"Spread": {…}}`, a spread leg's `instrument` its item (`option:SPY261016P00500000`).
    pub kind: OrderKind,
    /// A handle off `link.accounts`: the row to route to; refused where it does not trade the class or its venue certainly refuses the order.
    #[serde(default)]
    pub account: Option<String>,
    /// The risk gate's price, above zero: an option's, one contract or a `Spread`, per share (a 1.00 debit costs $100 a combo); omitted, a spread's is its max loss per share, a close's its net, one contract's the price the order names (an OCO's highest), else the contract's own quote, a buy at the higher of its ask and last and a sell at its last.
    #[serde(default)]
    pub ref_price: Option<Decimal>,
    /// A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, and a repeat places nothing. Omitted, the kernel mints one.
    #[serde(default)]
    pub intent_id: Option<Uuid>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// [`OrderPlacing`]: 400 on what does not parse, in serde's own words, or a
/// kind of another class, or one `validate()` or [`tradable`] refuses.
fn placing(class: InstrumentClass, body: &[u8]) -> Result<Placing, Reply> {
    let OrderPlacing {
        kind,
        account,
        ref_price,
        intent_id,
        assent,
    } = answers::ask(body)?;
    if kind.class() != class {
        return Err(Reply::refusal_with(
            Code::WrongClass,
            format!(
                "this door places {} orders, not {}",
                class.wire(),
                kind.class().wire()
            ),
            json!({
                "expected": class.wire(),
                "got": kind.class().wire(),
            }),
        ));
    }
    if ref_price.is_some_and(|price| price <= Decimal::ZERO) {
        return Err(bad_ask("ref_price is not a price"));
    }
    let asked = Placing {
        ref_price,
        live: assent.live(),
        account,
        kind,
        intent_id: minted(intent_id)?,
        claim: None,
    };
    // A continuous future's own word before validate's: no item spells it as a contract.
    tradable(&asked.kind)?;
    asked.kind.validate().map_err(bad_ask)?;
    Ok(asked)
}

/// 400 in [`taji_brokerage::intent::untradable_reason`]'s word and reason.
/// `place_staged` refuses the same after the 202; this is the door's synchronous
/// answer.
fn tradable(kind: &OrderKind) -> Result<(), Reply> {
    match taji_brokerage::intent::untradable_reason(kind) {
        // `continuous` is the one word `untradable` answers.
        Some((_, reason)) => Err(Reply::refusal(Code::Continuous, reason)),
        None => Ok(()),
    }
}

fn plan_verb(
    model: &TradingModel,
    node: &str,
    verb: &str,
    body: &[u8],
    by: &Actor,
    spawn: &Spawn<'_>,
) -> Acted {
    // The live-intent rule on every plan verb, read before what the verb names.
    let live = |assent: &Assent| {
        let live = assent.live();
        live_ok(model, live).map(|()| live)
    };
    Some(match verb {
        "draft" => answers::ask(body).and_then(|drafting: PlanDrafting| {
            let live = live(&drafting.assent)?;
            let symbol = item(&drafting.symbol)?;
            refusal(model.draft_plan(&symbol, drafting.runner.unwrap_or(true), live))
        }),
        "open" => answers::ask(body).and_then(|opening: PlanOpening| {
            let live = live(&opening.assent)?;
            let (symbol, pairs) = opened(opening)?;
            refusal(model.open_plan(&symbol, &pairs, live))
        }),
        "arm" => answers::ask(body).and_then(|arming: Arming| {
            let live = live(&arming.assent)?;
            let symbol = item(&arming.symbol)?.key();
            let held = arming.held.unwrap_or(false);
            // An entry's plan places the staged draft: the arm names the one it was shown.
            let entry = match model.plan(&symbol).map(|p| p.plan.anchor) {
                Some(taji_brokerage::order::PlanAnchor::Order { .. }) => {
                    let staged = model.draft();
                    named(
                        arming.rev,
                        staged.as_ref().map(|draft| draft.rev),
                        "arming a staged entry names the draft's rev",
                    )?;
                    staged
                }
                _ => None,
            };
            // Dropped on every refusal below and by a refused check, so only
            // the arm that runs holds it.
            let claim = model
                .begin_arm(
                    &symbol,
                    Some(arming.plan_rev),
                    entry.as_ref().map(|d| d.rev),
                )
                .map_err(worded)?;
            model.arming_check(&symbol, held).map_err(held_worded)?;
            if let Err(err) = model.arming_feed(&symbol) {
                return Err(Reply::refusal(Code::NoFeed, err.to_string()));
            }
            let stops = model
                .plan(&symbol)
                .map(|p| p.on_stops())
                .unwrap_or_default();
            let (checking, model, by) = (model.clone(), model.clone(), by.clone());
            let arm = async move {
                let _ = model.arm_claimed(claim, entry, live, held, &by).await;
            };
            if stops.is_empty() {
                return started(spawn, arm);
            }
            Err(checked(
                spawn,
                node,
                async move { checking.past_now(&stops).await },
                arm,
            ))
        }),
        "disarm" => managed(body, &live).and_then(|symbol| {
            if model.plan(&symbol).is_none_or(|p| !p.armed) {
                return Err(Reply::refusal(
                    Code::NoPlan,
                    format!("no armed plan on {symbol} to disarm"),
                ));
            }
            let model = model.clone();
            started(spawn, async move {
                let _ = model.disarm_plan(&symbol).await;
            })
        }),
        "discard" => managed(body, &live).and_then(|symbol| match model.discard_plan(&symbol) {
            Ok(true) => Ok(200),
            Ok(false) => Err(Reply::refusal(
                Code::NoPlan,
                format!("no unarmed plan on {symbol} to discard"),
            )),
            Err(err) => Err(worded(err)),
        }),
        _ => return None,
    })
}

/// The management a `plans/{disarm,discard}` body names, `live` held to rule
/// 1 first: its item's key.
fn managed(body: &[u8], live: &impl Fn(&Assent) -> Result<bool, Reply>) -> Result<String, Reply> {
    let PlanItem { symbol, assent } = answers::ask(body)?;
    live(&assent)?;
    Ok(item(&symbol)?.key())
}

/// One management's item, on `plans/{disarm,discard}`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanItem {
    /// An item as `draft/stage` takes it (`equity:AAPL`).
    pub symbol: String,
    #[serde(flatten)]
    pub assent: Assent,
}

/// The model's own plan over an item, on `plans/draft`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanDrafting {
    /// An item as `draft/stage` takes it, echoed on the plan node.
    pub symbol: String,
    /// A stop-only pair beside the takes; absent `true`, `false` puts every share on the takes so each rides its own venue bracket.
    #[serde(default)]
    pub runner: Option<bool>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// A plan written by hand, on `plans/open`: `pairs`, or the sugar `stop`, `takes` and `runner`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanOpening {
    /// An item as `draft/stage` takes it, echoed on the plan node.
    pub symbol: String,
    /// The pairs in prices; a distance is 400 `a plan's pairs are prices`.
    #[serde(default)]
    pub pairs: Option<Vec<PairPoints>>,
    /// The sugar's stop, a price or a level on another symbol: alone one stop-only pair, with `takes` one pair per take at it.
    #[serde(default)]
    pub stop: Option<StopPoint>,
    /// The sugar's takes, prices.
    #[serde(default)]
    pub takes: Option<Vec<Decimal>>,
    /// The sugar's stop-only runner beside the takes; absent `true`.
    #[serde(default)]
    pub runner: Option<bool>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// A plan armed: that item's unarmed plan sent.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arming {
    /// An item as `draft/stage` takes it.
    pub symbol: String,
    /// The staged draft's `rev`, exactly when the plan's entry is that draft, as `draft/place`'s.
    #[serde(default)]
    pub rev: Option<Uuid>,
    /// The plan node's `rev` as the sender read it: 409 `rev` when the plan reads another or none, nothing armed.
    pub plan_rev: u64,
    /// The opt-in to the legs Taji holds itself (`trading/exits`); absent `false`, 409 `held_exits` naming them.
    #[serde(default)]
    pub held: Option<bool>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// One pair drawn onto an item's plan, on `plans/legs/create`: at least one of `take` and `stop`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PairDrawing {
    /// An item as `draft/stage` takes it.
    pub symbol: String,
    /// The take's price.
    #[serde(default)]
    pub take: Option<Decimal>,
    /// The stop: a price, or a level on another symbol as `plans/open`'s.
    #[serde(default)]
    pub stop: Option<StopPoint>,
    /// `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send.
    #[serde(default)]
    pub one_click: Option<bool>,
}

fn leg_create(
    model: &TradingModel,
    node: &str,
    verb: &str,
    body: &[u8],
    spawn: &Spawn<'_>,
) -> Acted {
    Some(match verb {
        "create" => drawn(body).and_then(|(symbol, take, stop, on)| {
            match model.create_leg(&symbol, take, stop, on) {
                Ok(None) => Ok(200),
                Ok(Some(job)) => {
                    let stops = job.on_stops();
                    let (checking, model) = (model.clone(), model.clone());
                    let reseat = async move {
                        model.reseat(job).await;
                    };
                    if stops.is_empty() {
                        return started(spawn, reseat);
                    }
                    Err(checked(
                        spawn,
                        node,
                        async move { checking.past_now(&stops).await },
                        reseat,
                    ))
                }
                Err(err) => Err(held_worded(err)),
            }
        }),
        _ => return None,
    })
}

/// 202 once `check` passes, then `work` goes on; else `check`'s refusal,
/// nothing done: 409 `no_feed` where no live price was read, `declined` in
/// the model's words otherwise.
fn checked(
    spawn: &Spawn<'_>,
    node: &str,
    check: impl Future<Output = Result<(), taji_trading::TradingError>> + Send + 'static,
    work: impl Future<Output = ()> + Send + 'static,
) -> Reply {
    let (answer, pending) = mpsc::sync_channel(1);
    let node = node.to_string();
    spawn(Box::pin(async move {
        let reply = match check.await {
            Ok(()) => Reply::of(202, &Changed::at(node)),
            Err(err @ taji_trading::TradingError::NoSource(_)) => {
                Reply::refusal(Code::NoFeed, err.to_string())
            }
            Err(err) => declined(err),
        };
        if reply.status == 202 {
            let _ = answer.send(reply);
            work.await;
        } else {
            // Before the answer, so what the work holds is let go by then.
            drop(work);
            let _ = answer.send(reply);
        }
    }));
    Reply::later(pending)
}

/// Hand the work over and answer at once: 202 is "the model has it", and the
/// outcome is the `changed` or `failed` it reports on `/ws/live`.
fn started(
    spawn: &Spawn<'_>,
    work: impl Future<Output = ()> + Send + 'static,
) -> Result<u16, Reply> {
    spawn(Box::pin(work));
    Ok(202)
}

/// The model's own refusal, in its own words.
fn refusal(answer: Result<(), taji_trading::TradingError>) -> Result<u16, Reply> {
    answer.map(|()| 200).map_err(worded)
}

/// 409 in the word a [`taji_trading::TradingError::Break`] names, else `declined`.
fn worded(err: taji_trading::TradingError) -> Reply {
    match err {
        taji_trading::TradingError::Break { word, detail } => Reply::refusal(word.into(), detail),
        err => declined(err),
    }
}

/// [`worded`], and 409 `held_exits` for legs only Taji would hold: their
/// labels as `legs`, and as `remedy` what a program sends to accept them.
fn held_worded(err: taji_trading::TradingError) -> Reply {
    match err {
        taji_trading::TradingError::HeldExits {
            legs,
            detail,
            remedy,
        } => Reply::refusal_with(
            Code::HeldExits,
            detail,
            json!({ "legs": legs, "remedy": remedy }),
        ),
        err => worded(err),
    }
}

/// A draft staged: `{symbol, spot, side}` and an entry `price` beside the
/// draft's own fields. With `legs` neither `price` nor `side` is read.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftStaging {
    /// An item (`equity:RKLB`; bare text 400 naming `equity:<it>`), which the draft node's `symbol` echoes.
    pub symbol: String,
    /// The last trade the sender read: a market entry's anchor.
    pub spot: Decimal,
    /// The id of the chart drawing the draft came from, carried on the draft node until the next stage.
    #[serde(default)]
    pub object: Option<String>,
    /// A working order's `intent_id` that `place` cancels first (the node's `replaces`).
    #[serde(default)]
    pub replaces: Option<Uuid>,
    /// The agent's: a kept comparison's id (`instruments/compare`'s `cmp-<n>`), which the ticket's `actor.instruments` serves.
    #[serde(default)]
    pub compare: Option<String>,
    /// The agent's reason for staging this, plain text up to 500 characters, which the ticket serves as its `actor`'s.
    #[serde(default)]
    pub rationale: Option<String>,
    #[serde(flatten)]
    pub terms: DraftTerms,
    #[serde(flatten)]
    pub assent: Assent,
}

/// The staged draft's fields written onto it, naming the `rev` the editor read.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftEdit {
    /// The draft's `rev` as the editor read it (the ticket's or the draft node's, or its own last `stage` or `edit` answer's): 409 `stale_draft` once another seat replaced it, nothing edited.
    pub rev: Uuid,
    /// The agent's, as `stage`'s; absent keeps it. An edit of a draft the user staged keeps none.
    #[serde(default)]
    pub rationale: Option<String>,
    #[serde(flatten)]
    pub terms: DraftTerms,
    #[serde(flatten)]
    pub assent: Assent,
}

/// `draft`'s terms, a member `null` left out.
fn stated<'de, D: serde::Deserializer<'de>>(draft: D) -> Result<Option<DraftStaging>, D::Error> {
    let mut draft = <Option<Value> as serde::Deserialize>::deserialize(draft)?;
    if let Some(Value::Object(terms)) = &mut draft {
        terms.retain(|_, term| !term.is_null());
    }
    (draft.map(serde_json::from_value).transpose()).map_err(serde::de::Error::custom)
}

/// An order placed: the staged draft, as its sender was shown it, or one the body states. Exactly one of `rev` and `draft`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftPlacing {
    /// The staged draft's `rev` as the sender was shown it (the ticket's, or a `stage`/`edit` answer's).
    #[serde(default)]
    pub rev: Option<Uuid>,
    /// The order's own terms in place of `rev`, as `draft/stage` takes them: the ticket is neither read nor written. It says all of itself, a member `null` being left out: `spot`, `order_type` (a `stop_limit`'s `limit`; a spread's `net` and each leg's `effect`), one size of `qty`, `sizes`, `risk_budget` and `notional`, each exit as a price, and no term its order goes out without; a `tif` left out is the class's default, a `session` regular hours whatever the clock says. `intent_id` is required beside it.
    #[serde(default, deserialize_with = "stated")]
    pub draft: Option<DraftStaging>,
    /// The sender's Unix millisecond past which the act is not sent: reaching the kernel later, 409 `expired`, `expired at <hh:mm:ss>, arrived <n> s late; nothing was sent`. Judged as it arrives, so an act held for approval is sent when approved, however late.
    #[serde(default)]
    pub expires_ms: Option<i64>,
    /// A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, unless its draft is a working order's reprice, and a repeat places nothing. Omitted, the kernel mints one.
    #[serde(default)]
    pub intent_id: Option<Uuid>,
    /// The opt-in to the legs Taji holds itself (`trading/exits`): the draft's `exits`, or pairs its row would not seat on the entry; absent `false`, 409 `held_exits` naming them, as `plans/arm`'s.
    #[serde(default)]
    pub held: Option<bool>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// What `positions/<symbol>/{close,reverse}`'s sender says of the act.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PositionAct {
    /// The sender's Unix millisecond past which the act is not sent: reaching the kernel later, 409 `expired`, `expired at <hh:mm:ss>, arrived <n> s late; nothing was sent`; passing while the act waits on an order already going out, before it has cancelled or sent one, 409 `expired`, `expired at <hh:mm:ss>, waiting on what was out on <symbol>; nothing was sent`. An act held for approval is judged as it arrives alone, so it is sent when approved, however late.
    #[serde(default)]
    pub expires_ms: Option<i64>,
    /// The signed net the sender was shown (`100` long 100, `-1` short 1): 409 `moved`, `<symbol> on <acct> is now <net>, not <expect> as shown; nothing was sent`, when the position's is not it as the act is sent (after any approval), nothing withdrawn. The agent's act parked for approval with none is parked with the net as it reads then.
    #[serde(default)]
    pub expect: Option<Decimal>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// A draft's own fields: a member absent keeps it, `null` clears it, a value
/// sets it, but where a member says otherwise.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftTerms {
    /// The entry price, on the instrument's tick; `null` is 400 `price is a price`. An `edit` of it carries every pair by the entry's delta.
    #[serde(default)]
    pub price: Said<Decimal>,
    /// A `stop_limit`'s limit price, on the instrument's tick; unstated or `null` it rests at the stop. An `edit` of `price` carries it by the entry's delta.
    #[serde(default)]
    pub limit: Said<Decimal>,
    /// The entry's shape, overruling the quadrant; `null` infers it.
    #[serde(default)]
    pub order_type: Option<OrderType>,
    /// A `trailing_stop`'s trail.
    #[serde(default)]
    pub trail: Option<DraftTrail>,
    /// Shares, contracts, or a spread's combos (default 1), contracts and combos whole; above zero.
    #[serde(default)]
    pub qty: Said<Decimal>,
    /// Sizes floor(budget ÷ the mean per-share distance to the stops).
    #[serde(default)]
    pub risk_budget: Said<Decimal>,
    /// The budget as a percent of the row's equity, to the cent toward zero; `null` is none.
    #[serde(default)]
    pub risk_pct: Option<Decimal>,
    /// A crypto pair's size in dollars, floor(notional ÷ price) to the pair's step.
    #[serde(default)]
    pub notional: Said<Decimal>,
    /// `qty` as this percent of the row's buying power for the class at the anchor, floored to the lot; `null` is none.
    #[serde(default)]
    pub funds_pct: Option<Decimal>,
    /// The exit pairs, the quantity split evenly over them, the remainder on the first; beside `stop` or `takes` 400 `pairs or stop and takes`.
    #[serde(default)]
    pub pairs: Said<Vec<PairPoints>>,
    /// Sugar in prices: one pair per take at this stop plus a stop-only runner unless `runner: false`, alone one stop-only pair, `null` none.
    #[serde(default)]
    pub stop: Said<StopPoint>,
    /// The sugar's takes, prices; without `stop` 400 `takes need a stop`.
    #[serde(default)]
    pub takes: Said<Vec<Decimal>>,
    /// The sugar's stop-only runner beside the takes; absent or `null` `true`.
    #[serde(default)]
    pub runner: Option<bool>,
    /// `DAY`, `GTC`, `IOC` or `FOK`.
    #[serde(default)]
    pub tif: Said<TifChip>,
    /// `null` returns it to the default: the clock's for a limit, regular otherwise.
    #[serde(default)]
    pub session: Said<DraftSession>,
    /// A reprice walk on a limit without pairs or `replaces`, as `orders/<class>/place` takes it.
    #[serde(default)]
    pub chase: Said<taji_brokerage::intent::Chase>,
    /// 1 to 4 legs, `kind.Spread.legs`' own spelling, options on `symbol`: the draft one spread at `net`; `null` is 400.
    #[serde(default)]
    pub legs: Said<Vec<taji_brokerage::intent::Leg>>,
    /// A spread's contracts per leg, one whole count ≥ 1 each: the legs' ratios their quotient by the greatest common divisor and `qty` that divisor; `null` is none.
    #[serde(default)]
    pub sizes: Option<Vec<u32>>,
    /// A spread's net price; `null` sets it at the legs' mid once quoted.
    #[serde(default)]
    pub net: Said<NetPrice>,
    /// A spread's net-priced exits, positive amounts in the net's word, Taji supervising them from the entry's first fill.
    #[serde(default)]
    pub exits: Said<Vec<PairPoints>>,
    /// On `stage` the draft's side, which `legs` makes a spread's; on `edit` a flip, the pairs mirrored about the price unless `pairs` restates them.
    #[serde(default)]
    pub side: Option<SideWord>,
    /// The side of the live quote a limit's price (a spread's net) follows until the place: `"bid"`, `"mid"` or `"ask"` sets it, `null` clears it, absent keeps it (a stage: none). A body stating `price` or `net` as a value without `track` clears it; `order_type` other than `limit` clears it, and beside one (or on a stage not inferring a limit) `track` is 400 `bad_ask` `track is a limit's or a spread's`.
    #[serde(default)]
    pub track: Said<taji_trading::Track>,
}

/// `buy` or `sell`, in whatever case the client typed it.
#[derive(Clone, Copy)]
pub struct SideWord(pub Side);

impl<'de> serde::Deserialize<'de> for SideWord {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match String::deserialize(d)?.to_ascii_lowercase().as_str() {
            "buy" => Ok(Self(Side::Buy)),
            "sell" => Ok(Self(Side::Sell)),
            _ => Err(serde::de::Error::custom("side is buy or sell")),
        }
    }
}

impl schemars::JsonSchema for SideWord {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "SideWord".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "`buy` or `sell`, in any case.",
            "type": "string",
            "pattern": "^([bB][uU][yY]|[sS][eE][lL][lL])$",
        })
    }
}

/// A draft's session, the three the ticket's chips show.
#[derive(Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
pub enum DraftSession {
    #[serde(rename = "regular")]
    Regular,
    #[serde(rename = "extended")]
    Extended,
    #[serde(rename = "24h")]
    H24,
}

impl From<DraftSession> for taji_brokerage::EquitySession {
    fn from(session: DraftSession) -> Self {
        match session {
            DraftSession::Regular => Self::Regular,
            DraftSession::Extended => Self::Extended,
            DraftSession::H24 => Self::H24,
        }
    }
}

/// The entry's shape a draft states, overruling the quadrant.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OrderType {
    Limit,
    Stop,
    StopLimit,
    Market,
    /// With `trail`.
    TrailingStop,
    Moo,
    Moc,
    Loo,
    Loc,
}

impl OrderType {
    /// The word a draft's entry shape reads as.
    #[must_use]
    pub fn of(exec: Exec) -> Self {
        match exec {
            Exec::Lmt => Self::Limit,
            Exec::Stp => Self::Stop,
            Exec::StpLmt => Self::StopLimit,
            Exec::Mkt => Self::Market,
            Exec::Trail(_) => Self::TrailingStop,
            Exec::Moo => Self::Moo,
            Exec::Moc => Self::Moc,
            Exec::Loo => Self::Loo,
            Exec::Loc => Self::Loc,
        }
    }
}

/// A trailing stop's trail: exactly one of the two, above zero.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftTrail {
    /// In price.
    #[serde(default)]
    pub amount: Option<Decimal>,
    /// In percent of the price.
    #[serde(default)]
    pub percent: Option<Decimal>,
}

/// One exit pair: a take (none: the stop-only runner) and a stop.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PairPoints {
    #[serde(default)]
    pub take: Option<ExitPoint>,
    pub stop: StopPoint,
}

/// A take or a stop: a price, or a distance off the anchor.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(untagged, expecting = "a take or a stop is a price or {unit, value}")]
pub enum ExitPoint {
    Price(Decimal),
    Distance(ExitDistance),
}

/// A distance off the anchor: whole ticks of the symbol's own increment, a
/// take's the nearest, a stop's floored.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExitDistance {
    /// `ticks`, `pct` of the anchor, `usd` over the pair's own share of the size, or `balance_pct` of equity.
    pub unit: ExitUnit,
    /// How far, counted in `unit`.
    pub value: Decimal,
}

/// A stop: a price, a distance off the anchor, or a level on another symbol.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(
    untagged,
    expecting = "a stop is a price, {unit, value} or {on, le or ge, judge?}"
)]
pub enum StopPoint {
    At(ExitPoint),
    On(OnLevel),
}

/// A stop judged on another symbol's stream, in its points, held by Taji alone.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OnLevel {
    /// The item judged (`index:SPX`).
    pub on: String,
    /// The stop at or under this price; exactly one of `le` and `ge`, above zero.
    #[serde(default)]
    pub le: Option<Decimal>,
    /// The stop at or over this price.
    #[serde(default)]
    pub ge: Option<Decimal>,
    /// What is judged: `tick` (absent) or a quote's side.
    #[serde(default)]
    pub judge: Option<Judge>,
}

impl ExitPoint {
    fn at(self) -> ExitAt {
        match self {
            Self::Price(price) => ExitAt::Price(price),
            Self::Distance(ExitDistance { unit, value }) => ExitAt::By(unit, value),
        }
    }
}

impl StopPoint {
    /// The stop as a price and the stream it is judged on; `None` for a distance.
    fn priced(self) -> Result<Option<(Decimal, Option<On>)>, Reply> {
        Ok(match self {
            Self::At(ExitPoint::Price(price)) => Some((price, None)),
            Self::At(ExitPoint::Distance(_)) => None,
            Self::On(level) => {
                let (on, level) = level.on()?;
                Some((level, Some(on)))
            }
        })
    }
}

impl OnLevel {
    fn on(self) -> Result<(On, Decimal), Reply> {
        let symbol = taji_brokerage::parse_item(&self.on)
            .map_err(|_| bad_ask("on is an item, as index:SPX"))?;
        let (predicate, level) = match (self.le, self.ge) {
            (Some(le), None) => (Predicate::Le, Some(le)),
            (None, Some(ge)) => (Predicate::Ge, Some(ge)),
            _ => (Predicate::Le, None),
        };
        let level = level
            .filter(|level| *level > Decimal::ZERO)
            .ok_or_else(|| bad_ask("le or ge: one price"))?;
        Ok((
            On {
                symbol,
                judge: self.judge.unwrap_or(Judge::Tick),
                predicate,
            },
            level,
        ))
    }
}

/// The draft the body names, seated through the model's own door. `stage`
/// emits `changed("draft")` itself; the wire adds no event of its own. A
/// spread's draft stating no `net` is seated at the legs' mid once it is
/// quoted.
fn stage(model: &TradingModel, body: &[u8], by: &Actor, spawn: &Spawn<'_>) -> Result<Reply, Reply> {
    let (mut draft, stated) = shaped(model, answers::ask(body)?, by)?;
    if !draft.legs.is_empty() && draft.net.is_none() {
        let model = model.clone();
        return Ok(awaited(spawn, async move {
            match model.net_mid(&draft.legs).await {
                Ok(net) => {
                    draft.net = Some(net);
                    seated_reply(&model, model.stage(draft))
                }
                Err(err) => declined(err),
            }
        }));
    }
    Ok(seated_reply(
        model,
        match stated {
            true => model.stage_shaped(draft),
            false => model.stage(draft),
        },
    ))
}

/// The draft a stage's terms ask, neither fitted nor seated, and whether they
/// state its shape.
fn shaped(model: &TradingModel, staging: DraftStaging, by: &Actor) -> Result<(Draft, bool), Reply> {
    let DraftStaging {
        symbol,
        spot,
        object,
        replaces,
        compare: _,
        rationale,
        terms,
        assent,
    } = staging;
    let rationale = agents_reason(rationale, by)?;
    let item = item(&symbol)?;
    taji_brokerage::intent::capped("spot", spot, taji_brokerage::intent::MAX_PRICE)
        .map_err(bad_ask)?;
    let spread = !terms.legs.is_absent();
    let price = match terms.price.value() {
        Some(price) => *price,
        None if spread => Decimal::ZERO,
        None => {
            return Err(bad_ask(
                "price is missing: send a limit or stop order's own price, or the last price (`spot`) for a market order",
            ));
        }
    };
    let side = match terms.side {
        _ if spread => Side::Buy,
        Some(SideWord(side)) => side,
        None => return Err(bad_ask("side is buy or sell")),
    };
    let mut draft = Draft::human(item.clone(), price, spot, side);
    draft.actor = by.clone();
    draft.live = assent.live();
    draft.object = object;
    if let Some(id) = replaces {
        model.replacing(&mut draft, id);
    }
    // The side is stated above; `side` in the patch is an edit's flip.
    let patch = DraftPatch {
        side: None,
        rationale,
        ..draft_patch(terms, assent.live)?
    };
    draft.apply(&patch, &model.funds(&item)).map_err(seated)?;
    // A stated stop is judged against the quote before it seats, so a click
    // through the market stages nothing; `place` judges every stop again.
    if matches!(patch.exec, Some(Exec::Stp | Exec::StpLmt)) {
        (model.stop_through(&draft.order(model.account()).kind)).map_err(worded)?;
    }
    Ok((draft, patch.exec.is_some()))
}

/// A draft verb's `rationale`: the agent's alone, at most 500 characters.
fn agents_reason(said: Option<String>, by: &Actor) -> Result<Option<String>, Reply> {
    if let Some(said) = &said {
        if matches!(by, Actor::Human) {
            return Err(bad_ask("rationale is the agent's"));
        }
        if said.chars().count() > 500 {
            return Err(bad_ask("rationale is at most 500 characters"));
        }
    }
    Ok(said)
}

/// A seat's answer: 200 the draft's node and the `rev` it was seated under.
fn seated_reply(model: &TradingModel, seat: Result<Uuid, taji_trading::Refusal>) -> Reply {
    match seat {
        Ok(rev) => Reply::of(
            200,
            &DraftSeated {
                changed: Changed::at(format!("trading/{}/draft", model.account())),
                rev,
            },
        ),
        Err(refusal) => seated(refusal),
    }
}

/// A seat's refusal: 400 `bad_ask` in the model's own words; 409 `nothing_staged` with no
/// draft to edit, the live-intent rule, and a `replaces` naming no replaceable order, held state of the
/// ACCOUNT rather than a fault in the draft; 409 `stale_draft` for an edit naming a rev another
/// seat replaced; 409 `draft_occupied` for an agent's act on a draft the user or their pane
/// staged; 409 `extended_bracket` for pairs over an asked extended or `24h` session, the
/// controls' disabled reason.
fn seated(refusal: taji_trading::Refusal) -> Reply {
    match &refusal {
        taji_trading::Refusal::Live(word, detail) => Reply::refusal((*word).into(), detail),
        taji_trading::Refusal::NotWorking(detail) => Reply::refusal(Code::NotWorking, detail),
        taji_trading::Refusal::NoTick(_) => bad_ask(refusal),
        taji_trading::Refusal::NoDraft => Reply::refusal(Code::NothingStaged, refusal),
        taji_trading::Refusal::Stale => stale_draft(),
        taji_trading::Refusal::Occupied => Reply::refusal(Code::DraftOccupied, refusal),
        taji_trading::Refusal::ExtendedBracket => Reply::refusal(Code::ExtendedBracket, refusal),
        _ => bad_ask(refusal),
    }
}

/// The shape a draft STATES, overruling the quadrant, or `None` to infer it.
fn order_type(
    order_type: Option<OrderType>,
    trail: Option<DraftTrail>,
) -> Result<Option<Exec>, Reply> {
    let Some(word) = order_type else {
        return Ok(None);
    };
    Ok(Some(match word {
        OrderType::Limit => Exec::Lmt,
        OrderType::Stop => Exec::Stp,
        OrderType::StopLimit => Exec::StpLmt,
        OrderType::Market => Exec::Mkt,
        OrderType::Moo => Exec::Moo,
        OrderType::Moc => Exec::Moc,
        OrderType::Loo => Exec::Loo,
        OrderType::Loc => Exec::Loc,
        OrderType::TrailingStop => {
            let positive = |v: Option<Decimal>| v.filter(|d| *d > Decimal::ZERO);
            let (amount, percent) = trail.map_or((None, None), |t| (t.amount, t.percent));
            Exec::Trail(match (positive(amount), positive(percent)) {
                (Some(amount), None) => Trail::Amount(amount),
                (None, Some(percent)) => Trail::Percent(percent),
                _ => return Err(bad_ask("trailing_stop takes trail")),
            })
        }
    }))
}

/// A draft's pairs as a body states them: `pairs`, or the sugar `{stop,
/// takes?, runner?}` in prices — one pair per take at that stop plus a
/// stop-only pair unless `runner: false`, `stop` alone one stop-only pair,
/// `stop: null` none. Both forms in one body is 400.
fn draft_pairs(
    pairs: Said<Vec<PairPoints>>,
    stop: Said<StopPoint>,
    takes: Said<Vec<Decimal>>,
    runner: Option<bool>,
) -> Result<Field<Vec<PairAsk>>, Reply> {
    let sugar = !stop.is_absent() || !takes.is_absent();
    let takes = match takes {
        Said::Is(takes) => Some(takes),
        _ => None,
    };
    match pairs {
        Said::Is(_) | Said::Null if sugar => Err(bad_ask("pairs or stop and takes")),
        Said::Null => Ok(Field::Clear),
        Said::Is(pairs) => Ok(Field::Set(pair_asks(pairs)?)),
        Said::Absent => match (stop, takes) {
            (Said::Absent, None) => Ok(Field::Keep),
            (Said::Absent, Some(_)) => Err(bad_ask("takes need a stop")),
            (Said::Null, _) => Ok(Field::Clear),
            (Said::Is(stop), takes) => {
                let takes = takes.unwrap_or_default();
                let pairs = sugar_pairs(stop, &takes, runner.unwrap_or(true))?;
                Ok(Field::Set(pairs.into_iter().map(PairAsk::from).collect()))
            }
        },
    }
}

/// Each pair as the model asks it, a stop on another symbol's stream an
/// [`OnLevel`]'s.
fn pair_asks(pairs: Vec<PairPoints>) -> Result<Vec<PairAsk>, Reply> {
    pairs
        .into_iter()
        .map(|pair| {
            let (stop, on) = match pair.stop {
                StopPoint::On(level) => {
                    let (on, stop) = level.on()?;
                    (ExitAt::Price(stop), Some(on))
                }
                StopPoint::At(point) => (point.at(), None),
            };
            Ok(PairAsk {
                take: pair.take.map(ExitPoint::at),
                stop,
                on,
            })
        })
        .collect()
}

/// The sugar `{stop, takes?, runner?}`'s pairs: one per take at `stop`, plus a
/// stop-only pair when there are none or `runner`; an [`OnLevel`] stop on each.
fn sugar_pairs(stop: StopPoint, takes: &[Decimal], runner: bool) -> Result<Vec<ExitPair>, Reply> {
    let (stop, on) = stop
        .priced()?
        .ok_or_else(|| bad_ask("stop is not a price"))?;
    Ok(ladder(stop, takes, takes.is_empty() || runner)
        .into_iter()
        .map(|pair| ExitPair {
            on: on.clone(),
            ..pair
        })
        .collect())
}

/// Pairs in prices, else 400 `words`.
fn exit_pairs(pairs: Vec<PairPoints>, words: &'static str) -> Result<Vec<ExitPair>, Reply> {
    pairs
        .into_iter()
        .map(|pair| {
            let take = match pair.take {
                None => None,
                Some(ExitPoint::Price(take)) => Some(take),
                Some(ExitPoint::Distance(_)) => return Err(bad_ask(words)),
            };
            let (stop, on) = pair.stop.priced()?.ok_or_else(|| bad_ask(words))?;
            Ok(ExitPair { take, stop, on })
        })
        .collect()
}

/// The staged draft's fields, written through the model's own door while it is
/// still the `rev` the body names: it re-seats the draft, so the size
/// re-derives and `changed("draft")` fires there. New
/// `legs` without a `net`, or `net: null`, re-mid the net once it is quoted.
fn edit(model: &TradingModel, body: &[u8], by: &Actor, spawn: &Spawn<'_>) -> Result<Reply, Reply> {
    let DraftEdit {
        rev,
        rationale,
        terms,
        assent,
    } = answers::ask(body)?;
    let mut patch = draft_patch(terms, assent.live)?;
    patch.rationale = agents_reason(rationale, by)?;
    // A pane's edit makes the draft the pane's; anyone's flip, the flipper's.
    if patch.side.is_some() || matches!(by, Actor::Pane(_)) {
        patch.actor = Some(by.clone());
    }
    let legs = match (&patch.legs, &patch.net) {
        (Field::Set(legs), Field::Keep | Field::Clear) => legs.clone(),
        (_, Field::Clear) => model.draft().map(|draft| draft.legs).unwrap_or_default(),
        _ => Vec::new(),
    };
    // New sizes are new legs: their ratios move the mid.
    let legs = match (&patch.sizes, &patch.net) {
        (Some(sizes), Field::Keep | Field::Clear) => {
            let legs = match &patch.legs {
                Field::Set(legs) => legs.clone(),
                _ => model.draft().map(|draft| draft.legs).unwrap_or_default(),
            };
            taji_trading::spread_sizes(&legs, sizes).map_err(bad_ask)?.0
        }
        _ => legs,
    };
    if legs.is_empty() {
        return Ok(seated_reply(model, model.edit_draft(rev, &patch)));
    }
    let model = model.clone();
    Ok(awaited(spawn, async move {
        match model.net_mid(&legs).await {
            Ok(net) => {
                patch.net = Field::Set(net);
                seated_reply(&model, model.edit_draft(rev, &patch))
            }
            Err(err) => declined(err),
        }
    }))
}

/// The fields a draft carries, as a body states them: a key absent keeps
/// what is there, `null` clears it, a value sets it. `price` is the one that
/// cannot be cleared — a draft with no entry price is not a draft.
fn draft_patch(terms: DraftTerms, live: Option<bool>) -> Result<DraftPatch, Reply> {
    let DraftTerms {
        price,
        limit,
        order_type: shape,
        trail,
        qty,
        risk_budget,
        risk_pct,
        notional,
        funds_pct,
        pairs,
        stop,
        takes,
        runner,
        tif,
        session,
        chase,
        legs,
        sizes,
        net,
        exits,
        side,
        track,
    } = terms;
    if risk_budget.value().is_some() && risk_pct.is_some() {
        return Err(bad_ask("risk_budget or risk_pct"));
    }
    if funds_pct.is_some()
        && (qty.value().is_some()
            || notional.value().is_some()
            || risk_budget.value().is_some()
            || risk_pct.is_some())
    {
        return Err(bad_ask("funds_pct or a size"));
    }
    if sizes.is_some() && qty.value().is_some() {
        return Err(bad_ask("sizes or qty"));
    }
    Ok(DraftPatch {
        side: side.map(|SideWord(side)| side),
        risk_pct,
        funds_pct,
        sizes,
        actor: None,
        price: match price {
            Said::Null => return Err(bad_ask("price is a price")),
            price => field(price),
        },
        limit: field(limit),
        exec: order_type(shape, trail)?,
        // Refused at the door: a staged zero would size at the clip, and the
        // gate refuses a non-positive one only after the place's 202.
        qty: match field(qty) {
            Field::Set(qty) if qty <= Decimal::ZERO => return Err(bad_ask("qty is above zero")),
            qty => qty,
        },
        risk_budget: field(risk_budget),
        notional: field(notional),
        pairs: draft_pairs(pairs, stop, takes, runner)?,
        exits: match exits {
            Said::Absent => Field::Keep,
            Said::Null => Field::Clear,
            Said::Is(exits) => Field::Set(exit_pairs(exits, "exits is [{take?, stop}]")?),
        },
        live,
        track: field(track),
        tif: field(tif),
        session: field(session),
        chase: field(chase),
        legs: match legs {
            Said::Absent => Field::Keep,
            Said::Is(legs) if (1..=4).contains(&legs.len()) => Field::Set(legs),
            _ => return Err(bad_ask("legs is 1 to 4 {instrument, side, ratio, effect?}")),
        },
        net: field(net),
        rationale: None,
    })
}

/// A body member's three states as a patch writes them.
fn field<T, U: From<T>>(said: Said<T>) -> Field<U> {
    match said {
        Said::Absent => Field::Keep,
        Said::Null => Field::Clear,
        Said::Is(value) => Field::Set(value.into()),
    }
}

/// A Desk's new name.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeskName {
    /// The Desk's name; blank is 400.
    pub name: String,
}

/// The Desk a verb acted on.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DeskRef {
    /// The Desk's id.
    pub desk: String,
}

/// A chart step undone or redone.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct UndoStep {
    /// The node it changed: `desk/<id>/chart`.
    pub node: String,
    /// The change in words; `null` when there was nothing to step.
    pub act: Option<taji_chart_objects::UndoAct>,
}

/// A Desk founded, or planned.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DeskFounded {
    /// The new Desk's id; `null` for `dry`.
    pub desk: Option<String>,
    /// Its directory; `null` for `dry` and where the kernel holds no state
    /// directory.
    pub path: Option<String>,
    /// The recipe as built, or as `dry` would build it, canonical; `null`
    /// for a plain `desks/new`.
    pub recipe: Option<crate::recipe::Recipe>,
    /// The requirements sheet, one item per pane, binding, tool, alert,
    /// added column, custom and saved playbook; empty for a plain one.
    pub items: Vec<crate::recipe::Item>,
    /// The sheet as the agent quotes it; `null` for a plain one.
    pub text: Option<String>,
}

/// A file written under a Desk.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DeskWritten {
    /// The Desk's id.
    pub desk: String,
    /// The file, as sent.
    pub file: String,
    /// Its size.
    pub bytes: usize,
}

/// A Desk's name, trimmed. Blank is a rename to nothing, which is refused.
fn rename(body: &[u8]) -> Result<String, Reply> {
    let DeskName { name } = answers::ask(body)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(bad_ask("type a name for the desk"));
    }
    Ok(name.to_string())
}

/// A new Desk, named, its instructions `DESK.md` from the start: the
/// Trading layout on the active chart, else built from a `recipe` or a
/// playbook's `## Desk`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Founding {
    /// The Desk's name; blank is 400.
    pub name: String,
    /// `DESK.md`'s text, at most 64 KiB; none writes no file.
    #[serde(default)]
    pub instructions: Option<String>,
    /// The desk to build.
    #[serde(default)]
    pub recipe: Option<crate::recipe::Recipe>,
    /// A playbook whose `## Desk` to build.
    #[serde(default)]
    pub playbook: Option<FoundingPlaybook>,
    /// Plan the `recipe` or `playbook` and build nothing.
    #[serde(default)]
    pub dry: bool,
}

/// `desks/new`'s playbook.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FoundingPlaybook {
    /// The playbook's id: the Desk `desk`'s saved one, else a shipped one.
    pub id: String,
    /// The Desk whose saved playbooks are looked in first.
    #[serde(default)]
    pub desk: Option<String>,
    /// Each param by name; the rest take their defaults.
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

/// What `desks/new` builds.
#[derive(Debug, Clone, PartialEq)]
pub enum Founded {
    /// The Trading layout on the active chart.
    Plain,
    Recipe(Box<crate::recipe::Recipe>),
    /// A playbook's `## Desk`, from `desk`'s saved playbooks first.
    Playbook {
        id: String,
        desk: Option<DeskId>,
        params: BTreeMap<String, Value>,
    },
}

fn founding(body: &[u8]) -> Result<AppVerb, Reply> {
    let Founding {
        name,
        instructions,
        recipe,
        playbook,
        dry,
    } = answers::ask(body)?;
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(bad_ask("type a name for the desk"));
    }
    if instructions
        .as_ref()
        .is_some_and(|text| text.len() > desks_dir::MAX_INSTRUCTIONS)
    {
        return Err(written(&WriteError::TooLong));
    }
    let founded = match (recipe, playbook) {
        (Some(_), Some(_)) => return Err(bad_ask("a recipe or a playbook, not both")),
        (None, None) if dry => return Err(bad_ask("dry plans a recipe or a playbook")),
        (None, None) => Founded::Plain,
        (Some(recipe), None) => Founded::Recipe(Box::new(recipe)),
        (None, Some(FoundingPlaybook { id, desk, params })) => Founded::Playbook {
            id,
            desk: desk
                .map(|desk| Uuid::parse_str(&desk).map(DeskId))
                .transpose()
                .map_err(|_| bad_ask("playbook.desk is a Desk's id"))?,
            params,
        },
    };
    Ok(AppVerb::NewDesk {
        name,
        instructions,
        founded,
        dry,
    })
}

/// The Desks in the order the window set.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeskOrdering {
    /// Every Desk's id once, in the new order; else 400 and nothing moves.
    pub ids: Vec<String>,
}

fn desk_ordering(body: &[u8]) -> Result<AppVerb, Reply> {
    let DeskOrdering { ids } = answers::ask(body)?;
    let ids = ids
        .iter()
        .map(|id| Uuid::parse_str(id).map(DeskId))
        .collect::<Result<_, _>>()
        .map_err(|_| bad_ask("ids must name each desk once"))?;
    Ok(AppVerb::DeskOrder { ids })
}

/// A file written under a Desk's directory.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeskFile {
    /// `DESK.md` (64 KiB at most), `documents/<name>` (256 KiB; one plain name on every OS: not `.`/`..`, no `/`, `\` or `:`, no trailing `.` or space, no device name such as `CON` or `NUL`, 251 bytes at most).
    pub file: String,
    /// The file's whole UTF-8 text.
    pub body: String,
}

/// A refused [`desks_dir::write_file`] as the wire answers it.
#[must_use]
pub fn written(e: &WriteError) -> Reply {
    match e {
        WriteError::Name | WriteError::TooLong => bad_ask(e),
        WriteError::Io(_) => Reply::refusal(Code::Io, e),
    }
}

/// The node a `write` changed, under `desk/<id>`.
#[must_use]
pub fn written_node(file: &str) -> &'static str {
    if file == desks_dir::INSTRUCTIONS {
        "instructions"
    } else {
        "documents"
    }
}

/// A note written on a Desk, persisting across a relaunch.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeskNote {
    /// The note's text; blank is 400.
    pub text: String,
    /// Who wrote it, named on the `local` token alone (a seat runner's `seat:<name>`); absent or blank is `wire`. Another token's note is its own, `agent` on the `agent` token and `user` on the window's, and naming another author is 400.
    #[serde(default)]
    pub author: Option<String>,
}

/// The note's author and text: the token's own author, which the `local` token
/// alone names (absent, `wire`); a blank note is nothing to remember.
fn noted(body: &[u8], scope: Scope) -> Result<(String, String), Reply> {
    let DeskNote { text, author } = answers::ask(body)?;
    let text = text.trim();
    if text.is_empty() {
        return Err(bad_ask("text is missing or malformed"));
    }
    let named = author
        .as_deref()
        .map(str::trim)
        .filter(|author| !author.is_empty());
    let author = match scope {
        Scope::Local => named.unwrap_or("wire"),
        Scope::Agent => "agent",
        Scope::Page | Scope::Sheet => "user",
    };
    if named.is_some_and(|named| named != author) {
        return Err(bad_ask(format!(
            "author: a note on the {scope} token is `{author}`'s"
        )));
    }
    Ok((author.to_string(), text.to_string()))
}

/// Where the app's state is recorded.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recording {
    /// An absolute path, created if it is not there: the recording goes in it. The client is not in the app's working directory, so a relative path would land somewhere neither named.
    pub dir: String,
}

/// The recording `ui/snapshot` wrote.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Recorded {
    /// The directory it went in.
    pub dir: String,
    /// What it wrote there, relative to `dir`.
    pub files: Vec<String>,
}

fn recording(body: &[u8]) -> Result<std::path::PathBuf, Reply> {
    let Recording { dir } = answers::ask(body)?;
    let dir = std::path::PathBuf::from(dir);
    if !dir.is_absolute() {
        return Err(bad_ask("dir is an absolute path"));
    }
    Ok(dir)
}

/// A closed window, by its `/ws/live` hello's client id.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Departure {
    /// The `client` of the socket's hello: that window's indicator preview leases end and their bindings revert.
    pub client: String,
}

/// A closed window's leases ended.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Departed {
    /// The indicator bindings reverted off the window's previews.
    pub reverted: usize,
}

/// The body of `ui/quit`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuitAsk {
    /// Stop what `GET /read/busy` reads `held` too; absent `false`, 409
    /// `holds_exits` while anything is. The `agent` token's is 403 `scope`.
    #[serde(default)]
    pub stop_exits: Option<bool>,
}

fn quitting(body: &[u8], scope: Scope) -> Result<AppVerb, Reply> {
    let stop_exits = answers::ask::<QuitAsk>(body)?.stop_exits == Some(true);
    if stop_exits && scope == Scope::Agent {
        return Err(Reply::refusal(
            Code::Scope,
            "`stop_exits` is the person's: quitting stops the exits Taji holds",
        ));
    }
    Ok(AppVerb::Quit { stop_exits })
}

/// What `ui/quit` answers before the process ends.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct Quitting {
    /// Always `true`.
    pub quit: bool,
}

fn gone(body: &[u8]) -> Result<AppVerb, Reply> {
    let Departure { client } = answers::ask(body)?;
    Ok(AppVerb::Gone { client })
}

/// The zone the window shows times in.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisplayZone {
    /// An IANA zone name.
    pub display_tz: String,
}

/// The zone now set.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct DisplayZoneSet {
    /// An IANA zone name.
    pub display_tz: String,
}

fn zone(body: &[u8]) -> Result<jiff::tz::TimeZone, Reply> {
    let DisplayZone { display_tz } = answers::ask(body)?;
    jiff::tz::TimeZone::get(&display_tz).map_err(|_| bad_ask("display_tz is an IANA name"))
}

/// Where the window's crosshair rests. The window posts it once the crosshair
/// rests 250 ms and on every selection change; it replaces the node whole.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    /// The Desk's id.
    pub desk: String,
    /// The pane's id.
    pub pane: u32,
    /// UTC seconds; `null` off the chart.
    #[serde(default)]
    pub time: Option<i64>,
    /// The price under the crosshair; `null` off the chart.
    #[serde(default)]
    pub price: Option<f64>,
    /// The ids of the selected chart objects.
    #[serde(default)]
    pub selection: Option<Vec<String>>,
}

fn cursor(body: &[u8]) -> Result<AppVerb, Reply> {
    let Cursor {
        desk,
        pane,
        time,
        price,
        selection,
    } = answers::ask(body)?;
    let desk = Uuid::parse_str(&desk).map_err(|_| bad_ask("desk is a desk id"))?;
    Ok(AppVerb::Cursor {
        desk: DeskId(desk),
        pane,
        time,
        price,
        selection: selection.unwrap_or_default(),
    })
}

/// Where the agent points on the user's chart; it replaces the last point.
/// With no member sent it clears the point; otherwise `desk`, `time` and
/// `price` are required.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pointing {
    /// The Desk's id.
    #[serde(default)]
    pub desk: Option<String>,
    /// The pane's id; absent is the Desk's chart pane.
    #[serde(default)]
    pub pane: Option<u32>,
    /// UTC seconds.
    #[serde(default)]
    pub time: Option<i64>,
    /// The price pointed at.
    #[serde(default)]
    pub price: Option<f64>,
    /// At most 80 characters.
    #[serde(default)]
    #[schemars(length(max = 80))]
    pub label: Option<String>,
}

fn point(body: &[u8]) -> Result<AppVerb, Reply> {
    let Pointing {
        desk,
        pane,
        time,
        price,
        label,
    } = answers::ask(body)?;
    if matches!(
        (&desk, &pane, &time, &price, &label),
        (None, None, None, None, None)
    ) {
        return Ok(AppVerb::Unpoint);
    }
    let desk = desk
        .and_then(|id| Uuid::parse_str(&id).ok())
        .ok_or_else(|| bad_ask("desk is a desk id"))?;
    let time = time.ok_or_else(|| bad_ask("time is UTC seconds"))?;
    let price = price.ok_or_else(|| bad_ask("price is a number"))?;
    if label.as_ref().is_some_and(|text| text.chars().count() > 80) {
        return Err(bad_ask("label is at most 80 characters"));
    }
    Ok(AppVerb::Point {
        desk: DeskId(desk),
        pane,
        time,
        price,
        label,
    })
}

/// The agent's takeaway; it replaces its Desk's. `{}` clears every Desk's; `desk` alone clears that Desk's, and with `at_utc` only while that is its takeaway's; otherwise `desk` and `headline` are required.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TakeawayAsk {
    /// The Desk's id.
    #[serde(default)]
    pub desk: Option<String>,
    /// At most 200 characters, not blank; `**…**` marks the words to accent.
    #[serde(default)]
    #[schemars(length(max = 200))]
    pub headline: Option<String>,
    /// At most 40 characters: "14 inputs · 3 matter".
    #[serde(default)]
    #[schemars(length(max = 40))]
    pub tally: Option<String>,
    /// At most 6, in order.
    #[serde(default)]
    #[schemars(length(max = 6))]
    pub facts: Vec<TakeawayFact>,
    /// What it weighed and set aside.
    #[serde(default)]
    pub aside: Option<TakeawayAside>,
    /// The line the card closes on, at most 120 characters.
    #[serde(default)]
    #[schemars(length(max = 120))]
    pub next: Option<String>,
    /// At most 3 follow-ups the user can press, each at most 48 characters, not blank, distinct and not starting with
    /// `/`: a press sends its words to the posting chat as the user's message.
    #[serde(default)]
    #[schemars(length(max = 3), inner(length(max = 48)))]
    pub asks: Vec<String>,
    /// At most 12 pane ids the answer is about.
    #[serde(default)]
    #[schemars(length(max = 12))]
    pub spotlight: Vec<u32>,
    /// With `desk` alone: the `at_utc` of the takeaway to clear, which stays if the Desk's is another.
    #[serde(default)]
    pub at_utc: Option<i64>,
}

fn takeaway(body: &[u8]) -> Result<AppVerb, Reply> {
    let ask: TakeawayAsk = answers::ask(body)?;
    let clears = ask.headline.is_none()
        && ask.tally.is_none()
        && ask.facts.is_empty()
        && ask.aside.is_none()
        && ask.next.is_none()
        && ask.asks.is_empty()
        && ask.spotlight.is_empty();
    if clears && ask.desk.is_none() && ask.at_utc.is_none() {
        return Ok(AppVerb::Untakeaway {
            desk: None,
            at_utc: None,
        });
    }
    let desk = ask
        .desk
        .as_deref()
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or_else(|| bad_ask("desk is a desk id"))?;
    if clears {
        return Ok(AppVerb::Untakeaway {
            desk: Some(DeskId(desk)),
            at_utc: ask.at_utc,
        });
    }
    if ask.at_utc.is_some() {
        return Err(bad_ask("at_utc names a takeaway to clear"));
    }
    if ask
        .headline
        .as_deref()
        .is_none_or(|text| text.trim().is_empty())
    {
        return Err(bad_ask("headline is not blank"));
    }
    let within = |text: &str, max: usize, what: &str| {
        if text.chars().count() > max {
            Err(bad_ask(format!("{what} is at most {max} characters")))
        } else {
            Ok(())
        }
    };
    within(ask.headline.as_deref().unwrap_or_default(), 200, "headline")?;
    within(ask.tally.as_deref().unwrap_or_default(), 40, "tally")?;
    within(ask.next.as_deref().unwrap_or_default(), 120, "next")?;
    if ask.facts.len() > 6 {
        return Err(bad_ask("facts holds at most 6"));
    }
    if ask.spotlight.len() > 12 {
        return Err(bad_ask("spotlight holds at most 12"));
    }
    for fact in &ask.facts {
        within(&fact.label, 24, "a fact's label")?;
        within(&fact.value, 80, "a fact's value")?;
        if fact.to.len() > 3 {
            return Err(bad_ask("a fact's to holds at most 3"));
        }
        for to in &fact.to {
            if to.row.is_some() && to.price.is_some() {
                return Err(bad_ask("an anchor's row and price are not both set"));
            }
            within(to.row.as_deref().unwrap_or_default(), 40, "an anchor's row")?;
        }
        if fact.note && fact.to.is_empty() {
            return Err(bad_ask("a note points at something"));
        }
        if fact.sketch.is_some() && !fact.note {
            return Err(bad_ask("a sketch is drawn on a note"));
        }
        if fact
            .sketch
            .as_ref()
            .is_some_and(|sketch| !(2..=24).contains(&sketch.path.len()))
        {
            return Err(bad_ask("a sketch's path holds 2 to 24 values"));
        }
        if fact.bars.len() > 4 {
            return Err(bad_ask("a fact's bars holds at most 4"));
        }
        for bar in &fact.bars {
            within(&bar.label, 24, "a bar's label")?;
            if bar.of == 0 {
                return Err(bad_ask("a bar's of is at least 1"));
            }
            if bar.hits > bar.of {
                return Err(bad_ask("a bar's hits is at most its of"));
            }
        }
    }
    if ask.asks.len() > 3 {
        return Err(bad_ask("asks holds at most 3"));
    }
    for (i, text) in ask.asks.iter().enumerate() {
        if text.trim().is_empty() {
            return Err(bad_ask("an ask is not blank"));
        }
        if text.starts_with('/') {
            return Err(bad_ask("an ask does not start with /"));
        }
        within(text, 48, "an ask")?;
        if ask.asks[..i].contains(text) {
            return Err(bad_ask("asks are distinct"));
        }
    }
    if let Some(aside) = &ask.aside {
        if aside.items.len() > 4 {
            return Err(bad_ask("aside items holds at most 4"));
        }
        for item in &aside.items {
            within(item, 24, "an aside item")?;
        }
        within(&aside.why, 120, "aside why")?;
    }
    Ok(AppVerb::Takeaway {
        desk: DeskId(desk),
        ask,
        chat: None,
    })
}

/// The tools an agent read; it replaces the last. `{}` clears it; otherwise `desk` and 1 to 6 `items` are required.
#[derive(Debug, Clone, PartialEq, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolSourcesAsk {
    /// The Desk's id.
    #[serde(default)]
    pub desk: Option<String>,
    /// At most 6, in the order read.
    #[serde(default)]
    #[schemars(length(max = 6))]
    pub items: Vec<ToolSource>,
}

fn sources(body: &[u8]) -> Result<AppVerb, Reply> {
    let ask: ToolSourcesAsk = answers::ask(body)?;
    if ask.desk.is_none() && ask.items.is_empty() {
        return Ok(AppVerb::Unsources);
    }
    let desk = ask
        .desk
        .as_deref()
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or_else(|| bad_ask("desk is a desk id"))?;
    if !(1..=6).contains(&ask.items.len()) {
        return Err(bad_ask("items holds 1 to 6"));
    }
    let worded = |text: &str| !text.trim().is_empty() && text.chars().count() <= 40;
    for item in &ask.items {
        if !worded(&item.name) {
            return Err(bad_ask("a source's name is 1 to 40 characters, not blank"));
        }
        if item.image.is_some_and(|image| image > 5) {
            return Err(bad_ask("a source's image is 0 to 5"));
        }
        if !(1..=3).contains(&item.parts.len()) {
            return Err(bad_ask("a source's parts holds 1 to 3"));
        }
        if !item.parts.iter().all(|part| worded(part)) {
            return Err(bad_ask("a part is 1 to 40 characters, not blank"));
        }
    }
    Ok(AppVerb::Sources {
        desk: DeskId(desk),
        ask,
        chat: None,
    })
}

/// Which accounts the window's Book and ticket show.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StageChoice {
    /// `paper` or `live`.
    pub stage: Stage,
}

/// The stage now set.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct StageSet {
    pub stage: Stage,
}

fn stage_word(body: &[u8]) -> Result<Stage, Reply> {
    let StageChoice { stage } = answers::ask(body)?;
    Ok(stage)
}

pub(crate) fn parse(body: &[u8]) -> Result<Value, Reply> {
    serde_json::from_slice(body).map_err(|e| bad_ask(format!("body: {e}")))
}

/// What every acting trading verb's sender says of the act beside its own
/// members.
#[derive(Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Assent {
    /// The live-intent rule, per order: `true` acts on a live account, 409 `not_live` on a paper or sim one; absent or `null` is `false`, 409 `live_intent` on a live one.
    #[serde(default)]
    pub live: Option<bool>,
    /// `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send.
    #[serde(default)]
    pub one_click: Option<bool>,
}

impl Assent {
    /// The live-intent rule's flag: absent or `null` is `false`, because the paper side is
    /// the one an order that says nothing means.
    fn live(&self) -> bool {
        self.live.unwrap_or(false)
    }
}

/// The body of a trading verb that takes nothing of its own.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OneClick {
    /// `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` before the verb while the setting is off; absent or `false` a confirmed send.
    #[serde(default)]
    pub one_click: Option<bool>,
}

/// The body's `rev` is `staged`, that of the draft the sender was shown: 400
/// `bad_ask` `words` with none, 409 `stale_draft` once another was staged.
fn named(rev: Option<Uuid>, staged: Option<Uuid>, words: &str) -> Result<(), Reply> {
    let rev = rev.ok_or_else(|| bad_ask(words))?;
    if staged != Some(rev) {
        return Err(stale_draft());
    }
    Ok(())
}

fn nothing_staged() -> Reply {
    Reply::refusal(Code::NothingStaged, "no draft is staged to place")
}

fn stale_draft() -> Reply {
    Reply::refusal(
        Code::StaleDraft,
        "the draft changed since it was read; nothing placed",
    )
}

/// The live-intent rule answered synchronously. The model owns the guard — it refuses
/// whatever this says — and this renders the SAME function before the spawn,
/// so a client hears 409 rather than a `failed` frame a turn later.
fn live_ok(model: &TradingModel, live: bool) -> Result<(), Reply> {
    model.live_intent(live).map_err(not_meant)
}

/// The live-intent rule's refusal as the wire answers it.
fn not_meant(refusal: taji_trading::LiveIntent) -> Reply {
    Reply::refusal(refusal.word.into(), refusal.detail)
}

/// A working order re-priced: its entry, or with `leg` that exit of `tranche`.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repricing {
    /// The new price.
    pub price: Decimal,
    /// Whose leg, absent 0; without `leg` 400 `tranche names a leg's; add leg`. A plan leg's order ignores it.
    #[serde(default)]
    pub tranche: Option<usize>,
    /// `take` or `stop`: that exit moves, absent the entry. A plan leg's order ignores it.
    #[serde(default)]
    pub leg: Option<ExitKind>,
    #[serde(flatten)]
    pub assent: Assent,
}

impl Repricing {
    /// The new price, refused before anything is sent unless above 0.
    fn priced(&self) -> Result<Decimal, Reply> {
        if self.price <= Decimal::ZERO {
            return Err(bad_ask(format!(
                "a price must be above 0, got {}",
                self.price.normalize()
            )));
        }
        Ok(self.price)
    }

    /// No `leg` is the entry; `tranche` (absent: 0) names whose leg.
    fn held_at(&self) -> Result<Option<(usize, Leg)>, Reply> {
        let leg = match self.leg {
            None if self.tranche.is_some() => {
                return Err(bad_ask("tranche names a leg's; add leg"));
            }
            None => return Ok(None),
            Some(ExitKind::Take) => Leg::Take,
            Some(ExitKind::Stop) => Leg::Stop,
        };
        Ok(Some((self.tranche.unwrap_or(0), leg)))
    }
}

/// A market order from the account: `qty` of `symbol` now, opening, adding to
/// or reducing a position.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarketOrder {
    /// An item as `draft/stage` takes it (`equity:AAPL`).
    pub symbol: String,
    pub side: SideWord,
    /// Shares or contracts.
    pub qty: Decimal,
    /// A UUIDv7 the sender mints (RFC 9562 §5.7): the order goes out under it, and a repeat places nothing. Omitted, the kernel mints one.
    #[serde(default)]
    pub intent_id: Option<Uuid>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// A confirmed break adopted: the book moved to the venue's quantity and
/// average entry price, as the last refresh pass read them.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Adoption {
    /// Why, kept with the adoption; absent or empty 409 `reason_required`.
    #[serde(default)]
    pub reason: Option<String>,
    /// `equity`, `option`, `future` or `crypto` (another word 400): required only when Taji holds no single filled key for the instrument, and never overriding one.
    #[serde(default)]
    pub class: Option<String>,
    /// `true`: the user was shown no confirmation (One-click trading), refused 409 `one_click_off` while the setting is off; absent or `false` a confirmed send.
    #[serde(default)]
    pub one_click: Option<bool>,
}

/// Halted trading resumed.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resuming {
    /// The account node's `halt_reason` the user was shown; another in force is 409 `moved`.
    pub reason: String,
}

/// A held option exercised, or the venue told not to auto-exercise it.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exercising {
    /// Contracts, above zero; absent the whole held quantity.
    #[serde(default)]
    pub qty: Option<Decimal>,
    /// `exercise` (absent) or `do_not_exercise`.
    #[serde(default)]
    pub action: Option<ExerciseAction>,
    /// `true` exercises regardless of the money (a gateway venue alone; refused elsewhere).
    #[serde(default, rename = "override")]
    pub force: Option<bool>,
    #[serde(flatten)]
    pub assent: Assent,
}

/// A new group of the account's positions.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupCreation {
    /// 2 to 4 held positions of one underlying, each the part the group holds.
    pub members: Vec<taji_trading::GroupMember>,
}

/// A group's members replaced.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupUpdate {
    /// The group's `id` as last read.
    pub id: String,
    /// 2 to 4, as `create`'s; `[]` dissolves the group.
    pub members: Vec<taji_trading::GroupMember>,
}

/// A group split into parts.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupSplit {
    /// The group's `id` as last read.
    pub id: String,
    /// Each part 2 or more of the group's members; what no part names stays one more group, or falls ungrouped with fewer than two members.
    pub parts: Vec<Vec<taji_trading::GroupMember>>,
}

/// Groups merged into one.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupMerge {
    /// Two or more groups' `id`s as last read; their union holds at most 4 members.
    pub ids: Vec<String>,
}

/// A body's `symbol`, one item (`equity:AAPL`).
fn item(symbol: &str) -> Result<Subject, Reply> {
    taji_brokerage::parse_item(symbol).map_err(|why| bad_ask(format!("symbol {why}")))
}

/// `{symbol, pairs}`, or the sugar `{symbol, stop, takes?, runner?}`: `stop`
/// alone is one stop-only pair, as `draft/stage {stop}` is; with `takes`, one
/// pair per take at that stop and a stop-only pair unless `runner: false`.
/// The model's own ladder is `plan/draft`.
fn opened(opening: PlanOpening) -> Result<(Subject, Vec<ExitPair>), Reply> {
    let PlanOpening {
        symbol,
        pairs,
        stop,
        takes,
        runner,
        ..
    } = opening;
    let symbol = item(&symbol)?;
    let sugar = stop.is_some() || takes.is_some();
    if let Some(pairs) = pairs {
        if sugar {
            return Err(bad_ask("pairs or stop and takes"));
        }
        let priced = pair_asks(pairs)?
            .into_iter()
            .map(|ask| match ask {
                PairAsk {
                    take: None,
                    stop: ExitAt::Price(stop),
                    on,
                } => Some(ExitPair {
                    take: None,
                    stop,
                    on,
                }),
                PairAsk {
                    take: Some(ExitAt::Price(take)),
                    stop: ExitAt::Price(stop),
                    on,
                } => Some(ExitPair {
                    take: Some(take),
                    stop,
                    on,
                }),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad_ask("a plan's pairs are prices"))?;
        return Ok((symbol, priced));
    }
    let stop = stop.ok_or_else(|| bad_ask("stop is not a price"))?;
    let takes = takes.unwrap_or_default();
    Ok((symbol, sugar_pairs(stop, &takes, runner.unwrap_or(true))?))
}

/// A drawn pair: its item, take, stop and the stream an [`OnLevel`] stop
/// is judged on.
type Drawn = (Subject, Option<Decimal>, Option<Decimal>, Option<On>);

/// [`PairDrawing`]: at least one leg named.
fn drawn(body: &[u8]) -> Result<Drawn, Reply> {
    let PairDrawing {
        symbol, take, stop, ..
    } = answers::ask(body)?;
    let symbol = item(&symbol)?;
    let (stop, on) = match stop {
        None => (None, None),
        Some(stop) => {
            let (stop, on) = stop
                .priced()?
                .ok_or_else(|| bad_ask("stop is not a price"))?;
            (Some(stop), on)
        }
    };
    if take.is_none() && stop.is_none() {
        return Err(bad_ask("a pair names a take or a stop"));
    }
    Ok((symbol, take, stop, on))
}

fn no_node(node: &str) -> Reply {
    Reply::refusal(Code::NoNode, format!("no node at {node}"))
}

/// A `trading/<handle>/…` node no model answered, for a row `link.accounts`
/// holds unbound, or bound and `settling` through a carry reboot: the account
/// exists, so not a 404.
fn not_bound(root: &dyn RootSource, node: &str) -> Option<Reply> {
    let handle = node.strip_prefix("trading/")?.split(['/', '?']).next()?;
    if let Some(settling) = settling(root.link(), handle) {
        return Some(settling);
    }
    root.link()["accounts"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == handle && row["bound"] == false)?;
    Some(Reply::refusal(
        Code::NotBound,
        unbound_why(root.link(), handle),
    ))
}

/// A verb on a row a carry reboot keeps bound, read off its model and then its
/// rendered book: 409 `settling` until its flight lands, its model answering
/// again.
fn settling(link: &Value, handle: &str) -> Option<Reply> {
    link["accounts"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == handle && row["settling"] == true)?;
    Some(Reply::refusal(
        Code::Settling,
        format!("{handle} is reconciling; retry once link.accounts[].settling is false"),
    ))
}

/// `<handle> is not bound: <its row's reason>`.
fn unbound_why(link: &Value, handle: &str) -> String {
    let reason = link["accounts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["id"] == handle)
        .and_then(|row| row["reason"].as_str())
        .unwrap_or("unbound");
    format!("{handle} is not bound: {reason}")
}

/// An order that names no row, while a row on its side of the paper/live line
/// is still connecting: 409 `not_bound`, `connecting to <brokerage>[, …]`. It
/// waits for the row rather than routing around it.
fn connecting(link: &Value, live: bool) -> Option<Reply> {
    let mut venues: Vec<&str> = Vec::new();
    for row in link["accounts"].as_array()? {
        if row["state"] == "connecting"
            && row["live"].as_bool() == Some(live)
            && let Some(venue) = row["brokerage"].as_str()
            && !venues.contains(&venue)
        {
            venues.push(venue);
        }
    }
    (!venues.is_empty()).then(|| {
        Reply::refusal(
            Code::NotBound,
            format!("connecting to {}", venues.join(", ")),
        )
    })
}

/// [`no_node`], naming the panes a `chart` path could have meant.
fn missing(tree: &dyn TreeSource, node: &str) -> Reply {
    unnamed(
        node,
        desk_tree_of(tree, node)
            .and_then(|tree| tree.unnamed_chart(node).or_else(|| tree.failed_table(node))),
    )
}

/// [`no_node`], saying `why`: the panes a `chart` path could have meant, or
/// what failed a table.
fn unnamed(node: &str, why: Option<String>) -> Reply {
    match why {
        Some(why) => Reply::refusal(Code::NoNode, format!("no node at {node}: {why}")),
        None => no_node(node),
    }
}

fn no_route() -> Reply {
    Reply::refusal(Code::UnknownRoute, "no route")
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

#[cfg(test)]
pub(crate) mod fixture;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod typescript;
#[cfg(test)]
mod view_tests;

#[cfg(test)]
mod preference_tests {
    use super::*;

    fn over(body: &Value) -> Result<Option<Over>, (u16, String)> {
        let asked: Preference = serde_json::from_value(body.clone()).expect("the shape");
        asked.over(&asked.kind).map_err(|refused| {
            let body: Value = serde_json::from_slice(&refused.body).expect("a refusal's body");
            let error = body["error"].as_str().unwrap_or_default().to_string();
            (refused.status, error)
        })
    }

    /// `data` is over a class or a product, one word each; neither, both, and a
    /// product beside another kind are 400 `value`.
    #[test]
    fn a_data_preference_takes_exactly_one_of_class_and_product() {
        let equity = Some(Over::Class(InstrumentClass::Equity));
        assert_eq!(
            over(&json!({ "kind": "data", "class": "equity", "value": [] })),
            Ok(equity)
        );
        assert_eq!(
            over(&json!({ "kind": "data", "product": "news", "value": [] })),
            Ok(Some(Over::Product(DataProduct::News)))
        );
        assert_eq!(
            over(&json!({ "kind": "orders", "class": "equity", "value": "intelligent" })),
            Ok(equity)
        );
        assert_eq!(
            over(&json!({ "kind": "routing", "value": "auto" })),
            Ok(None)
        );
        for refused in [
            json!({ "kind": "data", "value": [] }),
            json!({ "kind": "data", "class": "equity", "product": "news", "value": [] }),
            json!({ "kind": "orders", "class": "equity", "product": "news", "value": "intelligent" }),
            json!({ "kind": "routing", "product": "news", "value": "auto" }),
        ] {
            assert_eq!(over(&refused), Err((400, "value".into())), "{refused}");
        }
        for malformed in [
            json!({ "kind": "data", "product": "gossip", "value": [] }),
            json!({ "kind": "data", "class": "bonds", "value": [] }),
            json!({ "kind": "orders", "value": "intelligent" }),
        ] {
            assert_eq!(
                over(&malformed),
                Err((400, "bad_ask".into())),
                "{malformed}"
            );
        }
    }
}

#[cfg(test)]
mod request_id_tests {
    use super::*;

    /// A playbook's run, saved or its own recipe, is handed the request that asked it, which the view it opens is part of.
    #[test]
    fn request_id_reaches_a_playbooks_run() {
        let by = Asked {
            session: "c1".into(),
            request: Uuid::from_u128(1),
        };
        let desk = Uuid::from_u128(2);
        let mut heard = Vec::new();
        for (node, body) in [
            (format!("desk/{desk}/playbooks/mine"), json!({})),
            (
                format!("desk/{desk}/playbooks"),
                json!({ "recipe": { "steps": [] } }),
            ),
        ] {
            let body = body.to_string().into_bytes();
            let root = tests::app_root(None);
            app_verb(
                &node,
                "run",
                &body,
                Scope::Agent,
                Some(&by),
                &root,
                &mut |verb| {
                    if let AppVerb::PlaybookRun { asked, .. } = verb {
                        heard.push(asked);
                    }
                    Err(Reply::refusal(Code::Internal, "the double runs none"))
                },
            );
        }
        assert_eq!(heard, [Some(by.clone()), Some(by)]);
    }
}

/// What a request changed, read and taken back over the wire, and the line of
/// an act the loop answers later.
#[cfg(test)]
mod agent_requests_tests {
    use super::*;

    const ONE: Uuid = Uuid::from_u128(1);
    const DESK: DeskId = DeskId(Uuid::from_u128(7));
    const READ: &str = "/read/agent/requests";
    const UNDO: &str = "/verb/agent/undo";

    /// [`ONE`]'s row, its level standing or taken back.
    fn row(taken: bool) -> crate::requests::Request {
        use crate::requests::{PartState, Request, RequestPart, RequestStay};
        Request {
            id: ONE,
            session: "c1".into(),
            undo: usize::from(!taken),
            redo: usize::from(taken),
            changed: vec![RequestPart {
                text: "Drew a level at 142.30".into(),
                state: if taken {
                    PartState::Back
                } else {
                    PartState::Ours
                },
                why: None,
                now: None,
                desk: DESK,
                pane: Some(3),
            }],
            stays: vec![RequestStay {
                text: "Alert at 142.30".into(),
            }],
        }
    }

    type Pressed = Arc<Mutex<Vec<(Uuid, bool)>>>;

    /// The wire over a double that holds [`ONE`], and the presses it heard.
    fn wire() -> (SocketAddr, Pressed) {
        let pressed = Pressed::default();
        let heard = pressed.clone();
        let double = move |request: super::Request| {
            let mut app = |verb: AppVerb| -> Result<Value, Reply> {
                match verb {
                    AppVerb::Requests => Ok(to_wire(AgentRequests {
                        rows: vec![row(false)],
                    })),
                    AppVerb::TakeBack { request, redo } => {
                        heard.lock().unwrap().push((request, redo));
                        Ok(to_wire(row(!redo)))
                    }
                    _ => panic!("no other verb expected"),
                }
            };
            answer(
                &tests::app_root(None),
                &None::<&Tree>,
                &|_| None,
                &request,
                &mut WireCtx {
                    plugins: &crate::plugin::Registry::default(),
                    installed: &crate::install::Installed::idle(
                        tempfile::tempdir().unwrap().path(),
                    ),
                    spawn: &|_| panic!("no async verb expected"),
                    chart: &mut |_| panic!("no chart verb expected"),
                    layout: &mut |_, _| panic!("no layout verb expected"),
                    app: &mut app,
                },
            )
        };
        (tests::wire(double, ws::Stamper::booted()), pressed)
    }

    #[test]
    fn agent_requests_are_read_and_taken_back() {
        let (addr, pressed) = wire();
        let (status, read) = tests::get_as(addr, tests::TOKEN, READ);
        answers::conforms("GET", READ, "", status, "application/json", &read)
            .unwrap_or_else(|fault| panic!("{fault}"));
        assert_eq!(status, 200, "{read}");
        let read: Value = serde_json::from_str(&read).expect("json");
        let one = json!({
            "id": ONE, "session": "c1", "undo": 1, "redo": 0,
            "changed": [{ "text": "Drew a level at 142.30", "state": "ours", "why": null,
                          "now": null, "desk": DESK, "pane": 3 }],
            "stays": [{ "text": "Alert at 142.30" }],
        });
        assert_eq!(read, json!({ "rows": [one] }));

        for (body, redo) in [
            (json!({ "request": ONE }), false),
            (json!({ "request": ONE, "redo": true }), true),
        ] {
            let (status, answered) = tests::post(addr, UNDO, &body.to_string());
            assert_eq!(status, 200, "{answered}");
            let answered: Value = serde_json::from_str(&answered).expect("json");
            assert_eq!(answered, to_wire(row(!redo)));
        }
        let (status, refused) = tests::post(addr, UNDO, r#"{"request":"level"}"#);
        assert_eq!(status, 400, "{refused}");
        assert_eq!(*pressed.lock().unwrap(), [(ONE, false), (ONE, true)]);
    }

    /// The window's and the phone's page alone: an agent does not take back its own request.
    #[test]
    fn agent_undo_is_the_windows_alone() {
        let (addr, pressed) = wire();
        let body = json!({ "request": ONE }).to_string();
        for token in [tests::AGENT, "test-sheet"] {
            let (status, refused) = tests::post_as(addr, token, UNDO, &body);
            let refused: Value = serde_json::from_str(&refused).expect("json");
            assert_eq!((status, &refused["error"]), (403, &json!("scope")));
        }
        assert!(pressed.lock().unwrap().is_empty());
        assert_eq!(tests::post_as(addr, "test-page", UNDO, &body).0, 200);
    }

    /// The loop files what it answers at once. An answer it owes later files
    /// its line when it is a 2xx, and none when it is refused.
    #[test]
    fn an_act_answered_later_files_its_line_by_its_request() {
        let add = format!("/verb/desk/{DESK}/watches/add");
        let run = format!("/verb/desk/{DESK}/studies/run");
        let cancel = format!("/verb/desk/{DESK}/studies/s1/cancel");
        let filed = Arc::new(Mutex::new(Vec::new()));
        let (heard, at_once, refused) = (filed.clone(), add.clone(), cancel.clone());
        let state = std::path::PathBuf::from("/nonexistent/taji-wire-tests");
        let (addr, wire) = tests::wire_with(
            state.clone(),
            Arc::new(agents::Agents::boot(&state)),
            || false,
            move |request| {
                if request.path == STAYS {
                    let line = String::from_utf8(request.body).expect("words");
                    heard.lock().unwrap().push((request.asked, line));
                    return Reply::json(200, &json!({}));
                }
                if request.path == at_once {
                    return Reply::json(200, &json!({}));
                }
                let (late, pending) = mpsc::channel();
                let reply = match request.path == refused {
                    true => Reply::refusal(Code::NotFound, "no study s1"),
                    false => Reply::json(200, &json!({})),
                };
                late.send(reply).expect("its receiver is held");
                Reply::later(pending)
            },
            ws::Stamper::booted(),
            Default::default(),
            Arc::default(),
        );
        wire.agent.hold_tagged("t1", "c1");
        wire.agent.answering_request("c1", ONE);
        for (path, status) in [(&add, 200), (&run, 200), (&cancel, 404)] {
            let act = format!(
                "POST {path} HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {}\r\nx-taji-chat: t1\r\nContent-Length: 2\r\n\r\n{{}}",
                tests::AGENT,
            );
            let (answered, body) = tests::http(addr, &act);
            assert_eq!(answered, status, "{path}: {body}");
        }
        let by = Asked {
            session: "c1".into(),
            request: ONE,
        };
        assert_eq!(
            *filed.lock().unwrap(),
            [(Some(by), "Ran a study".to_string())]
        );
    }
}

#[cfg(test)]
mod flow_open_tests {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use taji_plugin::{Build, Manifest, Plugin};

    use super::*;

    struct FlowPlugin;
    impl Plugin for FlowPlugin {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"id = "plain"
name = "Plain"
version = "0.1.0"
[[link]]
form = "plain"
kind = "fields"
group = "Data"
title = "Plain"
lede = "Paste the key."
next = "Paste the key"
risk = "No money."
act = "Link"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [{ name = "key", label = "API key", kind = "secret" }]
steps = [
  { id = "account", title = "Make an account", say = "Sign up.", open = "https://example.com/signup" },
  { id = "keys", title = "Make a key", say = "Generate one." },
]
"#,
            )
        }
        fn build(&self, _: &mut Build) {}
    }

    fn registry() -> Arc<crate::plugin::Registry> {
        let (wake, _) = crate::data::wake_lanes();
        let mut reg = crate::plugin::Registry::new(&wake, None);
        reg.add(Arc::new(FlowPlugin), &wake, None);
        Arc::new(reg)
    }

    fn post_as(addr: std::net::SocketAddr, token: &str, body: &str) -> (u16, Value) {
        post_to(addr, "/verb/flow/open", token, body)
    }

    fn post_to(addr: std::net::SocketAddr, path: &str, token: &str, body: &str) -> (u16, Value) {
        let (status, raw) = tests::http(
            addr,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {token}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len(),
            ),
        );
        answers::conforms("POST", path, body, status, "application/json", &raw)
            .unwrap_or_else(|fault| panic!("{fault}"));
        (status, serde_json::from_str(&raw).unwrap_or_default())
    }

    #[test]
    fn flow_open_refuses_unknown_flow_or_step_with_no_open_without_spawning() {
        let addr = tests::wire_over(registry());
        for token in [tests::TOKEN, tests::AGENT, "test-page", "test-sheet"] {
            let (status, body) = post_as(addr, token, r#"{"flow":"unknown","step":"account"}"#);
            assert_eq!((status, body["error"].as_str()), (404, Some("step")));

            let (status, body) = post_as(addr, token, r#"{"flow":"plain","step":"keys"}"#);
            assert_eq!((status, body["error"].as_str()), (404, Some("step")));
        }
        let (status, body) = post_as(addr, tests::TOKEN, r#"{}"#);
        assert_eq!((status, body["error"].as_str()), (400, Some("bad_ask")));
    }

    #[test]
    fn a_changed_agent_frames_changed_flows() {
        use taji_trading::ModelEvent;
        let changes = ws::Stamper::booted();
        let mut feed = changes.subscribe();
        frame_flows(&changes, &tests::runtime());
        changes.send(ModelEvent::Changed {
            path: "agent".into(),
        });
        taji_types::testing::until("an agent change frames the flows read off it", || {
            std::iter::from_fn(|| feed.try_recv().ok()).any(|ws::Stamped(_, event)| {
                matches!(event, ModelEvent::Changed { path } if path == "flows")
            })
        });
    }

    #[test]
    fn flow_mark_refuses_bad_asks_and_unknown_flows_or_steps_for_every_scope() {
        let addr = tests::wire_over(registry());
        for token in [tests::TOKEN, tests::AGENT, "test-page", "test-sheet"] {
            for bad in [
                r#"{}"#,
                r#"{"flow":"plain"}"#,
                r#"{"step":"account"}"#,
                r#"{"flow":"plain","step":""}"#,
                r#"{"flow":"plain","step":3}"#,
            ] {
                let (status, body) = post_to(addr, "/verb/flow/mark", token, bad);
                assert_eq!(
                    (status, body["error"].as_str()),
                    (400, Some("bad_ask")),
                    "{bad}"
                );
            }
            for unknown in [
                r#"{"flow":"nope","step":"account"}"#,
                r#"{"flow":"nope","step":null}"#,
                r#"{"flow":"plain","step":"nope"}"#,
                // `type` is the kernel's step, not a `do` step the manifest names.
                r#"{"flow":"plain","step":"type"}"#,
            ] {
                let (status, body) = post_to(addr, "/verb/flow/mark", token, unknown);
                assert_eq!(
                    (status, body["error"].as_str()),
                    (404, Some("step")),
                    "{unknown}"
                );
            }
        }
    }

    #[test]
    fn flow_need_refuses_bad_asks_and_unknown_flows_and_answers_false_with_no_hand() {
        let addr = tests::wire_over(registry());
        for token in [tests::TOKEN, tests::AGENT, "test-page", "test-sheet"] {
            for bad in [
                "not json",
                r#"{}"#,
                r#"{"flow":"plain"}"#,
                r#"{"need":true}"#,
                r#"{"flow":"","need":true}"#,
                r#"{"flow":3,"need":true}"#,
                r#"{"flow":"plain","need":"yes"}"#,
                r#"{"flow":"plain","need":null}"#,
                r#"{"flow":"plain","need":1}"#,
                r#"{"flow":"plain","need":true,"extra":1}"#,
            ] {
                let (status, body) = post_to(addr, "/verb/flow/need", token, bad);
                assert_eq!(
                    (status, body["error"].as_str()),
                    (400, Some("bad_ask")),
                    "{token} {bad}"
                );
            }
            for unknown in [
                r#"{"flow":"nope","need":true}"#,
                r#"{"flow":"nope","need":false}"#,
            ] {
                let (status, body) = post_to(addr, "/verb/flow/need", token, unknown);
                assert_eq!(
                    (status, body["error"].as_str()),
                    (404, Some("flow")),
                    "{token} {unknown}"
                );
            }
            for no_hand in [
                r#"{"flow":"plain","need":true}"#,
                r#"{"flow":"plain","need":false}"#,
                r#"{"flow":"first","need":true}"#,
            ] {
                let (status, body) = post_to(addr, "/verb/flow/need", token, no_hand);
                assert_eq!(
                    (status, body),
                    (200, json!({ "needs": false })),
                    "{token} {no_hand}"
                );
            }
        }
    }

    #[test]
    fn flow_pass_refuses_bad_asks_and_unknown_flows_and_answers_false_with_no_hand() {
        let addr = tests::wire_over(registry());
        for token in [tests::TOKEN, tests::AGENT] {
            for bad in [
                "not json",
                r#"{}"#,
                r#"{"flow":"first"}"#,
                r#"{"to":"plain"}"#,
                r#"{"flow":3,"to":"plain"}"#,
                r#"{"flow":"first","to":null}"#,
                r#"{"flow":"first","to":"plain","extra":1}"#,
            ] {
                let (status, body) = post_to(addr, "/verb/flow/pass", token, bad);
                assert_eq!(
                    (status, body["error"].as_str()),
                    (400, Some("bad_ask")),
                    "{token} {bad}"
                );
            }
            for unknown in [
                r#"{"flow":"nope","to":"plain"}"#,
                r#"{"flow":"first","to":"nope"}"#,
            ] {
                let (status, body) = post_to(addr, "/verb/flow/pass", token, unknown);
                assert_eq!(
                    (status, body["error"].as_str()),
                    (404, Some("flow")),
                    "{token} {unknown}"
                );
            }
            let (status, body) = post_to(
                addr,
                "/verb/flow/pass",
                token,
                r#"{"flow":"first","to":"plain"}"#,
            );
            assert_eq!((status, body), (200, json!({ "passed": false })), "{token}");
        }
    }

    #[test]
    fn flow_open_resolves_target_and_maps_unsupported() {
        let reg = registry();
        let facts = crate::entitlements::flows::Facts {
            link: &json!({}),
            channels: &json!([]),
            voice: &json!([]),
            standing: &|_| None,
            remote: None,
            carried: &|_| Vec::new(),
            mark: &|_| None,
            can: &|_| None,
            hand: &|_| None,
            agent: &Value::Null,
            moves: false,
        };
        let all = to_wire(crate::entitlements::flows::read(&reg, &facts));
        let mut seen = String::new();
        let ok = flow_open_with(
            br#"{"flow":"plain","step":"account"}"#,
            || all.clone(),
            |to| {
                seen = to.to_string();
                Ok(true)
            },
        );
        answers::held(
            "POST",
            "/verb/flow/open",
            r#"{"flow":"plain","step":"account"}"#,
            &ok,
        );
        assert_eq!(ok.status, 200);
        assert_eq!(seen, "https://example.com/signup");
        assert_eq!(
            serde_json::from_slice::<Value>(&ok.body).unwrap(),
            json!({ "opened": true })
        );

        let err = flow_open_with(
            br#"{"flow":"plain","step":"account"}"#,
            || all.clone(),
            |_| Err(crate::opener::Unsupported),
        );
        assert_eq!(err.status, 422);
        assert_eq!(
            serde_json::from_slice::<Value>(&err.body).unwrap()["error"],
            "not_macos"
        );
    }

    #[test]
    fn flow_open_after_opens_the_flows_after_open() {
        let all = json!({
            "tailscale": { "steps": [], "after_open": {
                "to": "https://login.tailscale.com/admin/machines", "label": "Turn off key expiry",
            } },
            "plain": { "steps": [], "after_open": null },
        });
        let mut seen = String::new();
        let ok = flow_open_with(
            br#"{"flow":"tailscale","step":"after"}"#,
            || all.clone(),
            |to| {
                seen = to.to_string();
                Ok(true)
            },
        );
        assert_eq!(ok.status, 200);
        assert_eq!(seen, "https://login.tailscale.com/admin/machines");
        let none = flow_open_with(
            br#"{"flow":"plain","step":"after"}"#,
            || all.clone(),
            |_| unreachable!("nothing to open"),
        );
        assert_eq!(none.status, 404);
    }

    fn plain_flows(carried: bool) -> Value {
        let reg = registry();
        let held = |_: &str| {
            if carried {
                vec!["key".to_string()]
            } else {
                Vec::new()
            }
        };
        let facts = crate::entitlements::flows::Facts {
            link: &json!({}),
            channels: &json!([]),
            voice: &json!([]),
            standing: &|_| None,
            remote: None,
            carried: &held,
            mark: &|_| None,
            can: &|_| None,
            hand: &|_| None,
            agent: &Value::Null,
            moves: false,
        };
        to_wire(crate::entitlements::flows::read(&reg, &facts))
    }

    fn hand(
        body: &str,
        carried: bool,
        agent: Reply,
    ) -> (Reply, Option<String>, Option<(String, String)>) {
        let seen = std::cell::RefCell::new(None);
        let recorded = std::cell::RefCell::new(None);
        let reply = flow_hand_with(
            body.as_bytes(),
            || plain_flows(carried),
            |prompt, pick| {
                *seen.borrow_mut() = Some(format!(
                    "{prompt}{}",
                    pick.map(|p| format!(" @{p}")).unwrap_or_default()
                ));
                agent
            },
            |flow, session| {
                *recorded.borrow_mut() = Some((flow.to_string(), session.to_string()));
            },
        );
        answers::held("POST", "/verb/flow/hand", body, &reply);
        (reply, seen.into_inner(), recorded.into_inner())
    }

    fn said(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).unwrap()
    }

    #[test]
    fn flow_hand_asks_the_flows_prompt_and_passes_refusals_through() {
        let prompt = plain_flows(false)["plain"]["prompt"]
            .as_str()
            .unwrap()
            .to_string();
        let (reply, seen, _) = hand(
            r#"{"flow":"plain"}"#,
            false,
            Reply::json(200, &json!({ "session": "s1" })),
        );
        assert_eq!(
            (reply.status, said(&reply)),
            (200, json!({ "opened": true, "session": "s1" }))
        );
        assert_eq!(seen, Some(prompt.clone()));
        let (_, seen, _) = hand(
            r#"{"flow":"plain","agent":"codex"}"#,
            false,
            Reply::json(200, &json!({ "session": "s1" })),
        );
        assert_eq!(seen, Some(format!("{prompt} @codex")));

        for word in [Code::Busy, Code::BadAgent, Code::NoDesk] {
            let (reply, _, _) = hand(r#"{"flow":"plain"}"#, false, Reply::refusal(word, "why"));
            assert_eq!(
                (reply.status, said(&reply)["error"].clone()),
                (word.status(), json!(word))
            );
        }
    }

    #[test]
    fn flow_hand_refuses_what_it_cannot_hand() {
        let refused = |body: &str, carried: bool| {
            let (reply, seen, _) = hand(body, carried, Reply::json(200, &json!({})));
            assert!(seen.is_none(), "{seen:?}");
            (
                reply.status,
                said(&reply)["error"].as_str().map(str::to_string),
            )
        };
        let word = |status: u16, word: &str| (status, Some(word.to_string()));
        assert_eq!(refused("not json", false), word(400, "bad_ask"));
        assert_eq!(refused("{}", false), word(400, "bad_ask"));
        assert_eq!(
            refused(r#"{"flow":"plain","platform":"agent"}"#, false),
            word(400, "bad_ask")
        );
        assert_eq!(
            refused(r#"{"flow":"plain","agent":""}"#, false),
            word(400, "bad_ask")
        );
        assert_eq!(
            refused(r#"{"flow":"plain","agent":7}"#, false),
            word(400, "bad_ask")
        );
        assert_eq!(refused(r#"{"flow":"nope"}"#, false), word(404, "flow"));
        // A carried field leaves nothing for an agent: `prompt` is null.
        assert_eq!(refused(r#"{"flow":"plain"}"#, true), word(404, "flow"));
    }

    #[test]
    fn flow_hand_is_by_hand_alone() {
        let addr = tests::wire_over(registry());
        let body = r#"{"flow":"plain"}"#;
        let (status, said) = post_to(addr, "/verb/flow/hand", tests::AGENT, body);
        assert_eq!((status, said["error"].as_str()), (403, Some("scope")));
    }

    #[test]
    fn flow_hand_with_no_desk_is_409() {
        let addr = tests::wire_over(registry());
        let (status, said) = post_to(addr, "/verb/flow/hand", tests::TOKEN, r#"{"flow":"plain"}"#);
        assert_eq!((status, said["error"].as_str()), (409, Some("no_desk")));
    }

    #[test]
    fn flow_take_drops_the_hand_keeps_the_mark_and_answers_false_once_taken() {
        let dir = tempfile::tempdir().unwrap();
        let carry = carry::Carry::new(registry(), ws::Stamper::booted(), dir.path().into());
        let agent = crate::agent::Agent::new(dir.path().into(), 0);
        carry.mark("plain", Some("account")).unwrap();
        let (_tx, rx) = tokio::sync::broadcast::channel::<String>(4);
        carry.hand("plain", "s1", rx);
        let take = || flow_take(br#"{"flow":"plain"}"#, &registry(), &carry, &agent);

        let reply = take();
        answers::held("POST", "/verb/flow/take", r#"{"flow":"plain"}"#, &reply);
        assert_eq!(reply.status, 200);
        assert_eq!(body_of(&reply), json!({ "taken": true }));
        assert_eq!(carry.handed("plain"), None, "the flow reads `hand: null`");
        assert_eq!(carry.marks()["plain"].0, "account");
        assert_eq!(body_of(&take()), json!({ "taken": false }));
    }

    fn body_of(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).unwrap()
    }

    #[test]
    fn flow_mark_sets_and_clears_the_step_and_pass_moves_the_hand() {
        let dir = tempfile::tempdir().unwrap();
        let carry = carry::Carry::new(registry(), ws::Stamper::booted(), dir.path().into());
        let held = |route: &str, sent: &str, reply: Reply| {
            answers::held("POST", route, sent, &reply);
            assert_eq!(
                reply.status,
                200,
                "{}",
                String::from_utf8_lossy(&reply.body)
            );
            body_of(&reply)
        };
        let sent = r#"{"flow":"plain","step":"account"}"#;
        let marked = flow_mark(sent.as_bytes(), &registry(), &carry);
        assert_eq!(
            held("/verb/flow/mark", sent, marked),
            json!({ "marked": "account" })
        );
        let sent = r#"{"flow":"plain","step":null}"#;
        let cleared = flow_mark(sent.as_bytes(), &registry(), &carry);
        assert_eq!(
            held("/verb/flow/mark", sent, cleared),
            json!({ "marked": null })
        );

        let (_tx, rx) = tokio::sync::broadcast::channel::<String>(4);
        carry.hand("plain", "s1", rx);
        let sent = r#"{"flow":"plain","to":"first"}"#;
        let passed = flow_pass(sent.as_bytes(), &registry(), &carry);
        assert_eq!(
            held("/verb/flow/pass", sent, passed),
            json!({ "passed": true })
        );
    }

    #[test]
    fn flow_take_refuses_bad_asks_and_unknown_flows() {
        let addr = tests::wire_over(registry());
        for bad in [
            "not json",
            r#"{}"#,
            r#"{"flow":3}"#,
            r#"{"flow":null}"#,
            r#"{"flow":"plain","extra":1}"#,
        ] {
            let (status, body) = post_to(addr, "/verb/flow/take", tests::TOKEN, bad);
            assert_eq!(
                (status, body["error"].as_str()),
                (400, Some("bad_ask")),
                "{bad}"
            );
        }
        let (status, body) = post_to(addr, "/verb/flow/take", tests::TOKEN, r#"{"flow":"nope"}"#);
        assert_eq!((status, body["error"].as_str()), (404, Some("flow")));
        for token in [tests::TOKEN, "test-page", "test-sheet"] {
            let (status, body) = post_to(addr, "/verb/flow/take", token, r#"{"flow":"plain"}"#);
            assert_eq!((status, body), (200, json!({ "taken": false })), "{token}");
        }
    }

    /// Stop and Take over are the window's and the sheet's, never the agent's;
    /// the sheet's `agent/cancel` reaches the panel (no chat runs here: 404 `session`).
    #[test]
    fn flow_take_agent_cancel_and_flow_hand_refuse_the_agent_and_cancel_admits_the_sheet() {
        let addr = tests::wire_over(registry());
        for (path, body) in [
            ("/verb/flow/take", r#"{"flow":"plain"}"#),
            ("/verb/flow/hand", r#"{"flow":"plain"}"#),
            ("/verb/agent/cancel", r#"{"session":"s1"}"#),
        ] {
            let (status, said) = post_to(addr, path, tests::AGENT, body);
            assert_eq!(
                (status, said["error"].as_str()),
                (403, Some("scope")),
                "{path}"
            );
        }
        let (status, said) = post_to(
            addr,
            "/verb/agent/cancel",
            "test-sheet",
            r#"{"session":"s1"}"#,
        );
        assert_eq!((status, said["error"].as_str()), (404, Some("session")));
    }

    #[test]
    fn flow_hand_records_the_chat_it_started() {
        let (reply, _, recorded) = hand(
            r#"{"flow":"plain"}"#,
            false,
            Reply::json(200, &json!({ "session": "s1" })),
        );
        assert_eq!(reply.status, 200);
        assert_eq!(recorded, Some(("plain".into(), "s1".into())));

        for word in [Code::Busy, Code::BadAgent, Code::NoDesk] {
            let (reply, _, recorded) =
                hand(r#"{"flow":"plain"}"#, false, Reply::refusal(word, "why"));
            assert_eq!(reply.status, word.status());
            assert!(recorded.is_none());
        }

        let (reply, _, recorded) = hand(
            r#"{"flow":"nope"}"#,
            false,
            Reply::json(200, &json!({ "session": "s1" })),
        );
        assert_eq!(reply.status, 404);
        assert!(recorded.is_none());
    }
}

#[cfg(test)]
mod carry_tests {
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use serde_json::{Value, json};
    use taji_plugin::{Build, Manifest, Plugin};

    use super::*;

    struct UnseatedPlugin;
    impl Plugin for UnseatedPlugin {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"id = "unseated"
name = "Unseated"
version = "0.1.0"
[[link]]
form = "unseated"
kind = "fields"
group = "Data"
title = "Unseated"
lede = "Lede."
next = "Next"
risk = "Risk."
act = "Link"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [{ name = "key", label = "API key", kind = "secret" }]
"#,
            )
        }
        fn build(&self, _: &mut Build) {}
    }

    fn post_as(addr: std::net::SocketAddr, token: &str, route: &str, body: &str) -> (u16, Value) {
        let (status, raw) = tests::http(
            addr,
            &format!(
                "POST /verb/{route} HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {token}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len(),
            ),
        );
        if route.starts_with("flow/") {
            answers::conforms(
                "POST",
                &format!("/verb/{route}"),
                body,
                status,
                "application/json",
                &raw,
            )
            .unwrap_or_else(|fault| panic!("{fault}"));
        }
        (status, serde_json::from_str(&raw).unwrap_or_default())
    }

    fn get_flows(addr: std::net::SocketAddr, token: &str) -> (u16, String, Value) {
        get_flows_at(addr, token, "")
    }

    fn get_flows_at(addr: std::net::SocketAddr, token: &str, query: &str) -> (u16, String, Value) {
        let (status, raw) = tests::http(
            addr,
            &format!(
                "GET /read/flows{query} HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {token}\r\n\r\n"
            ),
        );
        let json = serde_json::from_str(&raw).unwrap_or_default();
        (status, raw, json)
    }

    fn wire_with_composed() -> (std::net::SocketAddr, Arc<Mutex<Vec<Value>>>) {
        let plugins = Arc::new(fixture::composed());
        let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen_answer = seen.clone();
        let answer = move |req: Request| {
            if req.method == "POST" && req.path == "/verb/link/data/link" {
                seen_answer
                    .lock()
                    .unwrap()
                    .push(serde_json::from_slice(&req.body).unwrap_or_default());
                return Reply::json(200, &json!({ "ok": true }));
            }
            Reply::json(200, &json!({}))
        };
        let listener = TcpListener::bind("127.0.0.1:0").expect("loopback");
        let addr = listener.local_addr().unwrap();
        let state = std::path::PathBuf::from("/nonexistent/taji-wire-carry-tests");
        let agents = Arc::new(agents::Agents::boot(&state));
        let views = crate::views::Host::new(
            Vec::new,
            crate::views::tests::unlinked(),
            ws::Stamper::booted(),
            tests::runtime(),
        );
        serve(
            listener,
            tests::tokens(),
            state,
            plugins,
            || false,
            answer,
            |_, _| {},
            ws::Stamper::booted(),
            events::Events::new(ws::Stamper::booted()),
            Default::default(),
            agents,
            crate::data::Subscriber::none(),
            views,
            tests::runtime(),
        );
        (addr, seen)
    }

    #[test]
    fn agent_post_of_the_form_leaves_carried_fields_and_local_post_fills_them() {
        let (addr, seen) = wire_with_composed();

        let (status, body) = post_as(
            addr,
            tests::AGENT,
            "flow/secret",
            r#"{"flow":"databento","field":"key","value":"  secret-db  "}"#,
        );
        assert_eq!((status, body), (200, json!({ "carried": ["key"] })));

        let (status, body) = post_as(
            addr,
            tests::AGENT,
            "flow/secret",
            r#"{"flow":"discord","field":"token","value":"secret-dc"}"#,
        );
        assert_eq!((status, body), (200, json!({ "carried": ["token"] })));

        let (status, _) = post_as(
            addr,
            tests::AGENT,
            "link/data/link",
            r#"{"provider":"databento"}"#,
        );
        // No `key`: refused before it parks, the carried key left.
        assert_eq!(status, 400);
        assert!(seen.lock().unwrap().is_empty());

        let (status, raw, flows) = get_flows(addr, tests::TOKEN);
        assert_eq!(status, 200);
        assert_eq!(flows["databento"]["carried"], json!(["key"]));
        assert_eq!(flows["discord"]["carried"], json!(["token"]));
        assert!(!raw.contains("secret-db"));
        assert!(!raw.contains("secret-dc"));

        let (status, _) = post_as(
            addr,
            tests::AGENT,
            "channels/link",
            r#"{"channel":"discord"}"#,
        );
        assert_eq!(status, 403);
        let (_, _, flows) = get_flows(addr, tests::TOKEN);
        assert_eq!(flows["discord"]["carried"], json!(["token"]));

        let (status, _) = post_as(
            addr,
            tests::TOKEN,
            "link/data/link",
            r#"{"provider":"databento"}"#,
        );
        assert_eq!(status, 200);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![json!({ "provider": "databento", "key": "secret-db" })]
        );
        let (_, _, flows) = get_flows(addr, tests::TOKEN);
        assert_eq!(flows["databento"]["carried"], json!([]));
    }

    #[test]
    fn read_flows_with_a_flow_answers_that_flow_alone() {
        let (addr, _) = wire_with_composed();
        let (_, _, all) = get_flows(addr, tests::AGENT);
        assert!(all.as_object().unwrap().len() > 1);

        let (status, _, one) = get_flows_at(addr, tests::AGENT, "?flow=discord");
        assert_eq!(status, 200);
        assert_eq!(one.as_object().unwrap().len(), 1);
        assert_eq!(one["discord"], all["discord"]);
        assert_eq!(one["discord"]["brief"]["act"], "Link");
        assert_eq!(
            one["discord"]["brief"]["fields"],
            json!([{ "name": "token", "label": "Bot token", "secret": true }])
        );
        assert!(
            one["discord"]["prompt"]
                .as_str()
                .is_some_and(|p| p.starts_with("I want to link Discord in Taji."))
        );

        let (status, _, body) = get_flows_at(addr, tests::AGENT, "?flow=nope");
        assert_eq!((status, body["error"].as_str()), (404, Some("flow")));
        let (status, _, body) = get_flows_at(addr, tests::AGENT, "?flow=discord&x=1");
        assert_eq!((status, body["error"].as_str()), (400, Some("bad_ask")));
    }

    #[test]
    fn flow_secret_refuses_a_held_field_and_carries_a_key_the_vendor_issues() {
        let decl = Manifest::parse(
            r#"id = "login"
name = "Login"
version = "0.1.0"
[[link]]
form = "login"
kind = "fields"
group = "Data"
title = "Login"
lede = "Lede."
next = "Next"
risk = "Risk."
act = "Link"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [
  { name = "password", label = "Password", kind = "secret", held = true },
  { name = "cid", label = "Client id", kind = "secret" },
  { name = "name", label = "Name", kind = "text" },
]
"#,
        )
        .link
        .remove(0);
        let carries = |field: &str| {
            let form = crate::entitlements::forms::Form {
                plugin: "login".into(),
                decl: decl.clone(),
                post: Some(crate::entitlements::forms::Post {
                    route: "link/data/link".into(),
                    body: crate::entitlements::forms::PostBody::default(),
                }),
                again: None,
                record: None,
                opens: Vec::new(),
                hosts: Vec::new(),
            };
            carries_secret(&form, field)
        };
        assert!(!carries("password"), "a password is the user's to type");
        assert!(carries("cid"), "a key a vendor issues is carried");
        assert!(!carries("name"), "a plain field is no secret");
    }

    #[test]
    fn flow_secret_null_drops_the_field() {
        let (addr, seen) = wire_with_composed();

        let (status, body) = post_as(
            addr,
            tests::AGENT,
            "flow/secret",
            r#"{"flow":"databento","field":"key","value":"secret-db"}"#,
        );
        assert_eq!((status, body), (200, json!({ "carried": ["key"] })));

        let (status, body) = post_as(
            addr,
            "test-sheet",
            "flow/secret",
            r#"{"flow":"databento","field":"key","value":null}"#,
        );
        assert_eq!((status, body), (200, json!({ "carried": [] })));

        let (_, _, flows) = get_flows(addr, tests::TOKEN);
        assert_eq!(flows["databento"]["carried"], json!([]));

        let (status, _) = post_as(
            addr,
            tests::TOKEN,
            "link/data/link",
            r#"{"provider":"databento"}"#,
        );
        assert_eq!(status, 200);
        assert_eq!(
            *seen.lock().unwrap(),
            vec![json!({ "provider": "databento" })]
        );
    }

    #[test]
    fn flow_secret_refuses_bad_asks_and_non_secret_or_unseated_fields() {
        let (addr, _) = wire_with_composed();

        let (status, body) = post_as(
            addr,
            "test-page",
            "flow/secret",
            r#"{"flow":"databento","field":"key","value":"secret-db"}"#,
        );
        assert_eq!((status, body["error"].as_str()), (403, Some("scope")));

        for bad in [
            "not-json",
            "{}",
            r#"{"flow":"","field":"key","value":"x"}"#,
            r#"{"flow":"databento","field":"","value":"x"}"#,
        ] {
            let (status, body) = post_as(addr, tests::AGENT, "flow/secret", bad);
            assert_eq!(
                (status, body["error"].as_str()),
                (400, Some("bad_ask")),
                "{bad}"
            );
        }

        let (status, body) = post_as(
            addr,
            tests::AGENT,
            "flow/secret",
            r#"{"flow":"unknown","field":"key","value":"x"}"#,
        );
        assert_eq!((status, body["error"].as_str()), (404, Some("step")));

        let (status, body) = post_as(
            addr,
            tests::AGENT,
            "flow/secret",
            r#"{"flow":"discord","field":"nope","value":"x"}"#,
        );
        assert_eq!((status, body["error"].as_str()), (404, Some("field")));

        let (status, body) = post_as(
            addr,
            tests::AGENT,
            "flow/secret",
            r#"{"flow":"webhook","field":"url","value":"https://example.com"}"#,
        );
        assert_eq!((status, body["error"].as_str()), (404, Some("field")));

        for bad_val in [
            r#"{"flow":"discord","field":"token","value":""}"#,
            r#"{"flow":"discord","field":"token","value":"   "}"#,
        ] {
            let (status, body) = post_as(addr, tests::AGENT, "flow/secret", bad_val);
            assert_eq!(
                (status, body["error"].as_str()),
                (400, Some("value")),
                "{bad_val}"
            );
        }
        for bad_val in [
            r#"{"flow":"discord","field":"token","value":123}"#,
            r#"{"flow":"discord","field":"token","value":true}"#,
            r#"{"flow":"discord","field":"token","value":{}}"#,
            r#"{"flow":"discord","field":"token"}"#,
        ] {
            let (status, body) = post_as(addr, tests::AGENT, "flow/secret", bad_val);
            assert_eq!(
                (status, body["error"].as_str()),
                (400, Some("bad_ask")),
                "{bad_val}"
            );
        }

        let (wake, _) = crate::data::wake_lanes();
        let mut reg = crate::plugin::Registry::new(&wake, None);
        reg.add(Arc::new(UnseatedPlugin), &wake, None);
        let unseated_addr = tests::wire_over(Arc::new(reg));
        let (status, body) = post_as(
            unseated_addr,
            tests::AGENT,
            "flow/secret",
            r#"{"flow":"unseated","field":"key","value":"x"}"#,
        );
        assert_eq!((status, body["error"].as_str()), (404, Some("field")));
    }

    #[test]
    fn expired_caps_far_future_expires_ms() {
        let now = jiff::Timestamp::from_millisecond(1_796_000_000_000).unwrap();
        let now_ms = now.as_millisecond();
        let target = "trading/sim/draft/place";
        let ask = |ms: i64| serde_json::to_vec(&json!({ "expires_ms": ms })).unwrap();

        // Within budget + slack (15 s + 5 s = 20 s) and at exact boundary: admitted.
        assert!(expired(target, &ask(now_ms), now).is_none());
        assert!(expired(target, &ask(now_ms + 15_000), now).is_none());
        assert!(expired(target, &ask(now_ms + 20_000), now).is_none());

        // Past the cap (even 1 ms over, far future, or i64::MAX): 400 bad_ask.
        for ahead in [20_001, 60_000, i64::MAX - now_ms] {
            let reply = expired(target, &ask(now_ms + ahead), now)
                .unwrap_or_else(|| panic!("expected refusal for +{ahead} ms"));
            let body: Value = serde_json::from_slice(&reply.body).unwrap();
            assert_eq!(
                (reply.status, body["error"].as_str()),
                (400, Some("bad_ask")),
                "+{ahead} ms: {body}"
            );
            assert!(
                body["reason"]
                    .as_str()
                    .is_some_and(|r| r.contains("nothing was sent")),
                "{body}"
            );
        }

        // Past deadline: still 409 expired.
        let reply = expired(target, &ask(now_ms - 1), now).expect("past must be refused");
        let body: Value = serde_json::from_slice(&reply.body).unwrap();
        assert_eq!(
            (reply.status, body["error"].as_str()),
            (409, Some("expired"))
        );

        // Non-trading routes are untouched.
        assert!(expired("desks/new", &ask(now_ms + 60_000), now).is_none());
    }
}
