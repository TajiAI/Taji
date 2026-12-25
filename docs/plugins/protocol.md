# `taji-plugin/1`

Source of truth: `schema/taji.json`; `schema_defs_documented` (`engine/crates/taji-docs/tests/docs.rs`) holds this page to it.

One JSON object a line over the process's stdin and stdout, in both directions: `Hello`, `HelloAnswer`, `KernelMessage` (kernel to process; its `load` and `call` go to a compiled-in plugin's worker only) and `PluginMessage`. The kernel ignores a key it does not know in the hello and in an answer, a line with an `id`. An ask holds `ask` and exactly one kind, else `400 unknown_ask`; the bodies of `scan`, `held`, `buy`, `document` and `child` refuse a key they do not know ([Errors](#errors)); and any other line holds exactly one key, or is dropped and logged. A process ignores a key it does not know. A line is 16 MiB at most before its newline.

## The process

A process starts at its first call, or, when its [manifest](manifest.md#process) declares `start = "boot"`, as soon as it is seated, with no call. Its working directory is `$TAJI_PLUGINS/<dir>/`, which holds the manifest and the program; `run[0]` is relative to it, never outside.

Its environment is cleared first, then set:

| Variable | Value | When |
|---|---|---|
| `HOME` | `<state dir>/plugins/<id>/data` | always |
| `TMPDIR` | `<state dir>/plugins/<id>/tmp` | always |
| `TAJI_PLUGIN` | its id | always |
| `HTTPS_PROXY`, `HTTP_PROXY` | `http://127.0.0.1:<port>`, on Linux `http://10.0.2.2:<port>` | `[grants] net.hosts` or `[sign_in]` |
| `https_proxy`, `http_proxy`, `ALL_PROXY`, `all_proxy` | the same | as above, on macOS and Linux |
| `FTP_PROXY`, `ftp_proxy` | the same | as above, on Linux |
| `SSL_CERT_FILE` | `/private/etc/ssl/cert.pem`; for a written Python source, `<its environment>/certifi/cacert.pem` | as above, on macOS; a written Python source on every OS |
| `TAJI_RELAY` | `1`; the relay is on the proxy's listener | `[sign_in]` |
| `TAJI_SITE` | its lock's packages | `[process.python]` with a `lock`, or a written one with packages, `net.hosts` or `[sign_in]` (a source's lock holds `certifi`) |
| `TAJI_CLOCK` | the kernel's [pin](../reference/configuration.md#taji_clock), `<instant>` (frozen) or `<instant>@<unix seconds>` (flowing; a kernel's `@ready` pin, started by `clock/start` or by this spawn, arrives in this form) | a debug kernel run with it |
| `SystemRoot`, `LOCALAPPDATA` | the system's (`LOCALAPPDATA` else `HOME`'s directory) | Windows |
| `PROCESSOR_ARCHITECTURE` | the system's, `AMD64` or `ARM64`; a child's ask may set its own | Windows |
| `USERPROFILE`, `TEMP`, `TMP` | `HOME`'s and `TMPDIR`'s directories | Windows |

There is no `PATH`. stderr is its log, `<state dir>/plugins/<id>/log`. Under Python, fd 1 is too; `taji.send(msg)` sends protocol lines.

Each `[[sidecars]]` row's program runs beside it after its hello. It reads your package (with `runtime = "bun"`, also Taji's Bun) and writes your `data` and `tmp`, and reads nothing else your process does: not `$HOME/../children`, your runtime or the environment laid from your lock. It is given the variables above but for its network: it is behind a proxy of its own to its plugin's `net.hosts` (no proxy variables without them), and is given no `TAJI_RELAY` or `TAJI_SITE`. It runs from `$HOME/sidecars/<name>/` and is ended with the process; a child runs as [its ask](#child) says. Neither speaks this protocol ([Sidecars and children](sidecars.md)).

| Event | Result |
|---|---|
| A first line that is not the hello, or an end before one | off until the next boot |
| Nothing said in the first 30 s | exit |
| A call unanswered in `call_timeout_s` | that call answers `504 timeout`; the process keeps running |
| A call of an `answers = "changes"` verb | answered `202` once sent, it waits up to 30 minutes instead, and settles at its desk's delete; past 8 open, the next is `429 busy` and never sent |
| Ten non-JSON lines in a row | exit |
| A line over 16 MiB | exit |
| A `ping` unanswered in `call_timeout_s` (sent every 10 s while it streams or is a seated `start = "boot"` process; any answer counts) | exit |
| An exit | calls in flight answer `502 plugin_exited` |
| A call after an exit | `502 plugin_exited` naming the seconds left, for 1, 2, 4, then 8 s (doubling per exit in 10 minutes); the first call after the wait (while streaming, or for a seated `start = "boot"` process, the wait's end) restarts it |
| A fifth exit in 10 minutes | off until the next boot |

## Handshake and calls

```mermaid
sequenceDiagram
    participant C as Client
    participant K as Kernel
    participant P as Process
    C->>K: POST /verb/acme/say
    K->>P: spawn, at the first call
    P->>K: Hello
    K->>P: HelloAnswer
    K->>P: {"id": 1, "verb": {route, bindings, args}}
    P->>K: {"id": 1, "ok": answer}
    K->>C: 200, the answer
```

A client's verb starts the process; the process says `Hello` first, the kernel answers, and only then sends the call, whose `id` the process's answer carries back. A later call reuses the running process and skips the handshake.

### `Hello`

The process says it first.

| Key | Type | Meaning |
|---|---|---|
| `hello` | `"taji-plugin/1"` | the protocol |
| `id` | string | equals the manifest's |
| `version` | string | the plugin's version |

### `HelloAnswer`

| Key | Type | Meaning |
|---|---|---|
| `hello` | `"taji-plugin/1"` | the protocol |
| `taji` | string | the contract version the kernel speaks |
| `login` | object or `null`, absent without `[sign_in]` | `{id, label, secrets}`: `id` is `<plugin id>.<16 hex>`, `secrets` a marker (`taji-ref-<32 hex>`) per admitted field, never a value; `null` while unlinked or locked |
| `desks` | array of strings | the ids of the desks the kernel holds as it greets, with a directory or not. Each later move is a `desk` call ([A plugin on each desk](desks.md#how-does-a-plugin-learn-of-desks)) |
| `records` | boolean | whether the kernel keeps desk record folders on this boot (`desk_records`): `false` on a snapshot or stateless boot, where a desk's folder an earlier boot made is not its records, so keep none; the kernel does not enforce it, and `data/` stays writable |
| `replay` | boolean, absent on a live kernel | `true` where the run plays its feeds from fixtures, as fast as the process reads them (`taji plugin check`): no time passes between two batches, so wait for a feed's next batch or its end, never for a clock |

```text
→ {"hello":"taji-plugin/1","id":"acme","version":"0.1.0"}
← {"hello":"taji-plugin/1","taji":"0.4.0","login":{"id":"acme.<16 hex>","label":"…","secrets":{"key":"taji-ref-<32 hex>"}},"desks":[],"records":true}
```

### `KernelMessage`: calls

A call is `{"id": n, <kind>: body}`. The process answers `{"id": n, "ok": …}` or `{"id": n, "refusal": …}` ([Errors](#errors)).

| Kind | Body | Answer `ok` |
|---|---|---|
| `verb` | `{route, bindings, args, by}`: the `[[kernel.verbs]]` route, its `{name}` segments as called, the body, and whose token called (`local`, `agent`, `page` or `sheet`; `page` is Taji's window's page, a plugin's own pane among its callers) | the verb's answer |
| `read` | a `ReadAsk` ([Row shapes](#row-shapes)) | `{"rows": [...]}`; `chains`: `{"rows": [...], "spot"?, "knowable_utc"?}` |
| `subscribe` | `{subs: [SubAsk]}` ([Streams](#streams)) | `{}` |
| `node` | `{path, bindings, query}`: a `[[kernel.nodes]]` path holding `{`, its `{name}` segments and the read's query keys, one call per read Taji does not hold: Taji keeps its answers to the plugin's last 64 reads, by path and query keys, and answers a held read again with no call | the node's value |
| `desk` | `{made}`, `{restored}` or `{deleted}`: a desk's id; sent only while it runs, so it may repeat what its hello listed; a `deleted` first settles its open calls on that desk | `null` |
| `check` | `{}`; sent to a `[sign_in]` plugin only | `{}` |
| `ping` | `{}`; sent every 10 s while it streams a sub or is a seated `start = "boot"` process | anything, a refusal included |
| `load` | `{module, file, source}`; a compiled-in plugin's worker only | `{}` |
| `call` | `{module, lane, name, args, within}`; a compiled-in plugin's worker only | the function's JSON answer; refused `404 no_module`, `429 rate_limited`, `504 timeout` or `500 python` |
| `ended` | `{child, status, why}`: a child this run asked for ended ([below](#ended)) | `null` |

A call of a kind the process does not serve is refused `400 unknown_kind`.

A plugin that declares `[orders]` also hears `park` and `seated` on its strategy lane, and asks `check`, `propose` and the lane's asks; their bodies are in [Strategies](strategies.md#which-lane-trades-it).

### `PluginMessage`: unasked

The process sends these with no top-level `id`; [A plugin on each desk](desks.md) says what each shows. A `field`, `search` or `busy` lasts until the process exits; a `record` until the next, kept across restarts while the plugin is installed. A line off its declarations or past its limit is dropped whole, and logged once. No segment of a `changed` path or an `event` node is empty, `.` or `..`, and neither holds `%` or `\`, which a URL resolves to another path. An `event`'s `title` and `words`, a `search`'s `found` and a `busy` item hold no control character, a new line among them, and no bidi control, since each is shown under its id.

| Key | Body | Meaning |
|---|---|---|
| `set` | `{node, value}` | a declared `[[kernel.nodes]]` path's new value; a path holding `{` takes no `set` |
| `changed` | `{path}` | a path one of its `[[kernel.nodes]]` holding `{` binds (`desk/<id>/<claim>/levels`) moved: Taji drops the reads it keeps at that path and frames `changed <path>` |
| `field` | `{node, key, value}` | a `[[kernel.fields]]` key it declares on `node` (`""` the root, `desk/<id>` a desk's summary), at most 4 KiB as JSON; `null` removes it; a core key wins |
| `event` | `{title, words?, node?, notice?}` | a row in the events log under its id, in a ring of 100 of its own: `title` at most 120 characters, `words` 1,000, `node` under its claims; `notice` toasts it in Taji's window, only under `notices = true`, at most once every 30 s; a row names no account |
| `search` | `{desk, texts, found?}` | replaces its search texts for that desk, scored in `GET /read/desks?q=`, and `found`, shown on the desk's row under its id; at most 16 KiB together |
| `busy` | `{items}` | replaces its items in the root's `busy`, shown `<id>: <item>` after one per open `answers = "changes"` call (its route); at most 8 of 80 characters |
| `record` | `{chains}` | replaces the items (`equity:SPY`) whose whole option chain the recorder holds at each US equities session close, as a watchlist's; at most 64, from a manifest reading `chains`; kept in `<state dir>/plugins/<id>/record.json`, so the next boot holds them before the plugin is called, counted while the plugin is on and gone with its removal |
| `push` | `{sub, rows}` | rows of a sub ([Streams](#streams)) |
| `orders` | `{sub, events}` | order events of a by-order `depth` sub ([`OrderEvent`](#orderevent)) |
| `end` | `{sub, status, reason}` | a sub is over |
| `shut` | `{sub, reason}` | a sub publishes nothing now |
| `ask` | `{"ask": n, <kind>: body}` | a read of the hub, `get`, `stream`, `unsubscribe`, `scan` or `held`, a purchase, `buy`, a read of a desk's `document`, or a `child`; `n` is the process's own counter |
| `more` | `{scan, credit}` | more frames for an open scan, at most 16 outstanding |
| `stop` | `{scan}` | ends an open scan; its end follows |

### Asks

An ask is answered `{"ask": n, "ok": …}` or `{"ask": n, "refusal": …}`. [History and purchases](data.md) says when a plugin reads and when it buys. Keep reading stdin while an ask waits: the kernel may call your `read`. Eight asks may wait; a ninth drops unanswered, and nine dropped in a row stop the process.

**`get`**: `{"ask": n, "get": {"product", "query", "rows"?}}` is `GET /get/<product>?<query>`. A `get` of `bars` or `chains` reads the store alone (`store_only=1` is added): a span it does not hold is `409 fetch_first`, and the plugin fills it only by a `buy`; a read by you, your agent or a chart fills it too. While Taji is reading one of the plugin's figures (a read of its node or product still open, or a live subscription to its product held), the same `get` or `stream` reads as the wire's does, so a span a free source holds is filled; a priced span stays `409 fetch_first`, and a `buy`.

| `rows` | `ok` |
|---|---|
| absent or `false` | `{"status", "content_type", "body_b64"}`: the reply's body, base64; an Arrow IPC stream for rows, JSON where `content_type` says so |
| `true` | `{"rows", "knowable_utc", "spot"?, "scope"?, "cursor"?, "provider"?, "sampled"?, "delay_s"?}`: Arrow decoded, one object a row keyed by column name, `cursor` present where the page is clamped (`rows` are not the whole answer; `query` `cursor=<id>` reads the next page of a `trades` read), `provider` the word of the provider that served the answer's one item, `sampled: true` where a `trades` answer's provider serves that item's class a conflated sample of the tape, not every print (absent otherwise), `delay_s` the seconds late a `chains` answer runs where the kernel marks its feed delayed (Yahoo's; absent otherwise); a JSON reply is refused `400 bad_ask` |

Python's and TypeScript's `await p.get(product, query)` send no `rows` and answer the first form, and with `rows=True` (Python) or `{ rows: true }` (TypeScript) the second; `taji-sdk`'s `Cx::get` sends `rows: true` and says `cursor`, `provider`, `sampled` and `delay_s` as the `Batch` fields of those names.

**`stream`**: `{"ask": n, "stream": {"product", "query"}}`. `chains`, `depth` and `trades` stream, granted and queried as a `get` (an equity's `trades` or `depth` naming no `session` reads `24h`, every print and book; name one to narrow it). Answered `{"ask": n, "ok": {"feed": n}}`; 32 feeds may be open. A feed's frames follow.

**`unsubscribe`**: `{"ask": n, "unsubscribe": {"feed": m}}`. Answered `ok {}`; no frame of the feed follows.

An `end` frame, an `unsubscribe` or your exit closes a feed.

**`scan`**: `{"ask": n, "scan": {"product", "symbols", "at", "from"?, "timeframe"?, "adjustment"?, "session"?, "words"?, "provider"?, "limit"?, "credit"}}` reads the store's history of `bars`, `chains`, `series` or `news` (pinned to a provider) across `symbols` as of `at` (epoch seconds): every row read was knowable by `at`. It fetches and buys nothing, so `provider` may pin any provider's word, granted or not; the product must be one `[grants] reads` names. `from` is at most `at`, and a scan names no `to`. `limit` is rows a page, a symbol. Answered `{"ask": n, "ok": {"scan": n}}`; its frames follow, then its end.

- `credit`, 1 to 16, is the frames Taji may send before you send `{"more": {"scan": n, "credit"}}`; at most 16 are outstanding, and a `more` past that is clamped. Taji holds at most 16 of a scan's frames unwritten to your stdin, so a scan you do not read waits.
- A frame is `{"scan", "seq", "symbol", "knowable_utc", "rows"}`: `seq` counts the scan's frames from 1, `knowable_utc` is `at`, and `rows` a part's rows as a `get` with `rows: true` answers them (a `series:` row `{t, knowable_utc, <column>…}`), at most 512 KiB a frame but a row alone; a part's rows may span frames. A frame names no dataset version.
- The end is `{"scan", "end", "missing"}`: `end` is `null` once every symbol is read or after your `{"stop": {"scan": n}}`, else the refusal that ended it; `missing` is the wire's entry for each symbol the store does not hold over the span (for a `series:` scan, only a name or version not registered). Nothing of the scan follows its end.
- 4 scans may be open; your exit drops them unframed. An open scan holds none of the eight ask places.

```text
→ {"ask":6,"scan":{"product":"chains","symbols":["equity:SPY","equity:QQQ"],"at":1791470000,"from":1791000000,"credit":2}}
← {"ask":6,"ok":{"scan":6}}
← {"scan":6,"seq":1,"symbol":"equity:SPY","knowable_utc":1791470000,"rows":[{…},{…}]}
← {"scan":6,"seq":2,"symbol":"equity:SPY","knowable_utc":1791470000,"rows":[{…}]}
→ {"more":{"scan":6,"credit":16}}
← {"scan":6,"end":null,"missing":[{"product":"chains","symbol":"equity:QQQ","timeframe":null,"error":{…},"status":409}]}
```

A scan ends with a refusal in `end`:

| `end` | When |
|---|---|
| `409 moving` | a write raced each of a page's three reads: scan again |
| `500 unstamped` | a page whose datasets cannot be named from it and its ask (a composed bars part whose member's basis only held corporate actions name) |
| `409 columns` | a `series:` column named `t` or `knowable_utc`, a row's own keys |
| `413 too_large` | a row over 16 MiB as one line |
| `400 bad_ask` | a later symbol's read off its shape (the first symbol's is the ask's refusal) |
| `502 bad_reply` | a part's rows Taji could not decode |

**`held`**: `{"ask": n, "held": {"product", "symbols"?}}` lists what the store holds of `bars`, `chains` or `series`, the product one `[grants] reads` names; like a scan it fetches nothing, so every provider's series are listed. `symbols` are items as a scan's (`series:<name>`, or `series:<name>@<N>` for one version); absent, every one held. Answered `{"ask": n, "ok": {"rows": […]}}`, a row a held series: `GET /held`'s entry (`product`, `provider`, `symbol`, `timeframe`, `adjustment`, `spans` of `{from, to, session}`, `rows`), a chain's spans one a New York day, a `series` registration's `symbol` `series:<name>@<N>` with `provider`, `timeframe` and `adjustment` `null` and one span from its first row through its last. Each row names its `dataset`, the store's id for the series. A row names no dataset version.

```text
→ {"ask":7,"held":{"product":"chains","symbols":["equity:SPY"]}}
← {"ask":7,"ok":{"rows":[{"dataset":"chains:alpaca:equity:SPY","product":"chains","provider":"alpaca","symbol":"equity:SPY","timeframe":null,"adjustment":"raw","spans":[{"from":1791432000,"to":1791518400,"session":null}],"rows":2}]}}
```

**`buy`**: `{"ask": n, "buy": {"call", "product", "query", "dry_run"?}}` buys `product` as `POST /fetch` does, `query` its other words (`symbols`, `timeframe`, `from`, `to`, …) and `dry_run: true` the quote alone, reserving nothing. A chain is bought as of now: `/fetch` drops a chain's `from`, `to` and `at`. A buy, a quote included, runs only while `call`, the `id` of one of your `verb` calls, is still open and bound to a desk: that desk is the fetch's `desk_id`, and the pull names your id and it. It is held to the budget you are given by hand in Taji's window, which starts at $0, and to the device's. `product` is one `[grants] reads` names, pinning no provider but your own source. Answered `{"ask": n, "ok": {"fetched": …}}`, `/fetch`'s answer, or an Arrow answer's rows as a `get` with `rows: true` reads them, once every store write it made has landed, so a `scan` after it reads what it bought. Taji frames `changed plugins` once it has answered a buy that is no quote.

```text
← {"id":12,"verb":{"route":"desk/{desk}/levels/backfill","bindings":{"desk":"D1"},"args":{},"by":"agent"}}
→ {"ask":8,"buy":{"call":12,"product":"bars","query":{"symbols":"future:ESZ26","timeframe":"1m","from":1789479060,"to":1789482660},"dry_run":true}}
← {"ask":8,"ok":{"fetched":{"provider":"databento","cost_usd":"0.25","budget_usd":"10","spent_usd":"0",…}}}
```

**`document`**: `{"ask": n, "document": {"desk", "name"}}` reads one file of a desk's documents, where your `[grants] desks` names `documents`. `name` is the file's name as the desk lists it, never a path, and the file is 1 MiB at most. Answered `{"ask": n, "ok": {"name", "sha256", "bytes_b64"}}`: its bytes in base64 and their SHA-256 in lowercase hex.

```text
→ {"ask":9,"document":{"desk":"019b2a6e-4c1d-7f00-8a3e-5d2c1b0a9f87","name":"watch.md"}}
← {"ask":9,"ok":{"name":"watch.md","sha256":"9f2c…","bytes_b64":"U1BZClFRUQo="}}
```

**`child`**: a program started for you in the sandbox, where your manifest declares `[process.children]` ([below](#children)).

```text
→ {"ask":4,"stream":{"product":"trades","query":"symbols=equity:SPY"}}
← {"ask":4,"ok":{"feed":4}}
← {"feed":4,"seq":1,"knowable_utc":1764500060,"knowable_ms":1764500060123,"rows":[{…},{…},{…}]}
← {"feed":4,"gap":{"from_seq":4,"to_seq":6}}
← {"feed":4,"end":{"status":403,"error":"plan","reason":"…"}}
→ {"ask":5,"unsubscribe":{"feed":4}}
← {"ask":5,"ok":{}}
```

### Feed frames

| Frame | Keys | Meaning |
|---|---|---|
| rows | `feed`, `seq`, `knowable_utc`, `knowable_ms` (epoch ms), `rows`; `symbol` (a `depth` frame: its book), `spot`, `scope` (a `depth` book's `{"levels", "venues"}`, as `GET /get/depth` states it, its own symbol's), `provider`, `sampled` (a `trades` frame: one provider's prints, a new frame where the provider changes), `delay_s` (a `chains` frame off a delayed feed) | `rows`, `spot`, `scope`, `provider`, `sampled` and `delay_s` as a `get` with `rows: true` answers them |
| `gap` | `feed`, `gap: {from_seq, to_seq}` | `trades` rows Taji could not hold; their numbers are taken |
| `shut` | `feed`, `knowable_ms`, `knowable_utc`, `shut: {symbol, reason}`; no `seq` | a `depth` symbol's book is gone, the feed open |
| `end` | `feed`, `end: {status, error, reason}` | the feed is over; nothing follows |

A frame waits until you have read the one before it; Taji drops none.

| Product | `seq` | `every` (seconds to the millisecond) |
|---|---|---|
| `chains` | counts frames from 1, never a `gap` | 1 to 3600, default 60 |
| `depth` | counts frames from 1 | 0.1 to 3600; absent: a frame per book update |
| `trades` | numbers a frame's first row, from 1 | refused: `trades` is lossless |

`every` out of range is refused `400 bad_ask` with ``every is seconds to the millisecond, 0.1 to 3600 on depth, 1 to 3600 on chains: not `<raw>` ``.

**`chains`** frames at most one snapshot for each `every` cell of UTC. A cell's frame goes out once Taji holds every underlying's spot, or at the cell's close without it; later updates of a cell fold into the next frame. `spot` is the underlying's price, stated only when the feed has one underlying and Taji holds its spot.

**`trades`** is lossless. A `gap` before the next frame names the rows Taji could not hold.

**`depth`** takes `ticks` and `levels`, each 1 to 1000, as `GET /get/depth` does: `ticks` sums orders by price onto rows that are multiples of `step`; `levels` keeps each side's best rows. `extended=1` (the Rust SDK's `Query<Depth>::extended()`), with `every` and `ticks`, keeps each level that left a full side's window, at its last size and `confirmed` until the book restates it, crosses it, `KEPT_NS` (10 min) passes, the book is lost or its symbol shuts; without it a level that left is a row of size 0. It is `400 bad_ask` without `every` and `ticks`, and on a polled source. `by_order=1` (the SDK's `.by_order()`) asks for a book Taji builds order by order, off the first provider that sends one; a provider that does not is passed over (`builds no <class> book by order`), and with none the feed is refused. `composite=1` (the SDK's `.composite()`, crypto alone) sums the live book of every provider the hub routes the item's `depth` to into one, at most a frame each 100 ms: its rows carry `venues` and `missing`, and no `scope`; with `provider`, `by_order=1` or `extended=1`, or on another class, it is `400 bad_ask`. Without `ticks`, rows go as sent and `step` is null, `peak` too unless the book is built by order: such a book carries, after each side's live rows, the levels emptied since its last frame at `size` 0, each row's `peak` its largest size since that frame. A frame is one symbol's book, named in `symbol`.

| With | A frame |
|---|---|
| `every` | goes out at each close of the UTC grid for every known symbol (a book seen since open or its last `shut`), unchanged ones too; `knowable_ms` and each row's `ts_init` are the close. A book on another tick grid closes its symbol's slice at once. With `ticks` too, it holds every row seen in the slice: live rows first, best first, `level` 0 up, then rows pulled meanwhile (`size` 0) by price, each with its `peak`, its largest `size` in the slice. Taji keeps one closed slice waiting, so a slower reader loses whole slices, never one symbol's |
| no `every` | goes out per book at its receipt, `peak` null; a newer book replaces its symbol's unsent one |

A lapsed book does not end a `depth` feed. Taji frames the symbol's open slice, then sends a `shut` frame, drops the book and reopens the symbol after 1 s, doubling to 60 s, until a book comes. On `shut` push nothing and send `{"shut": {"sub", "reason"}}` (`Sub::shut` in the Rust SDK); the next row resumes.

Where no linked source streams the product, Taji reads now at open and at each multiple of `every` (60 s for `depth` without one); a `chains` read is the store's alone (`store_only=1`, as a `get` of it), so a chain the store does not hold today, on a day the market is shut too, ends the feed `409 fetch_first`. A `depth` `every` under 1 s is then refused `400 bad_ask`. A cell whose read answers 408, 429 or a 5xx other than 501 is skipped, and the third such cell in a row ends the feed; any other refusal ends it. A `chains` stream begun while Taji is reading one of the plugin's figures reads the chain now instead, which a free source fills.

## Row shapes

A `read` call carries a `ReadAsk`; every key but `bodies` is present.

| Key | Type | Meaning |
|---|---|---|
| `source` | string | the `[[sources]]` id asked |
| `product` | string | the product |
| `class` | string | the instrument class |
| `asked` | string or `null` | the item's key; `null` where the read names no item |
| `from` | integer or `null` | UTC seconds, inclusive; `null` open |
| `to` | integer or `null` | UTC seconds, exclusive; `null` open |
| `limit` | integer or `null` | the most rows asked; `null` no limit |
| `words` | object of strings | the product's other words, as asked |
| `bodies` | object of strings, optional | recorded vendor response bodies, keyed by file name; sent by the expected-answer check alone, absent in live reads |

```text
← {"id":7,"read":{"source":"acme","product":"acme.levels","class":"index","asked":"$TOY","from":1704067200,"to":1706832000,"limit":null,"words":{}}}
→ {"id":7,"ok":{"rows":[{"ts_utc":1704153600,"price":"20.25","size":100.0}]}}
```

`asked` is the item's canonical uppercase key:

| Class | `asked` |
|---|---|
| `equity` | the symbol (`SPY`) |
| `index` | the symbol with `$` (`$TOY`, even for `index:TOY`) |
| `future` | `<ROOT><M><yy>` (`ESZ26`) |
| `option` | OCC |
| `future_option` | `<contract>` |
| `crypto`, `forex` | `BASE/QUOTE` |

On `chains`, `asked` is the underlying's key. Answer rows in `[from, to)`, never in your product's `history`.

A row off its `$def` refuses the answer, naming the row (`row <i>: <why>`). A decimal below is a string.

### `IndexDailyRow`

A day of one index, read at `index_daily`. The hub stores `index_daily` and `bars` answers.

| Key | Type | Meaning |
|---|---|---|
| `symbol` | string | equals `asked` |
| `ts_utc` | integer | the date's 00:00 UTC, seconds |
| `open`, `high`, `low` | decimal or `null` | `null` where the index states none |
| `close` | decimal | |
| `knowable_utc` | integer | UTC seconds from which the row is known |

### `BarRow`

A `bars` read (`words`: `timeframe`, `session`, `adjustment`) and a `bars` push. Rows are closed bars on the grid: `ts_utc` a whole second at `1s`, a whole minute at `1m`, a trading day's 00:00 UTC at `D`; ascending inside `[from, to)` without a duplicate. A row off the grid or out of order refuses the answer.

| Key | Type | Meaning |
|---|---|---|
| `ts_utc` | integer | the bar's open, UTC seconds |
| `open`, `high`, `low`, `close` | decimal | |
| `volume` | decimal or `null`, never negative | `null` where the vendor states none, held as 0 |
| `vwap` | decimal or `null` | `null` where the vendor gives none |
| `trade_count` | decimal or `null`, never negative | `null` where the vendor gives none |
| `closed` | boolean | a pushed row: `false` while the bar forms (the next push of its `ts_utc` replaces it); absent or `true` once final. A read answers final bars only |

Declare `bars = { timeframes = [...] }` on the source, a subset of `1s`, `1m` and `D`: the hub folds 2s to 59s from `1s` and 5m, 30m, 1h and 4h from `1m`, never minutes from `1s`; an undeclared timeframe is never asked.

### `QuoteRow` and `TradeRow`

A `quotes` read at `now` answers at most one `QuoteRow` (book top) and one `TradeRow` (last print). A row with a `price` is the `TradeRow`. The kernel sets symbol, class, provider and receipt time.

| `QuoteRow` key | Type | Meaning |
|---|---|---|
| `bid_price`, `ask_price` | decimal or `null` | `null` where the vendor gives none |
| `bid_size`, `ask_size` | decimal or `null`, never negative | |
| `ts_event` | string or `null` | the vendor's stamp, UTC nanoseconds |
| `delayed` | boolean or `null` | whether the vendor says the row is delayed |
| `halted` | boolean or `null` | whether the vendor says the item is halted |
| `session` | `pre`, `regular`, `post`, `24h` or `null` | the session the vendor says the quote is of |

| `TradeRow` key | Type | Meaning |
|---|---|---|
| `price` | decimal | required |
| `size` | decimal or `null`, never negative | |
| `exchange` | string or `null` | an ISO 10383 MIC, only where the vendor states one |
| `conditions` | array of strings | the vendor's condition codes as text |
| `ts_event` | string or `null` | the vendor's stamp, UTC nanoseconds |
| `delayed` | boolean or `null` | whether the vendor says the row is delayed |
| `aggressor` | `buy`, `sell` or `null` | the side that initiated the print, only where the vendor states it; never a tick-rule estimate |
| `off_exchange` | boolean or `null` | `true` reported to a FINRA facility (TRF, ADF, ORF), `false` an exchange print |

### `DepthRow`

A `depth` read at `now` answers the whole book, one row a level of a side; send no `symbol`. A `depth` push is the whole book too.

| Key | Type | Meaning |
|---|---|---|
| `side` | `bid` or `ask` | required |
| `level` | integer | 0 the best; required |
| `price` | decimal | required |
| `size` | decimal or `null`, never negative | |
| `count` | integer or `null` | orders at the level |
| `ts_event` | string or `null` | the vendor's stamp, UTC nanoseconds |

### `OrderEvent`

One event of a by-order book, as its venue states it, in an `orders` message. Taji folds a sub's events into one book and serves it as whole `depth` batches, with `largest`, `oldest`, `refilled` and `suspect`. A key is absent or a value, never `null`; a key its action does not read is ignored; any other key is refused.

| Key | Type | Meaning |
|---|---|---|
| `action` | `clear`, `gap`, `add`, `modify`, `reduce`, `remove`, `fill` or `nothing` | required. `clear`: every order of the item is gone, a snapshot follows; `gap`: events before this one may be missing; `add`: a new resting order; `modify`: the order's price and size are now these, an unknown id an `add`; `reduce`: size leaves the order, at zero it is gone; `remove`: the whole order is gone; `fill`: size of the order traded, the book changing by the `reduce`, `remove` or `modify` that follows; `nothing`: no change, sent only to carry `last` |
| `ts_event` | string | required: the venue's stamp, UTC nanoseconds |
| `order_id` | string | an unsigned 64-bit integer, a string because a JSON number is not exact past 2^53; required on `add`, `modify`, `reduce`, `remove`, `fill` |
| `side` | `bid` or `ask` | required on `add`, `modify` |
| `price` | decimal | above zero; required on `add`, `modify` |
| `size` | decimal | never negative; required on `add` (its size), `modify` (its new size), `reduce` (the size removed), `fill` (the size traded) |
| `last` | boolean | absent is `false`: the book is whole once this event is applied |

The manifest's read row says `by_order = true` ([manifest](manifest.md#sourcesreads)); a source that does sends `orders` and never `push` on that class's `depth` subs. The five rules of a by-order feed (a session opens with `clear` and a snapshot, `gap` on any break, `fill` before the change it causes) are [`provider.md`'s](provider.md#send-a-by-order-book), as for a compiled-in provider.

Taji checks each event's shape, that a sub's first event of a run is `clear`, and at most 128 events a message. A violation lapses that sub alone, as an off-schema `push` does, with `<plugin> sent an order event off its schema: <why>`, `<plugin> sent order events on a sub it does not read by order`, `<plugin> sent <n> order events in one message, over its 128` or `<plugin> pushed depth rows on a sub it reads by order: send orders`. When the process exits, Taji sends the book a `gap` for it, and the next run opens with `clear` again.

Taji applies a message's events to the book before it takes the process's next line, and drops none. A slow book stops that read, the process blocks writing to stdout, and its calls' answers queue behind its events, so a call may answer `504` and an unanswered ping ends the run. One stalled book holds every sub of that process.

```text
→ {"orders":{"sub":3,"events":[{"action":"clear","ts_event":"1731400000000000000"}]}}
→ {"orders":{"sub":3,"events":[{"action":"add","ts_event":"1731400000000000001","order_id":"7","side":"bid","price":"4998.50","size":"12","last":true}]}}
→ {"orders":{"sub":3,"events":[{"action":"fill","ts_event":"1731400001000000000","order_id":"7","size":"5"},{"action":"reduce","ts_event":"1731400001000000000","order_id":"7","size":"5"}]}}
```

### `ChainRow`

A `chains` read (`class` `option`, `asked` the underlying, `words` the ask's chain words) answers `{"rows": [ChainRow], "spot": "187.20", "knowable_utc": 1764500040}`, the optional `spot` the underlying's price and the optional `knowable_utc` the second the snapshot is as of (a recording's replay dates it; absent, the moment Taji read it). A `ChainRow` states only the vendor's figures; the kernel derives the rest. A `contract` not an option of the underlying refuses the answer.

| Key | Type | Meaning |
|---|---|---|
| `contract` | string | required; an OCC symbol of the underlying |
| `bid`, `ask`, `last`, `iv`, `delta`, `gamma`, `theta`, `vega`, `rho` | decimal or `null` | `null` where the vendor gives none |
| `volume`, `open_interest` | integer or `null`, never negative | |
| `tradable` | boolean or `null` | |
| `ts` | string or `null` | the vendor's stamp, UTC nanoseconds |

### `EarningsRow`

An `earnings` read (`class` `equity`, `asked` the symbol) answers `{"rows": [EarningsRow]}`, read at `history` and keyed by `ts_utc`. A row states only what the vendor states, its own `eps_surprise`, `eps_surprise_pct`, `revenue_surprise` and `revenue_surprise_pct` among it: the kernel works out the ones left out. The kernel adds `item`, `name`, `primary`, `provider`, `revenue_estimate_provider` and `revenue_actual_provider`; a row that states any of them refuses the answer.

| Key | Type | Meaning |
|---|---|---|
| `symbol` | string | equals `asked` |
| `ts_utc` | integer | `report_date`'s 00:00 UTC, seconds |
| `report_date` | string | the report's New York date, `YYYY-MM-DD` |
| `knowable_utc` | integer, at least 1 | UTC seconds from which the row is known: a scheduled report's announcement, a reported one's release |
| `timing` | `"bmo"`, `"amc"` or `null` | before the open or after the close |
| `fiscal_year` | integer or `null` | the fiscal year the quarter belongs to |
| `fiscal_period` | `"Q1"` to `"Q4"` or `null` | the fiscal quarter |
| `eps_estimate`, `eps_actual` | decimal or `null` | the consensus and the reported EPS; `eps_actual` is `null` until reported |
| `revenue_estimate`, `revenue_actual` | decimal or `null` | whole US dollars |
| `verified` | boolean or `null` | `false`: the date is tentative |

```text
← {"id":8,"read":{"source":"acme","product":"earnings","class":"equity","asked":"TOY","from":null,"to":null,"limit":null,"words":{}}}
→ {"id":8,"ok":{"rows":[{"symbol":"TOY","ts_utc":1706140800,"report_date":"2024-01-25","knowable_utc":1706216700,"timing":"amc","fiscal_year":2023,"fiscal_period":"Q4","eps_estimate":"2.00","eps_actual":"2.10"}]}}
```

### `Column` and `ProductRow`

A `[[products]]` row is the product `<id>.<name>`, served by your `[[sources]]` alone, read as `GET /get/<id>.<name>` and streamed on `/ws/market`. A `ProductRow` is an object of exactly its `Column`s; a row with another key is refused by row and key.

| `Column` key | Type | Meaning |
|---|---|---|
| `name` | string, `^[a-z0-9_]+$` | the key in each row |
| `type` | `string`, `int`, `float`, `decimal`, `bool`, `date`, `list<float>`, `list<decimal>`, `list<int>` | its JSON form in a row |
| `nullable` | boolean, default `false` | whether a row may hold `null`; else `null` or absent is refused |
| `unit` | `price`, `usd`, `shares`, `contracts`, `ratio`, `percent`, `count` | what its numbers count; not on `string`, `bool` or `date` |
| `estimated` | boolean, default `false` | computed under the product's model, not observed |
| `doc` | string | one sentence on what it holds |

| `type` | In a row | As Arrow |
|---|---|---|
| `string` | a JSON string | |
| `int` | an integer, never a string or a fraction | `Int64` |
| `float` | a number | `Float64` |
| `decimal` | a decimal string, never a number | `Decimal128(38, 10)` |
| `bool` | a boolean | |
| `date` | `YYYY-MM-DD` | |
| `list<float>`, `list<decimal>`, `list<int>` | an array of that item's form, items never `null` | |

At `history` a product declares `ts_utc`, a non-nullable `int` of epoch seconds. The kernel adds `knowable_utc`, `recorded`, `version` and `stated`; `at=` cuts on `knowable_utc`.

- A pushed row's `knowable_utc` is its receipt, and it is final at its instant unless `marks`.
- A `history` row of a plugin holding `net.hosts` or `[sign_in]` is knowable at the instant it states, its `ts_utc`, never earlier than its inputs and never later than the answer's receipt, and reads `stated: true`; every other row reads `stated: false`.
- Any other `history` row's is the latest of its `ts_utc` and when Taji had each input at or before it, or the answer's receipt where its call read no input. An input is a row of a `get` of its own call (a `get` whose `symbols` name the item of a call open then is that call's; one naming no open call's item, every open call's), timed as its hub product states it; an answer with no such rows counts at its own stamp. A row reads no input after its instant. A bar is knowable at its close.
- `store` records rows, pushed or answered, per item and words, not version, asking `history` only for unrecorded spans, or for the whole span under `refresh`.
- `words` take no [reserved](manifest.md) name.

## Streams

A `subscribe` call is every sub to stream now, replacing the last set (empty ends all), and is resent unchanged after each start. It is answered `ok {}` once taken.

### `SubAsk`

| Key | Type | Meaning |
|---|---|---|
| `sub` | integer, 1 or more | the kernel's id of the sub, kept across a restart; `push`, `end` and `shut` name it |
| `source` | string | the `[[sources]]` id asked |
| `product` | `bars`, `quotes`, `depth`, `trades` or `<id>.<name>` | one of its own `[[products]]` |
| `class` | string | the instrument class |
| `asked` | string | the item's key (`$TOY`) |
| `words` | object of strings | a bars sub's `timeframe`; absent where it has none |

```text
← {"id":8,"subscribe":{"subs":[{"sub":3,"source":"acme","product":"acme.levels","class":"index","asked":"$TOY"}]}}
→ {"id":8,"ok":{}}
→ {"push":{"sub":3,"rows":[{"ts_utc":1731400000,"price":"20.25","size":100.0}]}}
```

### `push`, `orders`, `end`, `shut`

| Message | Rule |
|---|---|
| `{"push": {"sub", "rows"}}` | at most 128 rows of its sub's item; more ends the sub. A row is a `QuoteRow`, `TradeRow`, `BarRow` or `DepthRow` for `quotes`, `trades`, `bars` or `depth` (one push the whole book, except on a by-order sub, which takes `orders` and lapses on a `push`), else your product's row. A bars sub's forming bar is pushed `closed: false` as it moves, then `closed: true` |
| `{"orders": {"sub", "events"}}` | at most 128 [`OrderEvent`](#orderevent)s of its sub's item, in order, on a `depth` sub of a class its source reads `by_order`; Taji never sends one to a plugin |
| `{"end": {"sub", "status", "reason"}}` | ends the sub: 400 and 404 the ask's doing, 403 the plan does not stream it, any other lapsed |
| `{"shut": {"sub", "reason"}}` | nothing publishes now (its hours); the next row resumes |

## Sign-in and the relay

`[sign_in]` needs `[process]` and exactly one `[[sources]]` row, its `id` the manifest's. The process never holds a value: `login.secrets` holds a marker (`taji-ref-<32 hex>`) per field (`key`; or, for `oauth`, `client_id`, `client_secret`, `refresh_token`); `login` is `null` while unlinked or locked. A changed login restarts the process, with a new hello and its open subs resent.

Send a request needing a secret through the relay, at `HTTP_PROXY`'s `host:port` (`<relay>`), its marker in place of the value (header, query, body):

| Request | Reaches |
|---|---|
| `<METHOD> http://<relay>/http/<host>[:port]/<path>` | https to a name; http to a loopback `ip:port` in `hosts` |
| `GET http://<relay>/ws/<host>[:port]/<path>[?query]` | a websocket. A marker in its query is swapped form-encoded, in a text message raw (JSON-escaped when the message is JSON), in a binary one only when the message is one msgpack value |

A marker passes in a `GET`, a websocket, a `POST` to a `seal` url, or any method under a `posts` prefix, toward `hosts` only; else a 403 names the line to add. Answers return markers for values.

| Behaviour | Rule |
|---|---|
| An answer, chunked or server-sent events alike | relayed as it arrives, with no size cap or idle cut, until you close |
| A websocket | the relay pings the vendor every 10 s and closes both legs with 1001 after 30 s with no vendor frame (pongs count); it answers your pings itself |
| A `seal` url's JSON answer | read whole; the fields at its pointers (`"/access_token"`) move into the login and reach you as markers; a pointer may not end in a field the user types |
| Caps | 8 requests awaiting an answer's head, 30 s to it; a request body 8 MiB, sent with `content-length`; a `seal` answer 8 MiB; 8 sockets of 1 MiB messages |

A vendor's client library runs unmodified with base URL `http://<relay>/http/<host>`, stream URL `ws://<relay>/ws/<host><path>`, and the markers as credentials. It reaches the relay directly, via `HTTP_PROXY`, or `CONNECT` (Python `websockets` for `ws://`). No CA is needed: your leg is plain HTTP to the kernel; the kernel checks the vendor's certificate. Libraries forcing `https`/`wss` or non-string credentials cannot.

`{"id": n, "check": {}}` asks one authenticated read: answer `ok {}`. OAuth: you refresh, `POST`ing your markers to `token` (a `seal` url); its 400 or 401 unlinks: you restart with `login: null`, reads answer `422 not_linked`, `data.<id>.expired` is true until a new sign-in.

## Children

A process whose manifest declares [`[process.children]`](manifest.md#process) asks the kernel to start a child: a program of its package, run once in the sandbox, capped at its plugin's grants, at lowered priority ([Sidecars and children](sidecars.md)).

### `child`

`{"ask": n, "child": {"argv", "read"?, "write"?, "env"?, "net"}}`

| Key | Type | Meaning |
|---|---|---|
| `argv` | string list, at least one | `argv[0]` the program, `code/<path>` (in your package) or `data/<path>` (in your `HOME`); the rest its arguments |
| `read` | string list | more it reads, each `code/<path>` or `data/<path>` |
| `write` | string list | more it writes, each `data/<path>` |
| `env` | object of strings | variables it is given, each a name `[process.children] env` declares |
| `net` | `"parent"` or `"none"` | `parent`: a proxy of its own to your `[grants] net.hosts`, with no relay; `none`: no network |

Each path is relative and inside its root. A `data/` entry grants the whole of your `data`, never that path alone: read-only in `argv[0]` or `read`, read-write in `write`. Without one the child reads your package and its own directory and writes its own directory alone. That directory is its working directory, its `HOME` and its `TMPDIR`; `PATH` is `/usr/bin:/bin` and `TAJI_PLUGIN` names your plugin. It is also given the names its ask's `env` sets, with `net: "parent"` its proxy's variables, and `TAJI_CLOCK` and Windows' names where the table above gives them; never `TAJI_RELAY` or `TAJI_SITE`, and it reads neither your runtime nor the environment laid from your lock.

Answered once it runs: `{"ask": n, "ok": {"child": "<k>", "dir": "../children/<k>", "sockets": "<rel>"}}`, `child` its name, counting from 1 and never handed out again, `dir` its directory relative to your `HOME`, and `sockets` where you reach the sockets it binds there, relative to your `HOME`. It reports to you over a socket it binds in its directory: connect to `$HOME/<sockets>/<name>`. Off macOS `sockets` is `dir`. On macOS it is `../tmp/children/<k>`, in your `tmp`: Seatbelt denies your connect under your read-only grant of `children`, which stays read-only because a write grant would let you swap it for a link that redirects your child's grants, so the kernel mirrors there each socket the child binds, its first 8 named `[A-Za-z0-9_-][A-Za-z0-9._-]{0,31}`, within 100 ms, and relays each connection, 16 at once. A relayed connection passes no file descriptor, its peer credentials name the kernel, and it is closed with no byte moved unless the socket's process is in the child's process group: a socket is reached while the process that last bound or listened on it is alive there, so one whose binder exited, leaving it to another process, is refused unless that process calls `listen` on it again. Its stdout and stderr are its log, `<state dir>/plugins/<id>/run/child-<k>.log`.

A child is never started again. It ends on its own, past 4 GiB of physical footprint over its process tree, or past your children's 8 GiB together, the newest first; none of these counts against your process. When the run that asked it ends, the child is ended too (its stdin closed, 10 s, then its process group killed), its log reading `parent ended`, and no run is told.

```text
→ {"ask":3,"child":{"argv":["code/tool","scan"],"read":[],"write":[],"env":{},"net":"none"}}
← {"ask":3,"ok":{"child":"1","dir":"../children/1","sockets":"../children/1"}}
← {"id":9,"ended":{"child":"1","status":0,"why":null}}
→ {"id":9,"ok":null}
```

### `ended`

`{"id": n, "ended": {"child", "status", "why"}}`, a call, sent once a child's ask has been answered and the child has ended. `status` is its exit code, `null` where a signal ended it; `why` is `null`, or the ceiling's sentence where a ceiling ended it (`ceiling: memory 4.3 GiB past 4 GiB`, `ceiling: children's memory past 8 GiB`). Answer `{"id": n, "ok": null}`.

## Errors

A refusal is `{"refusal": {"status", "error", "reason"}}`: `status` 400-599, `error` `^[a-z_]+$`, `reason` a sentence. A throw's refusal may add `at`, `{"file", "line", "column"}`: where your code threw, the innermost frame in your plugin's own files, `file` a `/`-separated path inside its directory, line and column from 1. Taji's Python and TypeScript SDKs add it to their `500 python` and `500 typescript`. An answer neither `ok` nor such a refusal, or refusing in a word only Taji says (`plugin_exited`, `plugin_disabled`, `timeout`, `bad_answer`), reaches the caller as `502 bad_answer`.

A process refuses a call with:

| Refusal | When |
|---|---|
| `400 unknown_kind` | a kind it does not serve |
| `404 not_listed` | a `read` of an item it does not serve |
| `400 bad_ask` | a `read` it cannot take |
| `401`, `403` | a `check` the vendor refused (other statuses: unreachable) |
| any other | a vendor error, as is a row off its shape (`row <i>: <why>`) |

A process's caller is refused `403 plugin_disabled` while it is off (The process; a failed sandbox) and `422 not_linked` (a `[sign_in]` plugin with no login).

The kernel refuses an `ask` with:

| Refusal | When |
|---|---|
| `400 unknown_ask` | no kind, several, or one not `get`, `stream`, `unsubscribe`, `scan`, `held`, `buy`, `document` or `child` |
| `400 bad_ask` | a `get` or `stream` that is not `{product, query}`, two strings; `rows` not a boolean; `at` not epoch seconds; a product that does not stream; `every` out of its range or on `trades`; `ticks` or `levels` not 1 to 1000; `by_order` not `0` or `1`; a 33rd feed; a `depth` `every` under 1 s from a polled source; a `rows: true` get of a JSON answer |
| `400 bad_ask` | a `scan` off its shape: a key it does not know, `credit` not 1 to 16, its number open, `provider` not a provider's word, a product but `bars`, `chains`, `series` and `news`, `news` not pinned to a provider, `limit` out of range |
| `400 lookahead` | a `scan` naming a `to`, or a `from` past its `at` |
| `400 bad_ask` | a `held` off its shape: a key it does not know, a product but `bars`, `chains` and `series`, a symbol not an item of it |
| `429 scans` | a `scan` while 4 are open |
| `400 bad_ask` | a `buy` off its shape: a key it does not know, no `call`, `product` or `query`, a `query` naming `desk_id`, `product` or `dry_run` |
| `409 call_settled` | a `buy` whose `call` is none of your `verb` calls still open: answered, timed out, past its 30 minutes, its desk deleted, or never sent |
| `403 page` | a `buy` whose `call` came from Taji's page (`by` is `page`) |
| `403 no_desk` | a `buy` whose `call` is bound to no desk |
| `402 budget` | a `buy` past your budget or the device's, its `reason` naming which |
| `404 desk` | a `buy` whose `call` is bound to a desk with no directory: Taji runs stateless or from a snapshot, or the desk was made with none |
| `403 not_granted` | a `document` where your `[grants] desks` does not name `documents` |
| `400 bad_ask` | a `document` off its shape: a key it does not know, `desk` or `name` not a string |
| `404 desk` | a `document` of a desk with no directory: none by that id, or Taji runs stateless or from a snapshot |
| `404 not_found` | a `document` whose `name` the desk's documents do not list |
| `413 too_large` | a `document` past 1 MiB |
| `400 bad_ask` | a `child` off its shape: a key it does not know, no `argv`, a list holding other than strings, an `env` value not a string, `net` neither `parent` nor `none` |
| `404 not_listed` | an `unsubscribe` of no open feed |
| `403 child` | a `child` with no `[process.children]`, a path not under `code/` or `data/` (`write`: `data/`), outside its root or not there, or an `env` name it does not declare |
| `429 children` | a `child` while `max` run |
| `503 sandbox` | a `child` where the sandbox does not hold, with its sentence; on Windows, every `child` until its sandbox is probed there |
| `500 spawn` | a `child` that did not start, with why: its `sockets` too long for a socket (107 bytes on Linux, 103 on macOS, with a one-byte name), its mirror's directory a link on macOS, or the sandbox's start failing |
| `403 not_granted` | a product neither `[grants] reads` nor your `[[sources]]` name; a `get`, `stream` or `buy` with `provider` another source; `refresh`, `wait` or `first` (the kernel paces vendor fetches); a `get` of `bars` or `chains` with a `store_only` other than `1`, outside a read of one of its figures |
| `413 too_large` | an answer over 16 MiB as one line: page with `limit` |
| the read's own status, `error` and `reason` | `502 bad_reply` where a non-2xx answer has no refusal body |
