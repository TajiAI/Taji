# Configuration

Set an environment variable before you start `taji`, or a [setting](#settings) in `<state dir>/settings.json`.

| Name | Default | What it does |
|---|---|---|
| [`TAJI_STATE_DIR`](#taji_state_dir) | Per OS | Where Taji keeps your files |
| [`TAJI_STORE_DIR`](#taji_store_dir) | Per OS | The market data store |
| [`TAJI_HOME`](#taji_home) | `~/.taji` | Holds `skills` and `digest` |
| [`TAJI_STATELESS`](#taji_stateless) | Unset | `1` starts every launch fresh |
| [`TAJI_WIRE`](#taji_wire) | Unset | The wire's port |
| [`TAJI_HEADLESS`](#taji_headless) | Unset | Runs the kernel with no window |
| [`TAJI_DEV_UNLOCK`](#taji_dev_unlock) | Unset | `1` opens a test state's vault with no one at the device |
| [`TAJI_BIN`](#taji_bin) | The package's kernel | The kernel the window and the bridge start |
| [`TAJI_WINDOW`](#taji_window) | The package's window | A source tree's `window/` to run |
| [`TAJI_UI_DIR`](#taji_ui_dir) | The embedded page | Serves the page from a directory |
| [`TAJI_SYMBOL`](#taji_symbol) | `equity:SPY` | The first chart's symbol |
| [`TAJI_TIMEFRAME`](#taji_timeframe) | `D` | The first chart's interval |
| [`TAJI_SNAPSHOT`](#taji_snapshot) | Unset | Boots from a desk recording |
| [`TAJI_SNAPSHOT_OUT`](#taji_snapshot_out) | Unset | Writes a desk recording at quit |
| [`TAJI_LOGO_URL`](#taji_logo_url) | `https://logos.taji.is` | Where symbol logos come from |
| [`TAJI_NO_UPDATE_CHECK`](#taji_no_update_check) | Unset | `1` never checks for an update |
| [`TAJI_NO_REPORT`](#taji_no_report) | Unset | `1` sends no problem report |
| [`TAJI_BUNDLED`](#taji_bundled) | The package's `plugins/` | The plugins shipped with Taji |
| [`TAJI_PLUGINS`](#taji_plugins) | Unset | A directory of your process plugins |
| [`TAJI_PYTHON`](#taji_python) | The package's `python/` | The Python that plugins run on |
| [`TAJI_UNSANDBOXED`](#taji_unsandboxed) | Unset | Debug builds: plugins run unconfined |
| [`TAJI_CLOCK`](#taji_clock) | The real clock | Debug builds: a pinned clock |
| [`TAJI_REGISTRY_KEY`](#taji_registry_key) | Unset | The plugin registry's public key |
| [`TAJI_OUTCOME_WAIT_MS`](#taji_outcome_wait_ms) | `15000` | How long the bridge waits for a venue's answer |

A packaged Taji started with any of `TAJI_STATE_DIR`, `TAJI_STORE_DIR` or `TAJI_HOME` set leaves your agents' configs and the Windows Start Menu shortcut alone: it repoints no agent at itself at boot, though **Connect** still registers it.

Each variable and setting below is one heading: what it does, its default and one snippet.

## Environment variables

Each snippet sets the variable for one launch; `taji` is the kernel binary (`target/debug/taji` in a source build), and `TAJI_HEADLESS=1` keeps the example off the window.

### `TAJI_STATE_DIR`

The state dir, where the kernel keeps every file of yours ([below](#state-dir-and-taji-home)). Its files are owner-only on Unix; on Windows they take the directory's ACL, so keep it under your profile.

Default: macOS `~/Library/Application Support/Taji`; Linux `~/.local/share/taji`, or `$XDG_DATA_HOME/taji` when that is absolute; Windows `%LOCALAPPDATA%\Taji`. Empty counts as unset.

```sh
TAJI_STATE_DIR="$(mktemp -d)" TAJI_HEADLESS=1 taji
```

### `TAJI_STORE_DIR`

The market data store.

Default: macOS and Linux `~/.local/share/taji/store`, on Linux `$XDG_DATA_HOME/taji/store` when that is absolute; Windows `%LOCALAPPDATA%\Taji\store`. Empty counts as unset.

```sh
TAJI_STORE_DIR="$(mktemp -d)" TAJI_HEADLESS=1 taji
```

### `TAJI_HOME`

Taji's home, which holds `skills` and `digest` ([below](#state-dir-and-taji-home)).

Default: `~/.taji`; Windows `%USERPROFILE%\.taji`. With no home directory and no `TAJI_HOME`, Taji says `no home directory is known: set TAJI_HOME to an absolute path`.

```sh
TAJI_HOME="$(mktemp -d)" TAJI_HEADLESS=1 taji
```

### `TAJI_STATELESS`

`1` keeps no desks, active desk or zone: every launch starts fresh.

Default: unset, so the kernel keeps them. Any value but `1` is unset.

```sh
TAJI_STATELESS=1 TAJI_HEADLESS=1 taji
```

### `TAJI_WIRE`

The wire's port. `0` takes a free port and writes it to `<state dir>/wire-port`, which every client reads.

Default: unset: a headless kernel opens no listener, and `taji ui`, `taji quit` and the bridge use the state dir's `wire-port` when it exists, else 7780. A value that is no port, or a port already taken, ends the boot.

```sh
TAJI_WIRE=0 TAJI_HEADLESS=1 taji
```

### `TAJI_HEADLESS`

Set to any value, the kernel runs with no window.

Default: unset: bare `taji` is `taji ui`.

```sh
TAJI_HEADLESS=1 taji
```

### `TAJI_DEV_UNLOCK`

`1`, with `TAJI_STATE_DIR` naming a dir other than your own state (an empty one, or one naming yours, leaves it off), keeps the vault's device secret in `<state dir>/secrets/dev-unlock` at the next Touch ID or Windows Hello unlock, and opens the vault from it at every later boot, headless or windowed, and at every later device unlock, with no prompt. A vault sealed while it is set gets a software device slot in place of Touch ID or Windows Hello, its secret written to the file at once, so that state never asks the device. A new device slot or a forgotten vault removes the file, and a secret the slot refuses is removed and the next unlock asks the device. The file opens the vault to anything that reads the state dir, so never set it on the state that holds real money's links. While the file exists a live link is refused `no_device`, whatever the slot, since nothing then proves you are at the device; enroll a device, which removes the file, to link live again.

Default: unset. Any value but `1` is unset; set without `TAJI_STATE_DIR`, it is ignored with a warning, so your own state never keeps the file.

```sh
TAJI_STATE_DIR="$(mktemp -d)" TAJI_DEV_UNLOCK=1 TAJI_HEADLESS=1 taji
```

### `TAJI_BIN`

The kernel binary the window and the bridge start; `taji ui` sets it to itself when it is unset.

Default: the packaged window's `resources/bin/taji`, and for the bridge the kernel that runs `taji mcp`. A source window with none quits and asks for it.

```sh
TAJI_BIN=/path/to/taji taji mcp
```

### `TAJI_WINDOW`

The `window/` directory of a source tree, which `taji ui` runs as an unkeyed window instead of asking the kernel.

Default: unset: the package's window binary. A debug kernel finds `<repo>/window` itself.

```sh
TAJI_WINDOW="$PWD/window" taji ui
```

### `TAJI_UI_DIR`

Serves the page from this directory instead of the embedded bundle; a file it lacks is 404.

Default: unset: the bundle embedded in the kernel.

```sh
TAJI_UI_DIR="$PWD/ui/dist" TAJI_WIRE=0 TAJI_HEADLESS=1 taji
```

### `TAJI_SYMBOL`

The first chart's symbol, an item such as `equity:SPY`. One that is no instrument refuses the boot.

Default: `equity:SPY`.

```sh
TAJI_SYMBOL=equity:AAPL TAJI_HEADLESS=1 taji
```

### `TAJI_TIMEFRAME`

The first chart's interval, as an interval word: `5m`, `4h`, `D`, `W`, `M`, `Y`.

Default: `D`; a word that is no interval reads as `D`.

```sh
TAJI_TIMEFRAME=4h TAJI_HEADLESS=1 taji
```

### `TAJI_SNAPSHOT`

A directory holding a desk recording (`TAJI_SNAPSHOT_OUT`'s): the kernel boots from it alone, opening no store, subscribing to nothing and trading from nothing. A directory that does not load boots with no desk.

Default: unset.

```sh
TAJI_SNAPSHOT="$PWD/recording" TAJI_HEADLESS=1 taji
```

### `TAJI_SNAPSHOT_OUT`

A directory the kernel writes the active desk's tree to when it quits, after its last flush.

Default: unset: nothing is written.

```sh
TAJI_SNAPSHOT_OUT="$PWD/recording" TAJI_HEADLESS=1 taji
```

### `TAJI_LOGO_URL`

The logo service the kernel relays symbol logos from. Empty turns logos off.

Default: `https://logos.taji.is`.

```sh
TAJI_LOGO_URL= TAJI_HEADLESS=1 taji
```

### `TAJI_NO_UPDATE_CHECK`

`1` never asks for an update.

Default: unset: the kernel asks at boot and every 24 hours. Any value but `1` is unset.

```sh
TAJI_NO_UPDATE_CHECK=1 TAJI_HEADLESS=1 taji
```

### `TAJI_NO_REPORT`

`1` refuses `report/send`: no report leaves this machine.

Default: unset. Any value but `1` is unset.

```sh
TAJI_NO_REPORT=1 TAJI_HEADLESS=1 taji
```

### `TAJI_BUNDLED`

The directory of plugins shipped with Taji (GEX, Order flow, Dark pool and Sector heatmap), each loaded at boot as part of the build.

A `TAJI_PLUGINS` plugin of the same id loads instead, unless the package's own `plugins/` holds that id, whatever this names. Then the `TAJI_PLUGINS` copy is refused, as is a `TAJI_PLUGINS` plugin of another id whose `claims` overlap that plugin's.

Where this names another directory, a plugin there whose id or `claims` the package's own `plugins/` holds is refused too, and the package's copy, outside this directory, does not load.

Default: the package's `plugins/` beside the kernel's `bin/`; none for a source build's kernel, unless set (`make dev` sets it to `target/bundled`). Empty loads none.

```sh
TAJI_BUNDLED="$PWD/target/bundled" TAJI_HEADLESS=1 taji
```

### `TAJI_PLUGINS`

A directory of process plugins, each with a `taji-plugin.toml` holding a `[process]` table ([plugins](../plugins/README.md)). A plugin here whose id a shipped one holds ([`TAJI_BUNDLED`](#taji_bundled)) loads instead of the shipped copy, unless the package's own `plugins/` beside the kernel's `bin/` holds that id: then it is a refused row naming the package. One whose `taji-plugin.toml` does not parse is a refused row under its directory's name, `reason` the parser's sentence, and holds no id: a shipped or installed plugin of that id loads.

Default: unset: no plugin loads from a directory.

```sh
TAJI_PLUGINS="$PWD/plugins" TAJI_HEADLESS=1 taji
```

### `TAJI_PYTHON`

The Python runtime the Python sources and plugins run on.

Default: the package's `python/` beside the kernel's `bin/`; a debug build's `<repo>/.python`.

```sh
TAJI_PYTHON="$PWD/.python" TAJI_HEADLESS=1 taji
```

### `TAJI_UNSANDBOXED`

`1`, in a debug build only, runs process plugins and Python sources with no confinement.

Default: unset: confined. A release build ignores it.

```sh
TAJI_UNSANDBOXED=1 TAJI_HEADLESS=1 target/debug/taji
```

### `TAJI_CLOCK`

An RFC 3339 instant, in a debug build only, in one of three forms:

- `<instant>` is frozen: every read of the wall clock, in every process given the value, is that instant for the whole run, and a duration the kernel measures and an answer carries reads `0.0`.
- `<instant>@<unix seconds>` flows: the real moment the pin was set, seconds possibly fractional. The clock reads the instant at that anchor and time passes from there, so every process agrees on now however late it starts.
- `<instant>@ready` stands at the instant until `POST /verb/clock/start` (the `local` token) or the kernel's first spawn of a process plugin, and flows from there: a test's lead to a moment need not cover its setup. A wait the kernel computes from the clock before then ends early.

A value that is none of these panics. The kernel passes the pin to the process plugins it spawns, a `@ready` one as `<instant>@<unix seconds>` of its start.

Under either form the kernel mints ids from a counter, not from randomness or the clock: an id's time is the pin's millisecond, then a hash of what it identifies, then its count among that kind's ids. So the same run mints the same ids every time.

A pinned kernel runs on new state: a restart on kept state counts from 1 again and mints ids the state already holds. `docs_capture.sh` freezes every example's clock, and flows it only for an example whose call carries `at`.

Default: unset: the real clock. A release build ignores it.

```sh
TAJI_CLOCK=2026-12-04T15:30:00Z TAJI_HEADLESS=1 target/debug/taji
TAJI_CLOCK=2026-12-04T15:30:00Z@$(date +%s) TAJI_HEADLESS=1 target/debug/taji
```

### `TAJI_REGISTRY_KEY`

The registry's ed25519 public key, 64 hex digits (`taji registry keygen <file>` prints one). A build with it set compiles it in; a debug build reads the environment first.

Default: unset. A release build sets none, so a released kernel installs from no registry.

```sh
TAJI_REGISTRY_KEY="$(taji registry keygen registry.key)" TAJI_HEADLESS=1 target/debug/taji
```

### `TAJI_OUTCOME_WAIT_MS`

Milliseconds a bridge call answered 202 waits for the venue's own answer.

Default: `15000`.

```sh
TAJI_OUTCOME_WAIT_MS=30000 taji mcp
```

## Set for a process plugin

The kernel sets three variables for a process plugin and reads none of them. The plugin's environment is these, `HOME` and `TMPDIR` in its own directories, and the proxy variables; of the kernel's, only a debug kernel's `TAJI_CLOCK` ([`taji-plugin/1`](../plugins/protocol.md#the-process) lists each).

Each snippet is the plugin reading it, in Python.

### `TAJI_PLUGIN`

The plugin's id.

Default: always set.

```python
os.environ["TAJI_PLUGIN"]
```

### `TAJI_RELAY`

`1` when the manifest declares sign-in: the relay is at `HTTP_PROXY`'s address.

Default: unset.

```python
relay = os.environ.get("TAJI_RELAY") == "1"
```

### `TAJI_SITE`

The directory of the plugin's locked Python packages.

Default: unset: the plugin has no locked Python environment.

```python
os.environ["TAJI_SITE"]
```

## Settings

`<state dir>/settings.json` is one JSON object, read with `GET /read/ui/settings` and written with `POST /verb/ui/settings/set {"key", "value"}`; `null` removes a key. Each snippet is the key as the file holds it.

A key is 1 to 128 of `a-z 0-9 . _ -`; a value is at most 256 KiB, the file 4 MiB. A file that does not read or parse moves to `settings.json.bad` and the kernel starts empty. The window keeps its own memory (panel sizes, favourites, templates) under other `taji.` and `voice.` keys. A set whose value is not what a key below takes, or whose key is neither below nor under `taji.`, `voice.` or `plugin.`, is refused 400 `bad_ask`, naming the key.

### `data.<id>`

`false` turns that source's data off; its accounts stay linked.

Default: unset, so the source is on; `true` and `null` turn it on.

```json
{"data.yahoo": false}
```

### `data.robinhood-agentic.window`

`true` turns on [Robinhood Legend](../../plugins/robinhood-agentic/README.md#the-robinhood-legend-window), read in a Chrome window Taji keeps.

Default: unset, so it is off.

```json
{"data.robinhood-agentic.window": true}
```

### `recorder_off`

`true` stops the recorder: the chains it reads at each session close, the products it holds a subscription to with no window, and the tape ([What does the recorder keep with no window?](../architecture/data.md#what-does-the-recorder-keep-with-no-window)).

Default: unset, so the recorder is on; `false` and `null` leave it on.

```json
{"recorder_off": true}
```

### `recorder_tape`

The items whose tape the recorder keeps with no window ([What does the recorder keep with no window?](../architecture/data.md#what-does-the-recorder-keep-with-no-window)):

- each one's quote and prints, a row a second, read back with `tape=1s`;
- its whole book and every print, into the flow store, read back with `get/depth`'s `tape=<width>` (`100ms` to `1d`) and `get/trades`' `tape=ticks`.

Each item holds three standing streams, so it is named here, never taken from a watchlist. The symbol of a pane, active or shelved, holding an order-flow layer that draws the book or the prints is taped beside them without being named.

A set stores each item by its name (`index:SPX` as `index:$SPX`); an entry that is no item is kept as written and listed on `GET /read/recorder` as `refused: "not an item"`.

Default: unset, so nothing is taped.

```json
{"recorder_tape": ["equity:SPY", "future:ESZ26"]}
```

### `recorder_tape_days`

The days of tape kept, a positive integer: the newest UTC day recorded and this many recorded before it. Older rows and recorded flow-store days are pruned at the recorder's first pass and at each session close. A day with nothing recorded does not count, so neither time away nor a clock set to a wrong date deletes your tape.

Default: unset, so 30; any value that is no positive integer reads as 30.

```json
{"recorder_tape_days": 30}
```

### `recorder_tape_gb`

The gigabytes of recorded books and prints the flow store keeps across every taped symbol, a positive number: past it, at the recorder's first pass and at each session close, its oldest recorded UTC days are dropped whole until it fits. Bought spans are not counted and never dropped.

Default: unset, so 20; any value that is no positive number reads as 20.

```json
{"recorder_tape_gb": 20}
```

### `taji.trading`

The chart's Trading settings, an object. Its `one_click` is the one gate before an order is sent unconfirmed; an agent's set waits for your approval.

Default: unset: `one_click` is `false`.

```json
{"taji.trading": {"one_click": false}}
```

### `taji.plugins.registry`

The local registry plugins install from, an absolute `file://` directory; an agent's set waits for your approval.

Default: unset: none, and `GET /read/plugins/index` answers `503 no_registry`.

```json
{"taji.plugins.registry": "file:///path/to/registry"}
```

### `taji.keys`

The hotkeys you changed: an object of shortcut id to chord, `null` for no key; an agent's set waits for your approval.

Default: unset: each shortcut's own chord.

```json
{"taji.keys": {"alert": null}}
```

### `taji.open_at_login`

Whether the installed app starts when you log in, with no window ([Open at login](../guide/app.md#open-at-login)); an agent's set waits for your approval. Turning it off in your system's own login settings sets it to `false` the next time Taji opens.

Default: unset: `false`.

```json
{"taji.open_at_login": true}
```

### `taji.agent.wakes`

The tools and strategies whose trouble starts a turn of your agent ([Events that start your agent](../guide/agent.md#events-that-start-your-agent)): `plugins`, the ids of tools your agent wrote, whose fault starts one; `strategies`, `<desk>/<plugin>/<name>` keys, whose hold by Taji starts one. An agent's set waits for your approval.

Default: unset: none.

```json
{"taji.agent.wakes": {"plugins": ["movers"], "strategies": ["d1/orb/orb"]}}
```

### `update_url`

A page naming the latest version, as `{"version": "x.y.z"}` or GitHub's `{"tag_name": "vx.y.z"}`; an agent's set waits for your approval.

Default: the URL the build carries: GitHub's latest-release API in an installer, none in a source build. `""` asks nothing.

```json
{"update_url": ""}
```

### `report_url`

The site a report goes to on your yes; an agent's set waits for your approval.

Default: unset: none, and `report/send` answers 409 `report_url`.

```json
{"report_url": "https://example.com/reports"}
```

### `ui.display_tz`

The zone every time is shown in, an IANA name; the kernel keeps it.

Default: `America/New_York`.

```json
{"ui.display_tz": "Europe/London"}
```

### `desks.active`

The active desk's id; the kernel keeps it.

Default: unset: the first desk.

```json
{"desks.active": "<desk id>"}
```

### `desks.order`

The desks' ids, comma-joined, in their order (`POST /verb/desks/order` sets it); the kernel keeps it.

Default: unset: the order the desks load in.

```json
{"desks.order": "<desk id>,<desk id>"}
```

### `chart.session.equity`

The session last chosen on an equity chart, which the next equity chart opens on: `regular`, `extended`, `24h`, `pre` or `post`.

Default: unset: the `default_session` of `GET /read/data/coverage/equity`.

```json
{"chart.session.equity": "24h"}
```

### `chart.session.future`

The session last chosen on a future's chart, which the next one opens on; the words are the equity key's.

Default: unset: the `default_session` of `GET /read/data/coverage/future`.

```json
{"chart.session.future": "regular"}
```

### `plugin.<id>.…`

A plugin pane's own keys, 256 KiB per plugin together; a pane writes only its own plugin's.

Default: unset.

```json
{"plugin.acme.mode": "compact"}
```

## State dir and Taji home

The state dir holds:

- `robinhood-window/`, once Robinhood Legend was turned on: `profile/` (Chrome's profile, a signed-in Robinhood session), `layout`, `lists`. A backup or sync of the state dir copies that session
- `taji.lock`, `version`, `wire-port`, `wire-token` and `agent-token` (new each launch), `taji.log`, `ui.log`, `boot.err` (the stderr of a kernel `taji ui` started, new each start: why one that left before it answered did), `settings.json`
- `agent.json` (when the first MCP request came), `agent-panel.json` (each desk's Agent chats, titles and pins), `agent-text/` (each kept chat's text, for the left bar's search; deleted with its chat or desk), `vault.json` (the vault's lock timer)
- `plugins.json` (the installed plugins' records), `plugins/<id>/` (an installed plugin's package and a process plugin's home), `sources/` (each source's records), `python/` (locked Python environments)
- `secrets/vault.taji`, `accounts/`, `journal/<account>.jsonl`, `sim/` (the `taji_sim` book), `halt/`, `exits.json`, `reports/`, `draft/<account>.json`, `groups/<account>.json`, `plans/<account>/` (a draft or plan that did not read is kept as `<file>.unread-<ms>`, an account that did not is left in place, and a notice names each; linking that account again keeps the file as `<file>.bad`)
- `strategies/<desk>/<id>/<name>/` (each strategy's row, its proposal's snapshot and its state)
- `channels.json`, `flows.json`, `voice.json`, `agent-wakes.json`, `prefer.json` (what you set for each), `indicators/cache/` (compiled indicators), `bun/envs/` (locked npm environments), `run/` (the process ids of Taji's helpers)
- `desks/<slug>/`: `desk.json`, `layout.json` (one that did not read is kept as `layout.json.unread-<ms>`, the desk opens empty and a note on it says so; a desk whose `desk.json` does not read stays closed with its files as they are, and a note on the open desk names it), `notes.jsonl`, `DESK.md`, `documents/`, `indicators/`, `playbooks/` (the playbooks saved on the desk), `studies/` (each study run), `tables/` (each table computed)
- `electron/`, the window's profile; `electron/starting/`, the profile of the page a packaged Taji opened the normal way shows while its kernel boots, its newest step read off `taji.log`
- `remote.json` (the paired phones' passkeys), `tailscale/` (the node session), `install-id`, `loopback-cert.pem` and `loopback-key.pem` (the sign-in callback's certificate), `taji.log.1` (the last run's log), `window.log`, `vault.create.lock`
- `reports/<id>/`: a problem report's `report.json`, and `sent.json` once it is sent
- `adapters/` (the agent adapters Taji installed), `codex/`, `grok/` and `antigravity/` (the homes those agents run in, their session transcripts with them), `agent-login.command` or `agent-login.cmd` (the script that opens an agent's own sign-in)

Only `secrets/vault.taji` is encrypted: every other file is plain, and a backup or sync of the state dir copies it as it is.

The agent's working folders are outside the state dir: `taji-agent/<hash>/<desk>/`, one folder per desk, where an agent's own settings for it land. They sit in the OS's local data dir: `~/Library/Application Support/taji-agent` on macOS, `~/.local/share/taji-agent` on Linux, `%LOCALAPPDATA%\taji-agent` on Windows. Claude Code files each chat's session in its own `~/.claude`.

The Taji home holds `skills` and `digest`, laid at boot from a packaged build's resources; a source build lays nothing, and its agents read `agent/skills/taji`.

## Ports and tokens

Every listener is on `127.0.0.1`. The wire is one port, `TAJI_WIRE`, which serves the page at `/app/`. A process plugin whose manifest names hosts or a relay gets a proxy on a free port only its sandbox reaches. A sign-in through your own app opens a loopback at your registered callback (default `https://127.0.0.1:8182`) while it waits.

Each launch mints four tokens. `wire-token` (scope `local`: the window, `taji quit`, `taji link`, scripts) and `agent-token` (scope `agent`: the MCP bridge) are files in the state dir, readable by their owner only.

The `page` and `sheet` tokens are never written: each is bought with a nonce the window's main process mints under the local token. A relaunch retires all four. What each scope may call: `docs/reference/wire.md`.

## How this page is checked

Source of truth: `engine/`, `window/`, `agent/src/`, `substrate/`, `plugins/` (`engine/crates/taji/src/wire/settings.rs` for settings). `env_vars_documented` in `engine/crates/taji-docs/tests/docs.rs` checks this page against the code both ways: a name here is read somewhere, and a name shipped code reads is here or on the test's short list.

That list holds the `TAJI_` names that belong to tests, benches, the packaging scripts and what one Taji process hands the next.
