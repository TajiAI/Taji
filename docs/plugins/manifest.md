# The manifest, `taji-plugin.toml`

Source of truth: `schema/taji.json`, parsed by `Manifest::try_parse` in `engine/crates/taji-plugin/src/lib.rs`; `schema_defs_documented` in `engine/crates/taji/tests/docs.rs` holds this page to it. The manifest is the one declaration every runtime and the window read: what a plugin is, what it adds and what it may reach.

An unknown table or key is refused: `taji-plugin.toml: <why>`. A plugin is compiled in, or a process speaking [`taji-plugin/1`](protocol.md); `[process]` makes it one. A process plugin is also refused:

- a `[[kernel.fields]]` row, a `skill` other than `["SKILL.md"]`, a verb route with `{desk}`, a node `path` with `{`, and a `[[kernel.indicators]]` row with no `source`;
- a `taji` range that is missing or excludes the kernel's (`0.1.0`);
- an `id` that is a first-party provider's, venue's or key record's word.

An installed plugin without `[process]` is refused `[[kernel.verbs]]`, `[[kernel.nodes]]` and `[[kernel.fields]]` (409 `unsupported`).

## Top level

Schema type `Manifest`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `id` | string | required | `^[a-z0-9_-]+$`; the word `GET /read/plugins` lists it by |
| `name` | string | required | the plugin's name, as Connections shows it |
| `version` | string | required | semver (`MAJOR.MINOR.PATCH`, as Cargo and npm require); the version an alert on one of its scripts pins (`<script>@<version>`) |
| `about` | string | none | the line atop its Connections page |
| `free` | bool | `false` | its data costs nothing |
| `terms` | string | none | its vendor's terms where they bear on how Taji reads it, said on the first run's board and on `GET /read/plugins`; a keyless source has no `[[link]]` form whose `risk` could carry them |
| `claims` | string list | `[id]` | route and node prefixes it owns, each `^[a-z0-9_-]+(/[a-z0-9_-]+)*$`; a verb route or node `path` outside every claim is refused |
| `skill` | string list | `[]` | skill fragment paths, relative to the skill's directory: `SKILL.md` is appended as its own section, any other written whole. An installed plugin's `SKILL.md` opens with `---` frontmatter holding `name` (the plugin's `id`) and a `description` of at most 1,024 characters, and is under 500 lines |
| `taji` | string | see below | the semver range of the contract's version (`">=0.1, <0.2"`); required of a process plugin and of one with `[ui]`; parsed and unused in a compiled-in plugin without `[ui]` |
| `kernel`, `grants`, `process`, `link`, `sources`, `sign_in`, `products`, `ui`, `mark` | tables | none | each below |

```toml
id = "acme"
name = "Acme"
version = "0.1.0"
about = "Acme's levels."
taji = ">=0.1, <0.2"
```

## `[mark]`

Schema type `Mark`. The plugin's logo, served at `GET /plugin/<id>/mark`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `file` | string | required | `ui/<name>.svg` or `ui/<name>.png`, `<name>` of `[a-z0-9_-]` |
| `optical` | number | none | a scale above 0 that sets it level with the other logos |

A compiled-in plugin hands the bytes to `Build::mark`, held to the manifest as `Build::skill` is.

```toml
[mark]
file = "ui/acme.svg"
optical = 1.1
```

## `[[kernel.verbs]]`

Schema type `Verb`. `POST /verb/<route>` and, where it has a `name`, the bridge's tool.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `route` | string | required | its segments under a claim; `{name}` binds a segment, `desk/{desk}/` scopes it to a desk |
| `description` | string | required | what it does, for the agent and `GET /describe` |
| `schema` | table | required | a JSON Schema object for the body; advisory: the kernel checks only that the body is a JSON object (else 400 `bad_args`), so the handler validates |
| `name` | string | none | `^[a-z0-9_]+$`; the agent tool's name and the verb's word on `GET /read/plugins`. It needs `scopes` holding `agent`. A process plugin's starts with its `id` (hyphens as underscores) and `_` |
| `answers` | `direct`, `changes` | `direct` | `direct`: the 200 holds the answer; `changes`: a 202 naming the node whose `changed` frame carries the outcome |
| `held` | bool | `false` | waits out a trading boot in flight before it runs, and runs one at a time |
| `scopes` | list of `local`, `agent`, `page` | `["local", "page"]` | who may call it. It holds `local`; `agent` only where named; `sheet` is refused. A venue arm's verbs are closed to `agent` |

```toml
[[kernel.verbs]]
route = "acme/refresh"
name = "acme_refresh"
description = "Refetch Acme's levels."
schema = { type = "object", additionalProperties = false }
scopes = ["local", "agent"]
```

## `[[kernel.nodes]]`

Schema type `Node`. `GET /read/<path>` and `GET /describe/<path>`.

| Key | Type | Required | Rule |
|---|---|---|---|
| `path` | string | required | at the root or under `desk/{desk}/`, under a claim |
| `description` | string | required | its `GET /describe` line |

```toml
[[kernel.nodes]]
path = "acme/status"
description = "Whether Acme is reachable."
```

## `[[kernel.fields]]`

Schema type `Field`. A key inside a core node.

| Key | Type | Required | Rule |
|---|---|---|---|
| `node` | string | required | `""` the root, `desk/{desk}` a Desk's summary (`GET /read/desk/<id>`) |
| `key` | string | required | `^[a-z0-9_]+$` |
| `description` | string | none | what the key holds |

## `[[kernel.indicators]]`

Schema type `Indicator`. A catalog name; a name another plugin holds is refused.

| Key | Type | Required | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z0-9_]+$` |
| `source` | string | a process plugin's | a path beside the manifest, of the TypeScript script the kernel compiles; absent, a compiled-in plugin's native definition of that name |
| `test` | string | none | a path beside the manifest, of the script's test |
| `category` | string | none | its catalog group, one of the built-in indicators' categories (`Momentum`, `Moving Average`, `Session`, `Trend`, `Volatility`, `Volume`); absent, the plugin's id |
| `description` | string | none | its one-line catalog description |
| `needs` | tables | none | the data the script reads, each a [`needs`](#needs) row; the catalog marks it ready or names the providers that would serve it |

```toml
[[kernel.indicators]]
name = "acme_pulse"
source = "indicators/acme_pulse.ts"
```

## `[grants]`

What a process plugin may reach; absent or empty, no network and no reads. Parsed and unused in a compiled-in plugin.

| Key | Type | Rule |
|---|---|---|
| `net.hosts` | string list | reached through the plugin's own proxy, `CONNECT` only: a DNS name of two labels or more (port 443), `name:port`, `*.suffix` (never bare `*`), or `ip:port`, the only way to loopback or private space. Never `localhost` or a port Taji listens on |
| `reads` | string list | products its process may `get` beyond its own, and its framed pane may `get` and stream: a core product's word of `GET /get/<product>` or another plugin's `<id>.<name>`, each `^[a-z0-9_.-]+$`, listed once. A product its own `[[sources]]` rows declare needs no entry; nothing is granted by an id's prefix |

- A literal reaches exactly its address. An installed plugin's literal must be public; one under `TAJI_PLUGINS` may name loopback or private space.
- On Windows an installed plugin with an entry or a `[sign_in]` is refused: its sandbox would reach any network Windows calls private, a home Wi-Fi's say, past its proxy. One under `TAJI_PLUGINS` does not have this limit.
- No entry here or in `[sign_in] hosts` names a host a compiled-in venue reaches, or its local order endpoint (an IB Gateway's default port on loopback; the proxy also refuses the Gateway a link sealed). [Security](../architecture/security.md#which-hosts-can-a-plugin-never-reach) says why.

```toml
[grants]
net = { hosts = ["api.example.com", "*.cdn.example.com:8443"] }
reads = ["bars"]
```

## `[process]`

Schema type `Process`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `run` | string list | required | the argv; `run[0]` is relative to the manifest's directory |
| `call_timeout_s` | int | `30` | 1 to 600; how long a call waits for its answer |
| `python` | table | none | `[process.python]`, empty is enough: `run[0]` is a script Taji's own Python runs, resolved from `TAJI_PYTHON`, else `python/` beside the packaged `bin/`, else `.python` in a debug checkout |
| `python.lock` | string | none | a path inside the directory: a hashed `uv pip compile --universal --generate-hashes` requirements file, wheels only; absent, the standard library and the SDK alone |

```toml
[process]
run = ["acme"]
call_timeout_s = 60
```

## `[[link]]`

Schema types `Link`, `LinkField` and `LinkStep`. A form the Connections sheet draws, in text alone: never markup, a URL it opens or a verb. At most 8 forms per manifest; a form id another plugin serves is refused.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `form` | string | required | the plugin's `id` or `<id>-<word>`; what `taji-link <form>` names |
| `kind` | `fields`, `oauth`, `start` | required | `fields`: the user types; `oauth`: a browser sign-in after the fields; `start`: nothing to type |
| `group` | string | required | the sheet's heading, at most 40 characters |
| `title` | string | required | the form's name, at most 80 |
| `lede` | string | required | the sentence under the title, at most 500 |
| `next` | string | required | what it asks once the vault is open, at most 400 |
| `risk` | string | required | whether real money is at stake, in a sentence, at most 400 |
| `act` | string | required | the button's words, at most 40 |
| `brief` | table | required | `why`, `reads`, `never`, `need`, each required, at most 300 characters |
| `env` | `paper`, `live` | none | the forms of one plugin with an `env` are one Paper/Live choice |
| `waiting` | string | `Connecting` | the act's words while its link waits, at most 40 |
| `paste` | bool | `false` | while its sign-in waits, a box for the address the browser stopped on |
| `relink`, `redo` | string | none | for a sign-in that lapses: the sentence before its due time and "sign in again" (`relink`), the act's words for a sign-in to redo (`redo`), at most 200 |
| `refusals` | table | none | a refusal word to the sentence this form says for it, at most 300 characters each |
| `holds` | table | none | a key of `refusals` to the seconds a link that failed so stays held |
| `fields` | tables | none | at most 8 |
| `sources` | list of `[label, url]` | none | `label` at most 40 characters, `url` `https://` |
| `steps` | tables | none | at most 8 |
| `pairs` | bool | `false` | the kernel adds a `pair` step after `type`: the user proves the channel is theirs |
| `after` | string | none | what the user does once linked, at most 200 |
| `after_open` | table | none | `to` (an `https://` page for `after`) and `label` (at most 40 characters), both required |

### `[[link.fields]]`

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z0-9_]+$`; the key it is posted under |
| `label` | string | required | the caption, at most 40 characters |
| `kind` | `text`, `secret`, `url` | required | `secret` is masked, never prefilled, cleared at the post; `text` and `url` are shown |
| `default` | string | none | shown until the user types, and posted for a blank, at most 200 characters; never a `secret`'s |
| `help` | string | none | a hint under the field, at most 200 |
| `held` | bool | `false` | a `secret` the user keeps, never posted by an agent; `secret` fields only |
| `on` | string | none | a step of the form that asks for this field, optionally and aside; `text` fields only. It is never sealed or carried, and neither `type` nor the vault counts it |

### `[[link.steps]]`

Each is read on `GET /read/flows` as a `kind: "do"` step, after the kernel's `vault` (where the form seals a key and the vault is shut) and before its `type`, `pair` and `sign_in`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `id` | string | required | `^[a-z_]+$`, unique in the form, none of `vault`, `type`, `sign_in`, `pair` |
| `title` | string | required | at most 60 characters |
| `say` | string | required | what it tells the user, at most 400 |
| `open` | string | none | an `https://` URL, `app:messages`, `settings:full-disk-access` or `settings:automation`; a process plugin's is `https://` only |
| `fails` | string list | none | keys of the form's `refusals` that land on this step, each on one step only |
| `yours` | bool | `false` | a step only the user may do, never an agent |
| `wait_s` | int | none | 0 to 2,592,000 seconds it waits on someone else; never on the first step |

### What a form posts

`GET /read/link/forms` serves each `[[link]]` with the verb it `post`s, which the kernel chooses (`seat` in `engine/crates/taji/src/entitlements/forms.rs`):

| The plugin's `[sign_in]` | `post` | Held by |
|---|---|---|
| `kind = "key"` | `link/data/link` | `a_plugins_form_posts_its_sign_in_verb` in `engine/crates/taji-open/tests/signs_in.rs` |
| `kind = "oauth"` | `link/plugin/oauth` | the same test |
| none | `null` | `a_manifest_form_without_a_seat_serves_null` |

A key is sealed only once your process answers [`check`](protocol.md#sign-in-and-the-relay) with `ok`: a 401 or 403 refusal is `409 rejected` with its `reason`, any other `502 unreachable`, and neither seals it (`check` in `engine/crates/taji-host/src/source.rs`; `a_refused_key_is_never_sealed` in `engine/crates/taji/src/entitlements/data_key.rs`).

```toml
[[link]]
form = "acme"
kind = "fields"
group = "Data"
title = "Acme"
lede = "Paste your key."
next = "Paste the key"
risk = "Reads data; places no orders."
act = "Link"
brief = { why = "Levels.", reads = "Levels.", never = "Orders.", need = "A key." }
fields = [{ name = "key", label = "API key", kind = "secret" }]
refusals = { bad_key = "Make a new key." }
steps = [{ id = "key", title = "Make a key", say = "Make a read-only key.", open = "https://acme.example/keys", fails = ["bad_key"] }]
```

## `[[sources]]`

Schema types `Source` and `SourceRead`. A data source it registers, by provider id. A compiled-in plugin's row holds `id` alone, its facts being its code's; a process plugin's declares `reads`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `id` | string | required | `^[a-z0-9][a-z0-9-]{0,63}$`, declared once; in a process plugin the plugin's `id` or `<id>-<word>`, and no first-party provider's |
| `reads` | tables | a process plugin's, at least one | each below |
| `permits` | int | `2` | 2 to 64: the calls in flight at once |
| `bars` | table | required where a read is `bars` | `timeframes`: `1m`, `D` or both, required (the kernel folds 5m, 30m, 1h and 4h from `1m`); `adjustment`: `raw` (default), `split`, `split-spinoff` or `split-dividend-spinoff`, the basis its equity bars are on |

### `[[sources.reads]]`

| Key | Type | Required | Rule |
|---|---|---|---|
| `class` | word or list | required | `equity`, `index`, `future`, `option`, `crypto`, `future_option` or `forex` |
| `product` | word or list | required | a core product below, or `<id>.<name>`, one of the plugin's own `[[products]]` |
| `span` | string | required | `history`, `live` or `now`, as the table below allows |
| `capacity` | int | none | at least 1: how many items a live read streams at once; a live read's alone, and one product has one capacity across its classes |
| `delay_s` | int | a live read's | the seconds its rows run behind their inputs (0 adds none); a live read states it and no other read may. The kernel states the product as late as the latest of that and each `[grants] reads` product a process streams (`chains`, `depth`, `trades`), as routed for the item now |

A `class` or `product` that is a list of distinct words stands for a read per (class, product) pair.

| `product` | `span` | `class` |
|---|---|---|
| `index_daily` | `history` | `index` |
| `bars` | `history`, `live` | any |
| `quotes` | `live`, `now` | any |
| `depth` | `now`, `live` | any |
| `chains` | `history` | `option` |
| `trades` | `live` | any |
| `earnings` | `history` | `equity` |
| `<id>.<name>` | `history`, `live` | any |

A stored product (`store = true`) that no read serves at `history` is read at `history` from the rows its process pushed.

```toml
[[sources]]
id = "acme"
reads = [
  { class = "index", product = "acme.levels", span = "history" },
  { class = "index", product = "acme.levels", span = "live", delay_s = 0 },
]
```

## `[sign_in]`

Schema type `SignIn`. How a process plugin's one source links, and what the relay lets a marker do. It needs `[process]`, and one `[[sources]]` row whose `id` is the plugin's.

| Key | Type | Required | Rule |
|---|---|---|---|
| `kind` | `key`, `oauth` | required | a data key, or an OAuth sign-in |
| `hosts` | string list | required, at least one | what the relay reaches and a marker is bound to: a DNS name (port 443), `name:port` or a loopback `ip:port`; never `*.suffix` or a public literal. An installed plugin names no literal at all |
| `seal` | tables | none | each `url` (`http://` or `https://`) and `fields`, the JSON pointers in its answer moved into the login. A seal may not replace `key` (kind `key`) or `client_id` and `client_secret` (kind `oauth`); `refresh_token` stays sealable |
| `posts` | string list | none | url prefixes a marker rides by any method, beside `GET`, a websocket and a `POST` to a seal url |
| `authorize` | string | `oauth` | where the sign-in starts: `https://`, no `user@` |
| `token` | string | `oauth` | a `seal` url: a 400 or 401 from it unlinks |
| `callback` | string | `oauth` | `http://localhost:<port>[/path]` or `https://127.0.0.1:<port>[/path]` |
| `client_auth` | `basic`, `form` | `oauth` | how the client authenticates at `token` |
| `scopes`, `audience` | string | none | what an OAuth sign-in asks |
| `resource` | string | none | an RFC 8707 resource indicator, sent on the authorize request and the code exchange |
| `pkce` | bool | `false` | whether the sign-in uses PKCE |

Every `seal`, `posts` and `token` url's host is one of `hosts`.

```toml
[sign_in]
kind = "key"
hosts = ["api.example.com"]
```

An OAuth sign-in adds the fields it needs:

```toml
[sign_in]
kind = "oauth"
hosts = ["auth.example.com", "api.example.com"]
authorize = "https://auth.example.com/authorize"
token = "https://auth.example.com/token"
callback = "http://localhost:7791/callback"
client_auth = "basic"
pkce = true
seal = [{ url = "https://auth.example.com/token", fields = ["/refresh_token"] }]
```

## `[[products]]`

Schema types `Product`, `Column`, `Word` and `ProductRow`. A data product the plugin owns, read as `<id>.<name>`; a process plugin's alone.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z0-9_]+$`, declared once |
| `description` | string | required | what the product holds, as `GET /describe` says it |
| `shape` | `values`, `profile`, `cells`, `marks` | none | present, a feature product |
| `store` | bool | `false` | a feature product's alone; see below |
| `model` | string | a product with an `estimated` column | 1 to 1,000 characters: how those columns are computed |
| `words` | tables | none | the query words it takes beyond the kernel's |
| `columns` | tables | required, at least one | the row objects' keys, in order |
| `needs` | tables | none | the data its sources read to compute it, each a [`needs`](#needs) row |

A product read at `history` declares `ts_utc`, a non-nullable `int` column of epoch seconds, shape or not.

### `[[products.columns]]`

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z0-9_]+$`, declared once; never `knowable_utc`, `recorded`, `version` (the kernel serves them on every row) or `forming` (an `every` or `timeframe` read adds it) |
| `type` | string | required | `string`, `int`, `float`, `decimal`, `bool`, `date` (`YYYY-MM-DD`), `list<float>`, `list<decimal>` or `list<int>` |
| `nullable` | bool | `false` | whether a row may hold `null` |
| `unit` | string | none | `price`, `usd`, `shares`, `contracts`, `ratio`, `percent` or `count`; on an `int`, `float`, `decimal` or list column alone |
| `estimated` | bool | `false` | computed under the product's `model`, not observed |
| `fold` | `sum` | none | a `cells` product's `int`, `float` or list column other than `ts_utc`, `ts_ms`, `span_ms`, `step` and `price`; the kernel sums it over a time slice, a list per price and a scalar over the slice, where it takes the max per price and the last row's scalars otherwise ([What a layer reads](layer.md#what-a-layer-reads)) |
| `doc` | string | none | one sentence on what the column holds |

### `[[products.words]]`

A `Word` row, also a layer's `style` row.

| Key | Type | Required | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z_]+$`; a product's word is none the kernel reads on a read: `symbols`, `from`, `to`, `limit`, `provider`, `class`, `refresh`, `wait`, `at`, `cursor`, `store_only`, `timeframe`, `session`, `adjustment`, `first`, `stype`, `legs`, `names`, `desk_id`, `dry_run`, `product`, `type`, `id`, `accounts`, `chart`, `style`, `box`, `reversal`, `lines`, `one_step_back`, `ticks`, `levels`, `every` |
| `type` | `int`, `float`, `bool`, `string` | required | the value's type |
| `default` | of `type` | required | within `min` and `max`; an `int`'s is an integer |
| `min`, `max` | number | none | on `int` and `float` alone, inclusive, with `min <= default <= max` |
| `values` | string list | none | a `string` word's choices, 1 to 32 distinct, `default` one of them |
| `doc` | string | none | one sentence on what the word changes |

### `needs`

Schema type `Need`. One input a product, or a script of `[[kernel.indicators]]`, reads. The kernel checks each against your linked providers and serves the answer as `readiness` on the plugin's layers, panes and catalog rows: per class it is read on, the needs no linked provider serves there, each naming the providers that would. A need on a plugin's `<id>.<name>` is served while that plugin is enabled and its product's own needs are.

| Key | Type | Required | Rule |
|---|---|---|---|
| `product` | string | required | a core product's word of `GET /get/<product>`, or `<id>.<name>` |
| `span` | `history`, `live` | required | how it is read |
| `class` | string | none | an instrument class word; absent, the chart's |
| `fields` | string list | none | a core product's optional columns it reads, each listed once and one some provider may fill ([data coverage](../reference/coverage/data.md)); a provider serves the need only where it fills each, or the inputs Taji computes it from (an option's `iv` from its `bid` and `ask`, IV rank from `iv`). Never on `<id>.<name>` |

```toml
needs = [{ product = "trades", span = "live", fields = ["off_exchange", "size"] }]
```

### Shapes

A product with `shape` is a feature product. On every shape but `marks` a row is one instant: a second row at one instant, pushed or answered, is dropped, and `plugin check`'s `rows` FAILs it. On `marks` a row is one event: rows sharing an instant are all kept. Every shape declares `ts_utc`, a non-nullable `int`; `cells` and `marks` may also declare `ts_ms` (epoch milliseconds), a non-nullable `int`.

| `shape` | One row is | Required columns besides `ts_utc` | Stock renderer |
|---|---|---|---|
| `values` | scalars at an instant | one or more `int`, `float` or `decimal` | `taji.levels` |
| `profile` | a by-price distribution | `price: list<decimal>`, `value: list<float>` | `taji.profile` |
| `cells` | one time column of a price grid | `span_ms: int`, `price: list<decimal>`, `value: list<float>` | `taji.heatmap`, `taji.footprint` |
| `marks` | one event | `price: decimal`, `size: float` | `taji.bubbles` |

`store` makes the kernel record the product's rows, pushed or answered, per item and words, asking `history` only for unrecorded spans. The record holds no plugin version, so an upgrade recomputes none, each row's `version` naming its computer. A stored product your sources serve `live` alone is read from the rows you pushed, `history` never asked.

```toml
[[products]]
name = "levels"
description = "Resting sizes by price."
columns = [{ name = "ts_utc", type = "int" }, { name = "price", type = "decimal" }, { name = "size", type = "float", nullable = true }]

[[products]]
name = "heat"
description = "Resting size by price and minute."
shape = "cells"
store = true
words = [{ name = "min_size", type = "float", default = 10.0, min = 0.0, doc = "Hide cells under this size." }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "ts_ms", type = "int" },
  { name = "span_ms", type = "int" },
  { name = "price", type = "list<decimal>" },
  { name = "value", type = "list<float>", unit = "contracts" },
]
```

## `[ui]`

Schema types `Ui`, `UiPane`, `UiItem` and `UiLayer`. The window half: panes and menu items drawn in sandboxed frames, and chart layers. See [a plugin's window half](window.md). It declares at least one row, needs `taji`, and holds at most 8 rows in each table. Every `kind` and `id` is `<id>.<word>`, `<word>` of `^[a-z0-9_]+$`, unique in its table; every `label` is 1 to 40 characters with no control character. A plugin with panes or items ships a `ui` directory holding `index.js` and each pane's `icon`; layers alone need no frame.

### `[[ui.panes]]`

| Key | Type | Required | Rule |
|---|---|---|---|
| `kind` | string | required | the pane kind's word |
| `label` | string | required | the name the window shows |
| `reads` | string list | none | the `GET` routes the pane draws as the wire's route table spells them (`/get/bars`, `/read/desk/<id>/layout`), unique, `^/[^\s?#]+$`. `GET /read/desk/<id>/layout` carries them per pane; install refuses 400 `reads` unless the table or the plugin's own products (`/get/<id>.<name>`) hold each |
| `icon` | string | none | the dock's and the gallery's glyph: `ui/<name>.svg` or `.png` |

### `[[ui.items]]`

| Key | Type | Required | Rule |
|---|---|---|---|
| `slot` | string | required | `<name>[.<name>]@<n>`, `n` from 1 with no leading zero; a slot the window does not know stays dormant |
| `id` | string | required | the row's word |
| `label` | string | required | the row's text |
| `order` | int | required | position among the rows, lowest first |
| `hint` | string | none | a second line under the row, at most 200 characters, no control character |

### `[[ui.layers]]`

[Draw a chart layer](layer.md) says what each field takes.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `id` | string | required | the layer's word |
| `label` | string | required | its name in the chart's layer list |
| `product` | string | required | one of the plugin's own products that has a `shape`, as `<id>.<name>` |
| `renderer` | string | required | a stock renderer of the product's shape (table above) or `ui/<name>.js` |
| `shader` | string | none | `ui/<name>.wgsl`; refused with `taji.heatmap`, `taji.bubbles`, `taji.footprint` and `taji.levels` |
| `slot` | `behind`, `above`, `dock`, `main` | `above` | under the price series, over it, inside the plot at the price axis, or after the `behind` layers under a narrowed candle, as the footprint draws |
| `style` | `Word` rows | none | its settings, held to a product word's rules |

```toml
[ui]
items = [{ slot = "chart.menu@1", id = "acme.refresh", label = "Refresh Acme", order = 10 }]
layers = [{ id = "acme.heat", label = "Acme heat", product = "acme.heat", renderer = "taji.heatmap", slot = "behind" }]
```

## Example

A complete signed-in source with its own product, read and streamed:

```toml
id = "acme"
name = "Acme"
version = "0.1.0"
taji = ">=0.1, <0.2"

[process]
run = ["acme"]

[[sources]]
id = "acme"
reads = [
  { class = "index", product = "acme.levels", span = "history" },
  { class = "index", product = "acme.levels", span = "live", delay_s = 0 },
]

[[products]]
name = "levels"
description = "Resting sizes by price."
columns = [{ name = "ts_utc", type = "int" }, { name = "price", type = "decimal" }, { name = "size", type = "float", nullable = true }]

[sign_in]
kind = "key"
hosts = ["api.example.com"]

[[link]]
form = "acme"
kind = "fields"
group = "Data"
title = "Acme"
lede = "Paste your key."
next = "Paste the key"
risk = "Reads data; places no orders."
act = "Link"
brief = { why = "Levels.", reads = "Levels.", never = "Orders.", need = "A key." }
fields = [{ name = "key", label = "API key", kind = "secret" }]
refusals = { bad_key = "Make a new key." }
steps = [{ id = "key", title = "Make a key", say = "Make a read-only key.", open = "https://acme.example/keys", fails = ["bad_key"] }]
```

## See also

- [Plugins](README.md): the map of the plugin docs.
- [The protocol](protocol.md): `taji-plugin/1`, what a process speaks.
- [A plugin's window half](window.md): what `[ui]` draws with.
- [Draw a chart layer](layer.md): `[[ui.layers]]`, taught through a plugin.
