# The manifest, `taji-plugin.toml`

Source of truth: `schema/taji.json`, parsed by `Manifest::try_parse` in `engine/crates/taji-plugin/src/lib.rs`; `schema_defs_documented` in `engine/crates/taji-docs/tests/docs.rs` holds this page to it. The manifest is the one declaration every runtime and the window read: what a plugin is, what it adds and what it may reach.

An unknown table or key is refused: `taji-plugin.toml: <why>`. A plugin is compiled in, or a process speaking [`taji-plugin/1`](protocol.md); `[process]` makes it one. A process plugin is also refused:

- a `[[kernel.indicators]]` row with no `source`, and a `[[sidecars]]` row with `source`;
- a `taji` range that is missing or excludes the kernel's (`0.4.0`), asked of a plugin your agent wrote at its write alone ([Compatibility](../reference/compatibility.md#what-you-made-in-taji));
- an `id` that is a first-party provider's, venue's or key record's word.

An installed or bundled plugin without `[process]` is refused `[[kernel.verbs]]`, `[[kernel.nodes]]`, `[[kernel.fields]]`, `[[products]]` and `[[sidecars]]` (an install answers 409 `unsupported`; a bundled one is a refused row), each needing a process.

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
| `skill` | string list | `[]` | its skill files, each a relative `.md` path in its package whose segments are `^[A-Za-z0-9_.-]+$`, none ending in `.`, no two the same but for case, at most 16 and 64 KiB together; each is shown at consent and laid at `skills/taji/references/plugins/<id>/<path>`, listed in `references/plugins.md`, while the plugin is seated. An installed plugin's `SKILL.md` opens with `---` frontmatter holding `name` (the plugin's `id`) and a `description` of at most 1,024 characters, and is under 500 lines |
| `desk_records` | bool | `false` | the kernel keeps a folder for each desk at `<state>/plugins/<id>/data/desks/<desk id>/`, made at seat and when a desk is made or restored, removed when a desk is deleted and with the plugin's home at its uninstall; a desk snapshot does not carry it |
| `notices` | bool | `false` | an event row it adds may be shown as a notice in Taji's window under its `id`, at most one every 30 s |
| `taji` | string | see below | the semver range of the contract's version (`">=0.4, <0.5"`); required of a process plugin and of one with `[ui]`; parsed and unused in a compiled-in plugin without `[ui]` |
| `kernel`, `grants`, `process`, `sidecars`, `link`, `sources`, `sign_in`, `orders`, `products`, `ui`, `mark`, `card`, `details` | tables | none | each below |

```toml
id = "acme"
name = "Acme"
version = "0.1.0"
about = "Acme's levels."
taji = ">=0.4, <0.5"
```

## `[mark]`

Schema type `Mark`. The plugin's logo, served at `GET /plugin/<id>/mark` and drawn wherever the window shows the plugin: its Connections row, its Plugins card, its link sheet and the accounts it links.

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

## `[card]`

Schema type `Card`. What the plugin gives and needs, in a few words each, as a picker shows it; served as its `GET /read/plugins` row's `card`. A blank or over-long word refuses the manifest, naming `card.<key>`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `value` | string | required | what it gives, 1 to 48 characters |
| `cost` | string | none | what it costs, 1 to 28 characters |
| `needs` | string | none | what linking it needs, 1 to 28 characters |
| `feed` | string | none | its market data's timeliness in the vendor's own words, 1 to 28 characters; drawn as a plain chip, never as Taji's delayed mark |

```toml
[card]
value = "Free paper trading, stocks to crypto"
cost = "Free"
needs = "Email signup"
feed = "Real-time"
```

## `[details]`

Schema types `Details` and `Shot`. What the plugin's detail view on the Plugins sheet says and shows of it; served as its `GET /read/plugins` row's `details`, and its `text` as an offer's `details_text` before it is installed. Text alone, never markup.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `text` | string | required | its description, 1 to 2,000 characters of plain text; a blank line splits two paragraphs |
| `shots` | list of tables | `[]` | its screenshots, at most 6, each served at `GET /plugin/<id>/shot/<n>`, `<n>` its place from 0 |
| `shots[].file` | string | required | `ui/<name>.png`, `<name>` of `[a-z0-9_-]`, at most 1 MiB: a larger or missing file is not served |
| `shots[].caption` | string | required | what it shows, 1 to 120 characters; the image's alternative text too |

A plugin compiled into Taji has no package directory, so its `shots` are not served.

```toml
[details]
text = """
Acme's levels on your chart.

Each level is a price where Acme expects the market to turn."""
shots = [{ file = "ui/shot-levels.png", caption = "Levels on SPX" }]
```

## `[[kernel.verbs]]`

Schema type `Verb`. `POST /verb/<route>` and, where it has a `name`, the bridge's tool.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `route` | string | required | its segments under a claim; `{name}` binds a segment, `desk/{desk}/` scopes it to a desk |
| `description` | string | required | what it does, for the agent and `GET /describe` |
| `schema` | table | required | a JSON Schema object for the body; advisory: the kernel checks only that the body is a JSON object (else 400 `bad_args`), so the handler validates |
| `name` | string | none | `^[a-z0-9_]+$`; the agent tool's name and the verb's word on `GET /read/plugins`. It needs `scopes` holding `agent`. A process plugin's starts with its `id` (hyphens as underscores) and `_` |
| `answers` | `direct`, `changes` | `direct` | `direct`: the 200 holds the answer; `changes`: a 202 naming the node, bound as the call is, whose `changed` frame carries the outcome |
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
| `description` | string | required | its `GET /describe` line; a process plugin's ends `; computed by <its id>, not a Taji study` |

```toml
[[kernel.nodes]]
path = "acme/status"
description = "Whether Acme is reachable."
```

## `[[kernel.fields]]`

Schema type `Field`. A key inside a core node.

| Key | Type | Required | Rule |
|---|---|---|---|
| `node` | string | required | `""` the root, `desk/{desk}` a Desk's summary (`GET /read/desk/<id>`); any other node is refused |
| `key` | string | required | `^[a-z0-9_-]+$`: one of the plugin's claims, or `<claim>_<word>` with the word `^[a-z0-9]+(_[a-z0-9]+)*$`; a core key of the same name wins, and a key another plugin adds to the same node is refused |
| `description` | string | none | what the key holds |

## `[[kernel.indicators]]`

Schema type `Indicator`. A catalog name; a name another plugin holds is refused.

| Key | Type | Required | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z0-9_]+$` |
| `source` | string | a process plugin's | a path beside the manifest, of the Rust indicator file the kernel compiles; absent, a compiled-in plugin's native definition of that name |
| `category` | string | none | its catalog group, one of the built-in indicators' categories (`Momentum`, `Moving Average`, `Session`, `Trend`, `Volatility`, `Volume`); absent, the plugin's id |
| `description` | string | none | its one-line catalog description |
| `needs` | tables | none | the data the script reads, each a [`needs`](#needs) row; the catalog marks it ready or names the providers that would serve it |

```toml
[[kernel.indicators]]
name = "acme_pulse"
source = "indicators/acme_pulse.rs"
```

## `[grants]`

What a process plugin may reach; absent or empty, no network and no reads. Parsed and unused in a compiled-in plugin.

| Key | Type | Rule |
|---|---|---|
| `net.hosts` | string list | reached through the plugin's own proxy, `CONNECT` only: a DNS name of two labels or more (port 443), `name:port`, `*.suffix` (never bare `*`), or `ip:port`, the only way to loopback or private space. Never `localhost` or a port Taji listens on |
| `reads` | string list | products its process may `get` beyond its own, and its framed pane may `get` and stream: a core product's word of `GET /get/<product>` or another plugin's `<id>.<name>`, each `^[a-z0-9_.-]+$`, listed once. A product its own `[[sources]]` rows declare needs no entry; nothing is granted by an id's prefix. Where the manifest has a `[[products]]`, `[[kernel.indicators]]`, `[[ui.panes]]` or `[[ui.layers]]` row, a process plugin's each entry is one a need names, word for word: a [`needs`](#needs) row's `product`, a pane's `reads` route `/get/<product>` or a layer's `product`; else install, load, a write and a launch refuse it, naming the entry and its fix. A manifest with none of those tables, verbs alone, states what it reads by this list |
| `desks` | string list | what its process may read of each desk Taji holds, shown at consent: `documents`, the [`document`](protocol.md#asks) ask, one file of a desk's documents at a time, 1 MiB at most |

- A literal reaches exactly its address. An installed plugin's literal must be public; one under `TAJI_PLUGINS` may name loopback or private space.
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
| `call_timeout_s` | int | `30` | 1 to 600; how long a call waits for its answer; a call of an `answers = "changes"` verb waits up to 30 minutes instead ([supervision](protocol.md#the-process)) |
| `python` | table | none | `[process.python]`, empty is enough: `run[0]` is a script Taji's own Python runs, resolved from `TAJI_PYTHON`, else `python/` beside the packaged `bin/`, else `.python` in a debug checkout. Never beside `bun` |
| `python.lock` | string | none | a path inside the directory: a hashed `uv pip compile --universal --generate-hashes` requirements file, wheels only; absent, the standard library and the SDK alone |
| `python.packages` | string list | `[]` | a plugin the agent writes: the packages it imports, each a PEP 508 requirement by name, with any extras, versions and markers (`"polars[pyarrow]>=2.2; sys_platform != 'win32'"`), resolved from PyPI, wheels only, into the version's `requirements.lock` at the write; a source's (`net.hosts` or `[sign_in]`) also lock `certifi`, whose bundle is its `SSL_CERT_FILE`. A URL (`name @ url`), a path (`./pkg`, a `.whl`) or an option (`-e`, `--index-url`) is refused, naming its index. Refused at load in any other plugin, which names its `lock` |
| `bun` | table | none | `[process.bun]`, an empty table: `run[0]` is a `.ts` script Taji's own Bun runs. Never beside `python`. On Windows it does not start: its sandbox runs no Bun ([oven-sh/bun#48581](https://github.com/oven-sh/bun/issues/48581)) |
| `start` | string | `"call"` | `call`: started at the first call that needs it. `boot`: started at its seat and again after each exit while seated; a bundled plugin's waits for your consent in Taji's window |
| `children` | table | none | `[process.children]`: it may ask the kernel for a child, a program of its package run in the sandbox inside its own directory, capped at the plugin's grants, at lowered priority, and ended with the process. Absent, a child ask is 403 `child` |
| `children.max` | int | required | 1 to 8: how many of its children run at once |
| `children.env` | string list | `[]` | the environment names a child ask may set, each `^[A-Z_][A-Z0-9_]*$`, listed once. `TAJI_*`, `HOME`, `TMPDIR`, `PATH`, `HTTPS_PROXY`, `HTTP_PROXY`, `NO_PROXY`, `SSL_CERT_FILE`, Windows' `SYSTEMROOT`, `SYSTEMDRIVE`, `USERPROFILE`, `LOCALAPPDATA`, `APPDATA`, `TEMP` and `TMP`, `LD_*` and `DYLD_*` are refused |

```toml
[process]
run = ["acme"]
call_timeout_s = 60
start = "boot"

[process.children]
max = 2
env = ["MODE"]
```

## `[[sidecars]]`

A helper program the kernel's supervisor starts for the plugin: logged, restarted after an exit it did not ask for, and off after the fifth such exit in ten minutes. A process plugin's runs in the sandbox under its own policy and hosts, started after its process's hello and ended with it. A compiled-in plugin's is the build's own.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z][a-z0-9-]{0,31}$`, listed once; never `main`, the plugin's own process |
| `run` | string list | required | the argv. A process plugin's `run[0]` is relative to the manifest's directory, as `[process] run[0]`; a compiled-in plugin's is a program beside the kernel's binary |
| `runtime` | string | none | `bun`: `run[0]` is a script Taji's own Bun runs. On Windows a process plugin's `bun` row does not start, as `[process.bun]` does not |
| `source` | string | none | a compiled-in `runtime = "bun"` row's checkout file, which a debug build runs when `run[0]` is not beside the kernel; a release build never does |

```toml
[[sidecars]]
name = "feed"
run = ["bin/feed"]
```

## `[[link]]`

Schema types `Link`, `LinkField` and `LinkStep`. A form the Connections sheet draws, in text alone: never markup, a URL it opens or a verb. At most 8 forms per manifest; a form id another plugin serves is refused.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `form` | string | required | the plugin's `id` or `<id>-<word>`; what `taji link <form>` names |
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
| none | `null` | `a_manifests_form_is_served_once_and_null_without_a_seat` |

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

Schema types `Source` and `SourceRead`. A data source it registers, by provider id. A compiled-in plugin's row holds `id` and, where it serves its own `[[products]]`, their `reads`, its other facts being its code's; the kernel refuses to boot one whose source's `Facts.reads` of those products differ from its row. A process plugin's declares `reads`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `id` | string | required | `^[a-z0-9][a-z0-9-]{0,63}$`, declared once; in a process plugin the plugin's `id` or `<id>-<word>`, and no first-party provider's |
| `reads` | tables | a process plugin's, at least one | each below; a compiled-in plugin's, its own `[[products]]` alone, at `history` or `live` |
| `permits` | int | `2` | 2 to 64: the calls in flight at once; a process plugin's alone |
| `bars` | table | a process plugin's, required where a read is `bars` | `timeframes`: any of `1s`, `1m` and `D`, one at least (the kernel folds 2s to 59s from `1s`, 5m, 30m, 1h and 4h from `1m`); `adjustment`: `raw` (default), `split`, `split-spinoff` or `split-dividend-spinoff`, the basis its equity bars are on; `clip_s`: how many seconds behind now its history bars publish, a read stopping that far short of now |

### `[[sources.reads]]`

| Key | Type | Required | Rule |
|---|---|---|---|
| `class` | word or list | required | `equity`, `index`, `future`, `option`, `crypto`, `future_option` or `forex` |
| `product` | word or list | required | a core product below, or `<id>.<name>`, one of the plugin's own `[[products]]` |
| `span` | string | required | `history`, `live` or `now`, as the table below allows |
| `capacity` | int | none | at least 1: how many items a live read streams at once; a live read's alone, and one product has one capacity across its classes |
| `delay_s` | int | a live read's | the seconds its rows run behind their inputs (0 adds none); a live read states it and no other read may. The kernel states the product as late as the latest of that and each `[grants] reads` product a process streams (`chains`, `depth`, `trades`), as routed for the item now |
| `by_order` | bool | `false` | a live `depth` read's alone: `true` means the source sends that class's book as `orders` messages ([`OrderEvent`](protocol.md#orderevent)), Taji builds it, and the source pushes no `depth` rows on such a sub. On any other read it is refused: `source <id>: by_order is a live depth read's`. `fills` is independent of it |
| `fills` | string list | none | a core product's optional columns its rows fill, each listed once and one some provider may fill ([data coverage](../reference/coverage/data.md)); a [need](#needs) naming `fields` is served by this source only where each is filled, on any span's row of its class and product |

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

## `[orders]`

Schema type `Orders`. What the strategies a process plugin proposes may place. It needs `[process]`: a compiled-in plugin declaring it is refused at load, and a plugin your agent writes at the write (409 `manifest`). Its consent line names the classes and kinds, and such a plugin is not told it places no order. A plugin shipped with Taji declaring it waits for your consent by hand, as one that starts at boot does.

`[orders]` bounds what the plugin's process may propose on its lane: `check` and `propose` refuse a proposal outside it, and an arm needs your digest ([Strategies](strategies.md)).

| Key | Type | Required | Rule |
|---|---|---|---|
| `classes` | string list | required, at least one | instrument classes, each once: `equity`, `index`, `future`, `option`, `crypto`, `future_option`, `forex` |
| `kinds` | string list | required, at least one | order words, each once: `market`, `limit`, `stop`, `stop_limit`, `trailing_stop`, `moc`, `moo`, `loo`, `loc`, `bracket`, `oto`, `oco`, `multi_leg`, `trailing_stop_limit`, `mit`, `lit`, `mtl`, `auction`, `vol`, `multi_bracket`, `spread_stop` |
| `reprice` | bool | required | whether its strategies may reprice a working order |
| `runs` | string list | required, at least one | each once: `child`, a program it proposes, which Taji starts; `process`, its own process |

```toml
[orders]
classes = ["equity"]
kinds = ["limit", "market"]
reprice = true
runs = ["child"]
```

## `[[products]]`

Schema types `Product`, `Column`, `Word` and `ProductRow`. A data product the plugin owns, read as `<id>.<name>`.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z0-9_]+$`, declared once |
| `description` | string | required | what the product holds, as `GET /describe` says it |
| `shape` | `values`, `profile`, `cells`, `marks` | none | present, a feature product |
| `store` | bool | `false` | a process plugin's feature product's alone; see below |
| `piece_s` | int | none | 1 or more, on a product a `[[sources]]` row reads at `history`: the longest span, in seconds, one `history` call is asked, counted at the default of an int word `span_ms`; see below |
| `reach_s` | int | none | 1 or more, on a product a `[[sources]]` row reads at `history`: how far before now, in seconds, `history` is asked at all; see below |
| `model` | string | a product with an `estimated` column | 1 to 1,000 characters: how those columns are computed |
| `words` | tables | none | the query words it takes beyond the kernel's |
| `columns` | tables | required, at least one | the row objects' keys, in order |
| `needs` | tables | none | the data its sources read to compute it, each a [`needs`](#needs) row |
| `figures` | `footprint` | none | a `cells` product's: the kernel's [figures](#figures) over each folded slice |

A product read at `history` declares `ts_utc`, a non-nullable `int` column of epoch seconds, shape or not.

### `[[products.columns]]`

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z0-9_]+$`, declared once; never `knowable_utc`, `recorded`, `version`, `stated` (the kernel serves them on every row) or `forming` (an `every`, `timeframe` or `grid` read adds it) |
| `type` | string | required | `string`, `int`, `float`, `decimal`, `bool`, `date` (`YYYY-MM-DD`), `list<float>`, `list<decimal>` or `list<int>` |
| `nullable` | bool | `false` | whether a row may hold `null` |
| `unit` | string | none | `price`, `usd`, `shares`, `contracts`, `ratio`, `percent` or `count`; on an `int`, `float`, `decimal` or list column alone. A [sum](../reference/wire.md#sums) is worked out by it, so a written plugin's next version that starts or stops stating `percent` on a column is refused |
| `estimated` | bool | `false` | computed under the product's `model`, not observed |
| `fold` | `sum` | none | a `cells` product's `int`, `float` or list column, or a `values` product's `int` or `float` column, other than `ts_utc`, `ts_ms`, `span_ms`, `step` and `price`; the kernel sums it over a time slice, a list per price and a scalar over the slice, where it takes the max per price (`cells`) and the last row's scalars otherwise ([What a layer reads](layer.md#what-a-layer-reads)) |
| `doc` | string | none | one sentence on what the column holds |

### `[[products.words]]`

A `Word` row, also a layer's `style` row.

| Key | Type | Required | Rule |
|---|---|---|---|
| `name` | string | required | `^[a-z_]+$`; a product's word is none the kernel reads on a read: `symbols`, `from`, `to`, `limit`, `provider`, `class`, `refresh`, `wait`, `at`, `cursor`, `store_only`, `timeframe`, `session`, `adjustment`, `first`, `stype`, `legs`, `names`, `desk_id`, `dry_run`, `product`, `type`, `id`, `accounts`, `chart`, `style`, `box`, `reversal`, `lines`, `one_step_back`, `ticks`, `levels`, `every`, `running`, `min_size`, `grid`, `where`, `sort_by`, `calc` |
| `type` | `int`, `float`, `bool`, `string` | required | the value's type; a product read naming a word outside its `type`, `min`, `max` or `values` is `400 bad_ask` |
| `default` | of `type` | required | within `min` and `max`; an `int`'s is an integer |
| `min`, `max` | number | none | on `int` and `float` alone, inclusive, with `min <= default <= max` |
| `values` | string list | none | a `string` word's choices, 1 to 32 distinct, `default` one of them |
| `doc` | string | none | one sentence on what the word changes |

A `cells` product's int word `span_ms` is the width its rows are computed at: the window asks `min`-wide rows, with `every` 0.1, 0.2 or 0.5 s, while a zoomed-in view needs less than its `default` ([What a layer reads](layer.md#what-a-layer-reads)). The store keys rows by words, so each `span_ms` is its own record. On a product that is not stored, an `every` read naming no `span_ms`, or one finer than the step, asks it at the step wherever `min` to `max` admits it, so the backend computes one row a slice.

### `needs`

Schema type `Need`. One input a product, or a script of `[[kernel.indicators]]`, reads. The kernel checks each against your linked providers and serves the answer as `readiness` on the plugin's layers, panes and catalog rows: per class it is read on, the needs no linked provider serves there, each naming the providers that would. A need on a plugin's `<id>.<name>` is served while that plugin is enabled and its product's own needs are. A process plugin's needs also bound its [`[grants] reads`](#grants).

| Key | Type | Required | Rule |
|---|---|---|---|
| `product` | string | required | a core product's word of `GET /get/<product>`, or `<id>.<name>` |
| `span` | `history`, `live` | required | how it is read |
| `class` | string | none | an instrument class word; absent, the chart's |
| `fields` | string list | none | a core product's optional columns it reads, each listed once and one some provider may fill ([data coverage](../reference/coverage/data.md)); a provider serves the need only where it fills each, or the inputs Taji computes it from (an option's `iv` from its `bid` and `ask`, IV rank from `iv`). Never on `<id>.<name>` |
| `back` | string | none | how far back it reads: an earliest day, `YYYY-MM-DD`, or a span back from now, `<n>d`, `<n>w`, `<n>m` or `<n>y` (`10y`); absent, what is held |
| `fresh` | `realtime`, `delayed`, `close` | none | how fresh its rows must be: as they happen, behind by the provider's delay, or as of the last close (closed bars and past rows); absent, as served |
| `optional` | bool | `false` | it computes without this input, which it reads where served (GEX's expected move is empty without daily bars): it names the product for `[grants] reads` and is left out of `readiness` |

```toml
needs = [{ product = "trades", span = "live", fields = ["off_exchange", "size"] }]
needs = [{ product = "earnings", span = "history", back = "10y", fresh = "close" }]
needs = [{ product = "bars", span = "history", optional = true }]
```

### Shapes

A product with `shape` is a feature product. On every shape but `marks` a row is one instant: a second row at one instant, pushed or answered, is dropped, and `plugin check`'s `rows` FAILs it. On `marks` a row is one event: rows sharing an instant are all kept. Every shape declares `ts_utc`, a non-nullable `int`; `cells` and `marks` may also declare `ts_ms` (epoch milliseconds), a non-nullable `int`.

| `shape` | One row is | Required columns besides `ts_utc` | Stock renderer |
|---|---|---|---|
| `values` | scalars at an instant | one or more `int`, `float` or `decimal` | `taji.levels`, `taji.columns`, `taji.stats`, `taji.marks` |
| `profile` | a by-price distribution | `price: list<decimal>`, `value: list<float>` | `taji.profile` |
| `cells` | one time column of a price grid | `span_ms: int`, `price: list<decimal>`, `value: list<float>` | `taji.heatmap`, `taji.footprint`, `taji.stats`; `taji.volume_profile` with [`figures`](#figures) |
| `marks` | one event | `price: decimal`, `size: float` | `taji.bubbles`, `taji.marks` |

`store` makes the kernel record the product's rows, pushed or answered, per item and words, asking `history` only for unrecorded spans, or for the whole span under `refresh`. The record holds no plugin version, so an upgrade recomputes none, each row's `version` naming its computer. A stored product your sources serve `live` alone is read from the rows you pushed, `history` never asked.

`piece_s` cuts what a read lacks into pieces on a UTC grid of that many seconds, one `history` call each (on a product declaring an int word `span_ms`, seconds of its default column: a read at `span_ms` twice the default is cut into pieces twice as long, so each call is asked as many columns), newest first, each recorded as it lands, so a long backfill fills from now backwards and keeps what it fetched if a piece fails. `reach_s` bounds the walk: the part of a read older than that before now is never asked, and answers what is recorded there alone. Without them, one call is asked the whole span. A stored product's pushed row is the record of its second: an answer's rows in a second holding one are dropped, so a live handler that drops the partial first second of its feed leaves that second to `history` whole. A stored product's `history` refused `501 not_served`, as where it reads trades no linked provider serves at history, answers its piece no row, and the rows live pushed there answer it.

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
words = [{ name = "floor", type = "float", default = 10.0, min = 0.0, doc = "Hide cells under this size." }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "ts_ms", type = "int" },
  { name = "span_ms", type = "int" },
  { name = "price", type = "list<decimal>" },
  { name = "value", type = "list<float>", unit = "contracts" },
]
```

### Figures

`figures = "footprint"` makes the kernel compute a footprint's figures over each slice of a folded read or stream (`every`, `timeframe` or `grid`, [What a layer reads](layer.md#what-a-layer-reads)) from the slice's summed rows. The product is a `cells` one declaring `buy`, `sell` and `value` as `list<float>` with `fold = "sum"`; `value` holds every print's size, unknown side included. Parsed, its `words` and `columns` gain the kernel's below, so the catalog, `GET /read/plugins`, the layer's settings and `plugin check` see them as served; a word or column of one of these names in the manifest is refused (`product footprint: figure word row is the kernel's: drop it`, `figure column poc`).

The words are the fold's alone: they are in no store key and no ask to your backend, and a read with no fold ignores them. A value outside its bounds, or one the kernel cannot hold, is `400 bad_ask` naming the word.

| Word | Type | Default | Bounds | Changes |
|---|---|---|---|---|
| `row` | float | 0 | 0 to 10⁹ | the height of a row in price, a whole number of ticks where the tick is known; 0 is the tick, else the smallest gap between two traded prices |
| `imbalance` | float | 3 | 1 to 100 | the ratio of a side's size to the diagonal opposite side's that flags an imbalance |
| `imbalance_min` | float | 0 | 0 to 10¹² | the least size that flags an imbalance; 0 is the slice's mean size a cell |
| `stack` | int | 3 | 2 to 20 | the adjacent flagged rows that make a stack |

Each column is nullable, null on a base row and filled on a folded one; the lists run over the folded row's `price`, a row's low edge each:

| Column | Type | Holds |
|---|---|---|
| `row` | decimal, `price` | the row height the figures were computed at |
| `poc` | decimal, `price` | the price row with the most size |
| `vah`, `val` | decimal, `price` | the highest and lowest price rows of the 70% value area |
| `volume` | float | the size traded over the slice |
| `delta` | float, estimated | buy size less sell size over the slice |
| `max_delta`, `min_delta` | float, estimated | the largest running delta of the slice, at least 0, and the smallest, at most 0 |
| `stacks_buy`, `stacks_sell` | int, estimated | the stacked buy and sell imbalance runs |
| `delta_at` | `list<float>`, estimated | buy less sell at each price row |
| `imbalance_buy`, `imbalance_sell` | `list<int>`, estimated | 1 where a price row is a buy or sell imbalance, else 0 |
| `stack_buy`, `stack_sell` | `list<int>`, estimated | the length of the buy or sell stack through a price row, else 0 |

How each is computed is [Order flow's](../../plugins/taji-orderflow/README.md) page's.

## `[ui]`

Schema types `Ui`, `UiPane`, `UiItem` and `UiLayer`. The window half: panes and menu items drawn in sandboxed frames, and chart layers. See [a plugin's window half](window.md). It declares at least one row, needs `taji`, and holds at most 32 rows in each table. Every `kind` and `id` is `<id>.<word>`, `<word>` of `^[a-z0-9_]+$`, unique in its table; every `label` is 1 to 40 characters with no control character. A plugin with panes or items ships a `ui` directory holding `index.js` and each pane's `icon`; layers alone need no frame.

`trades` (bool, default `false`) grants the plugin's panes every account's trading reads, the `positions` stream and the four draft verbs; a pane's place always waits for your approval ([Orders from a pane](window.md#orders-from-a-pane)). The Plugins card and the pane head show it.

### `[[ui.panes]]`

| Key | Type | Required | Rule |
|---|---|---|---|
| `kind` | string | required | the pane kind's word |
| `label` | string | required | the name the window shows |
| `description` | string | none | what the pane shows, one sentence of at most 200 characters, no control character: the catalog's line under its label |
| `reads` | string list | none | the `GET` routes the pane draws as the wire's route table spells them (`/get/bars`, `/read/desk/<id>/layout`), unique, `^/[^\s?#]+$`. `GET /read/desk/<id>/layout` carries them per pane; install refuses 400 `reads` unless the table or the plugin's own products (`/get/<id>.<name>`) hold each |
| `icon` | string | none | the dock's and the gallery's glyph: `ui/<name>.svg` or `.png` |
| `page` | bool | `false` | the left bar opens the pane on the active desk under its own icon and label, as it opens Taji's own views, and a phone shows none; more than 4 of a plugin's panes is refused. Installing asks your consent to each with the line `Adds “<label>” to Taji's left bar as a page.`; a plugin your agent writes adds its pages with no consent asked, as it starts with none ([P6](../architecture/constraints.md#p6-installing-a-plugin-is-your-act-a-plugin-your-agent-writes-starts-named-and-you-stop-it)) |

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
| `renderer` | string | required | a stock renderer of the product's shape (table above) or `ui/<name>.js`; `taji.volume_profile` on a product declaring `figures` alone |
| `shader` | string | none | `ui/<name>.wgsl`; refused with `taji.heatmap`, `taji.bubbles`, `taji.footprint`, `taji.volume_profile`, `taji.stats`, `taji.marks` and `taji.levels` |
| `slot` | `behind`, `above`, `dock`, `main`, `foot` | `above` | under the price series, over it, inside the plot at the price axis, after the `behind` layers under a narrowed candle, as the footprint draws, or in the volume band's strip at the plot's foot; `taji.columns` and `taji.stats` are refused off `foot` (`taji.stats draws in the foot slot: set slot = "foot"`), `taji.marks` off `behind` and `above` |
| `future` | bool | `false` | its rows lie past now: the window reads it to the view's right edge ([What a layer reads](layer.md#what-a-layer-reads)) |
| `bars` | bool | `false` | its read folds onto the chart's bars in any slot, as a `main` layer's ([What a layer reads](layer.md#what-a-layer-reads)); `taji.stats` always reads `true`, refused `false` (`taji.stats draws per bar: drop bars = false`) |
| `height` | int | none | a `foot` layer's strip, 12 to 240 CSS px; refused off `foot` |
| `style` | `Word` rows | none | its settings, held to a product word's rules |
| `marks` | `[[ui.layers.marks]]` rows | none | `taji.marks`'s marks, 1 to 8, below; required with `taji.marks` and refused with any other renderer |

```toml
[ui]
items = [{ slot = "chart.menu@1", id = "acme.refresh", label = "Refresh Acme", order = 10 }]
layers = [{ id = "acme.heat", label = "Acme heat", product = "acme.heat", renderer = "taji.heatmap", slot = "behind" }]
```

#### `[[ui.layers.marks]]`

One mark of a `taji.marks` layer, drawn once a row; [Draw marks](layer.md#draw-marks) says what each kind draws. A column a field names is one of the product's declared `columns`, else the manifest refuses it, naming the mark by its place and kind, the column and the columns the product serves.

| Key | Type | Required, default | Rule |
|---|---|---|---|
| `mark` | `rect`, `band`, `segment`, `circle`, `label` | required | what it draws |
| `y` | string | required | a price column: `int`, `float` or `decimal` with `unit = "price"` |
| `y2` | string | `rect` and `band` require it; none | a price column, as `y`; a `segment`'s needs `x2`; refused on `circle` and `label` |
| `x` | string | none, the row's instant | an `int` column of epoch seconds named `<word>_utc`; refused on `band` |
| `x2` | string | none, the view's right edge | as `x`; refused on `band`, `circle` and `label` |
| `text` | string | `label` requires it; none | a `string`, `int`, `float` or `decimal` column; refused on every other kind |
| `tone` | `up`, `down`, `ink`, `accent`, `muted` | none, `accent` | a theme colour; refused with `side` and on `label` |
| `side` | string | none | an `int` or `float` column: above 0 `up`, below 0 `down`, else `muted`; refused with `tone` and on `label` |
| `width` | int | `1` | a `segment`'s px, 1 to 3; refused on every other kind |
| `dash` | bool | `false` | a `segment` dashed; refused on every other kind |
| `r` | int | `4` | a `circle`'s radius in px, 2 to 12; refused on every other kind |

```toml
marks = [{ mark = "rect", x2 = "until_utc", y = "low", y2 = "high", side = "bias" }]
```

## Example

A complete feature plugin: a Rust process with its own product read live, a chart layer, an indicator and a skill fragment. It is [Build a feature plugin](feature.md)'s, which a kernel loads and plays each time its example is captured:

```toml file="examples/feature/toy/taji-plugin.toml" title="taji-plugin.toml"
id = "toy"
name = "toy"
version = "0.1.0"
taji = ">=0.4, <0.5"
skill = ["SKILL.md"]

[process]
run = ["toy"]

[grants]
reads = ["chains"]

[[sources]]
id = "toy"
reads = [
  { class = "index", product = "toy.levels", span = "live", delay_s = 0 },
  { class = "equity", product = "toy.levels", span = "live", delay_s = 0 },
]

[[products]]
name = "levels"
description = "Call and put open-interest peak strikes and put/call OI ratio from option chains."
shape = "values"
store = true
model = "From each chain snapshot's contracts with open interest at least min_oi: call_peak and put_peak are the strikes holding the most call and put open interest; put_call is total put open interest divided by total call open interest."
needs = [{ product = "chains", span = "history", fields = ["open_interest"] }]
words = [
  { name = "min_oi", type = "int", default = 0, min = 0, doc = "Minimum contract open interest to include." },
]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "spot", type = "decimal", unit = "price" },
  { name = "call_peak", type = "decimal", unit = "price", nullable = true, doc = "Strike holding the most call open interest." },
  { name = "put_peak", type = "decimal", unit = "price", nullable = true, doc = "Strike holding the most put open interest." },
  { name = "put_call", type = "float", unit = "ratio", nullable = true, doc = "Total put open interest divided by total call open interest." },
]

[[ui.layers]]
id = "toy.peaks"
label = "OI peaks"
product = "toy.levels"
renderer = "taji.levels"
slot = "above"
style = [
  { name = "columns", type = "string", default = "call_peak,put_peak", doc = "Which price columns draw, comma-separated." },
  { name = "emphasis", type = "string", default = "call_peak", doc = "The column drawn solid in the accent." },
]

[[kernel.indicators]]
name = "toy_ratio"
source = "indicators/toy_ratio.rs"
```

The [`[[link]]`](#link) and [`[sign_in]`](#sign_in) tables of a signed-in source are in `plugins/pyvendor/taji-plugin.toml`, the keyed Python source `engine/crates/taji/scripts/python_gate.sh` links and reads.

## See also

- [Plugins](README.md): the map of the plugin docs.
- [The protocol](protocol.md): `taji-plugin/1`, what a process speaks.
- [A plugin's window half](window.md): what `[ui]` draws with.
- [Draw a chart layer](layer.md): `[[ui.layers]]`, taught through a plugin.
