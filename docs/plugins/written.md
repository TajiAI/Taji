# Plugins your agent writes

**Your agent can write a plugin as files, in Python or TypeScript, and post them to Taji. The kernel checks them, stores them as a numbered version and starts them, and you read the plugin's product as you read any other, or see its pane in Taji's window.** No restart and no install step: a passing write is serving its rows a few seconds later, and its figures read "untested" until a study tests them.

A written plugin computes or fetches a data product the catalog lacks (a ranking, a model's output, a vendor's series), or draws a pane no stock pane shows. It adds no verb and places no order of its own, and it sees no key. A pane may stage an order in your ticket and ask to send one, and each send waits for you ([what a pane may do with orders](#what-can-a-written-pane-do-with-orders)). What it may declare is less than an installed plugin may (see [what a write refuses](#what-does-a-write-refuse)), and every host it reaches is named in Taji's own window.

```mermaid
flowchart LR
  agent["Your agent"] -->|"write"| check["Check"]
  check -->|"lays"| envs["Packages and checkers"]
  envs -.->|"first time"| registry["PyPI or npm"]
  check -->|"passes"| version["Version N"]
  version -->|"seated"| process["Sandboxed process"]
  process -->|"rows"| reader["Window, agent, studies"]
  version -->|"modules"| pane["Pane, in Taji's window"]
```

Read it from the left. Your agent posts the files. The kernel lays the plugin's packages, from PyPI or npm the first time each is needed, and finds its checkers in the installed Taji (a source build lays them too), then lints, type-checks and runs the code on fixtures, and bundles a pane's TSX with its packages. Code that passes is stored as the next version and seated: its process starts in the OS sandbox, and its rows reach every reader of its product, stamped by the kernel; its pane draws in a sandboxed frame. Code that fails is stored nowhere.

## What is a write?

A write is `POST /verb/plugins/<id>/write` with the plugin's files: `taji-plugin.toml`, the script it runs, a `package.json` where a TypeScript backend or a pane declares packages, and a pane's TSX under `ui/`. The `agent` and `local` tokens may write; a page's token may not.

```json
{
  "base": null,
  "note": "Where each minute closed in its range",
  "files": [
    { "path": "taji-plugin.toml", "text": "id = \"place\"\n…" },
    { "path": "main.py", "text": "import taji\n…" }
  ]
}
```

- **`base`** is the version your agent read, `null` for a new id. A write on any other base is `409 base`, carrying the head, so two writers never overwrite each other unseen.
- **`files`** are 96 at most and 1 MiB of text in all, each path relative and inside the plugin's directory (`400 bad_args` otherwise).
- **`note`** says what the version changes, 1 KiB at most; it is kept with the version for good.
- **`from`**, optional, starts a new id from another written plugin's files (`<other>` for its head, `<other>@<n>` for a version), your `files` replacing the ones their paths name; `chain` starts it from Taji's option chain, or, with `base` a fork's head, re-bases that fork ([fork the option chain](#how-do-you-fork-the-option-chain)).

The answer is `PluginWritten`: `name` (`<id>@<N>`), `version`, `seated` (the version now serving, `null` when the plugin is pinned to another or disabled), `hosts` and `added` (the hosts it reaches, and those the version that last ran did not), `expected_changed` (kernel-written sentences for any expected-answer case this write changed or dropped), and `report`, the check's lines. The write runs off the kernel's turn, so the wire stays live while it checks, and a check that outlives its caller still finishes and stores. A second write to the same id while one checks is `409 busy`; writes to different ids run side by side.

Two more verbs work on the same files. `POST /verb/plugins/<id>/edit` takes `{base, edits: [{file, old, new}], note}`: each `old` must occur exactly once in its file, the edits apply in order to the head's files, and the result is written as a write; if any edit misses, nothing changes and the answer is `400 edit {index, found}`. `POST /verb/plugins/<id>/check` takes `{files}` and runs the check a write would, storing nothing.

## Which kinds can your agent write?

The manifest decides the kind. A process is a backend or a source, by whether it reaches the network; a pane, drawn in Taji's window, stands alone or beside a Python or TypeScript backend, and reads the backend's product as any other ([how your agent writes a pane](#how-does-your-agent-write-a-pane)).

| | Backend | Source |
|---|---|---|
| What it does | computes a product from Taji's data | fetches a product from a vendor |
| Declares | `[grants] reads`, no hosts | `[grants.net] hosts`, `[sign_in]` with its own hosts, or both |
| Its network | none | its own proxy, to the hosts it names |
| A key | none | a marker the relay swaps for your key toward `[sign_in] hosts` alone |
| Its check | `packages`, `lint`, `types`, its rows replayed on fixtures, then any `expected/` cases | `packages`, `lint`, `types`, `manifest`, `hello`, then any `expected/` cases on recorded bodies |
| Its `history` rows | stamped when Taji could know them: `stated: false` | dated by the vendor: `stated: true` |

Both serve their own `[[products]]` alone, read as `GET /get/<id>.<name>`; neither serves a core product such as `bars`. That read takes `where` (`score.gt.1,rank.lt.10`) and `sort_by` (`rank.desc`) over the product's own number columns, which Taji applies to the rows served, as on `get/screener`, and never sends to the plugin; a read too long for one page is refused. A backend may draw its product with a `[[ui.layers]]` row on one of Taji's renderers; `taji.marks` draws rects, bands, segments, circles and labels from its columns ([Draw marks](layer.md#draw-marks)). A source whose key is not yet typed waits: its products' readiness reads `<id>@<N>: waiting for you to type its key`, and the link sheet names the hosts the key is sent to, in Taji's own words, above anything the plugin says.

A source's backfill dates its own rows, which Taji cannot check, so those rows read `stated: true` ([Add a data source](source.md) says how a row's time is set). A study over them leads with `On the source's own times, which Taji cannot check.`, and its badge reads `tested on the source's times:` before its verdict.

## How does a written plugin get its packages?

It declares them, and the kernel resolves them into a lock at the write and lays them into an environment of the plugin's own. Nothing of that environment ships with Taji.

- **Python** lists them in `[process.python] packages`, each a [PEP 508](https://peps.python.org/pep-0508/) requirement by name, with any extras, versions and markers: `packages = ["polars>=1", "pandas"]`. A URL (`x @ https://…`), a path or an option such as `--index-url` is refused, naming its index. The write resolves them with Taji's own `uv` into the version's `requirements.lock`, hashed, universal across operating systems and wheels only, so a package with no binary wheel for this machine fails the check. A source's lock also holds `certifi`, whose bundle is its `SSL_CERT_FILE`. A plugin that declares nothing has the standard library and the `taji` SDK alone.
- **TypeScript**, a backend or a pane, lists them in `package.json`, which holds `dependencies` and nothing but `name`, `version`, `private`, `type` and `description` beside it; each dependency is an npm registry name and a semver range (`"^2.8.1"`), never `file:`, `link:`, `workspace:`, `npm:` or a URL. The write resolves them with Taji's own Bun into the version's `bun.lock`, install scripts not run. A plugin with `[[ui.panes]]` may hold one with or without a `[process]`; beside `[process.python]`, whose packages stay in `[process.python] packages`, it declares the pane's packages alone, and Taji lays both environments. A `dependencies` naming `react`, `react-dom` or anything under `@taji/` is `409 manifest`: `Taji serves <name> to every pane: remove it from package.json`.

Each lock is laid once into `<state dir>/python/envs/<sha256>/` or `<state dir>/bun/envs/<sha256>/`, named by the lock's bytes, so plugins with the same lock share one environment. A write whose declaration equals its head's reuses the head's lock, which costs no network and picks up no newer release. A start that finds its environment gone (state copied to another machine, or the directory deleted) lays it again from the stored lock.

A TypeScript environment is laid with Bun's isolated linker and linked as `node_modules` beside the plugin's script. Only declared packages import by bare name: a package one of them depends on is `Cannot find package` to your code and a type error, so declare what you import. A package that ships no types is `TS7016` under the strict check; declaring its `@types/<name>` fixes it. A package that builds a native addon in its install script is laid without it, and fails the check where it is first loaded.

A pane's packages are bundled into the pane at the write ([what the check runs](#what-does-the-check-run)), so the frame fetches nothing and the pane runs offline. Take Taji's parts from `@taji/plugin/kit`, Base UI included, and declare no `@base-ui/react` of your own: a second copy shares no dismiss or focus context with the kit's `Dialog`, `Menu` and `Popover`, so a kit `Dropdown` inside a package's dialog would not close it.

## What happens offline?

An installed Taji carries the checkers (ruff and ty for Python, `tsc` and Biome for TypeScript), so a write declaring no packages works offline; a source build lays them the first time each language is written, which needs the network once. Every write that declares new packages, a pane's included, needs it to resolve and lay them, and a source always declares `certifi`. The kernel reaches PyPI (`pypi.org`, `files.pythonhosted.org`) or npm (`registry.npmjs.org`) through a proxy that admits that registry alone, from inside the sandbox ([Security](../architecture/security.md)).

When the registry cannot be reached, the write answers `503 network` within the proxy's 10-second connect wait, not after the tool's own retries, and stores nothing:

```text
place needs the network once, to lay its packages: pypi.org could not be reached. Nothing was stored.
```

`its packages` reads `the Python checkers` or `the TypeScript checkers` when a source build lacked those. A write whose packages and checkers are already there needs no network. A start that must lay an environment and cannot puts the same sentence in the plugin's health, kind `network`.

## What does a write refuse?

Each refusal is a sentence that names the member and what to change. A manifest refusal is `409 manifest` and stores nothing.

- **Its runtime.** It declares `[process.python]` with a `.py` script or `[process.bun]` with a `.ts` script, one of them, or no `[process]` and a pane; `[process.python] lock` is the kernel's to write.
- **What written code may not add.** `[[kernel.verbs]]`, `[[kernel.indicators]]` (a written indicator has [its own write](../indicators/README.md)), `[[kernel.fields]]`, a `[[kernel.nodes]]` path holding `{`, `desk_records`, `notices`, `[grants] desks`, `skill`, `[[sidecars]]`, `[process] start = "boot"`, `[process.children]`, `[orders]`, `[[ui.items]]`, a `[[ui.layers]]` row drawn by its own renderer or a shader, `[[link]]` without `[sign_in]`, `[sign_in] posts`, and a `[sign_in] seal` that replaces a typed field (`key`, or `client_id` and `client_secret`).
- **What it reaches.** A `[[sources]]` row reading anything but its own `[[products]]`, a core product included; a wildcard or an address among its hosts (a debug kernel admits a loopback `ip:port`, which tests use), or a host a compiled-in venue reaches, in `[grants.net] hosts` or `[sign_in] hosts`.
- **A pane's files.** `[[ui.panes]]` without `<dir>/ui/plugin.tsx`, naming the file; `<dir>/ui/index.js` or `<dir>/ui/index.css`, a packed pane's files, since the kernel bundles a written pane itself; a `.css` in a directory under `<dir>/ui/`, since a pane's sheets are flat.
- **A pane's packages.** A dependency a pane is served, `react`, `react-dom` or one under `@taji/`, in its `package.json`.
- **On Windows, TypeScript beyond a pane.** `[process.bun]`, and any `dependencies` in `package.json`: Windows' sandbox runs no Bun but a pane's bundling ([oven-sh/bun#48581](https://github.com/oven-sh/bun/issues/48581)), so there a backend is Python and a pane imports what Taji serves it and its own files. A TypeScript backend written elsewhere and carried to Windows is refused at launch with the same sentence.
- **Whose id.** Any `id` but the one written to; `chain`, a pane Taji forks; a first-party provider's, one this build or `TAJI_PLUGINS` holds, one Taji's package ships, or an installed plugin's.
- **Files the kernel or a tool owns.** `requirements.lock`, `bun.lock`, `bun.lockb`, anything under `node_modules` and anything under `.pane`, where the kernel keeps a pane's modules; `pyproject.toml`, `ty.toml`, `ruff.toml`, `.ruff.toml`, `uv.toml`, `biome.json`, `biome.jsonc`, `.biome.json`, `.biome.jsonc`, `tsconfig.json`, `jsconfig.json`, `bunfig.toml`, `.npmrc` and `.env`, any of which would steer a checker or the runtime. A `package.json` under `[process.python]` with no `[[ui.panes]]` is refused too.

## What does the check run?

Every write first runs `packages`: the language's checkers laid, then the version's lock resolved (or the head's reused) and its environment laid; a pane beside a Python backend runs it for both languages, its one line giving each outcome after its declaration's name, `[process.python] packages` then `package.json`. It is the only step that reaches a network. Then, in `<state dir>/plugins/<id>/check-<random>/`, which a passing write renames whole to its version and which is otherwise removed, so what was checked is what is stored (TypeScript's checkers run on a copy beside it, `lint-<pid>-<n>/`, removed after):

1. **`lint`.** Python: `ruff check --isolated --select E9,F`, syntax errors and pyflakes' findings such as an unused import. TypeScript: Biome's recommended correctness rules and, in `ui/`, `noRestrictedImports`: a pane imports `react`, `@taji/plugin`, `@taji/plugin/chart`, `@taji/plugin/kit`, the packages its `package.json` declares and its own files alone, so an undeclared `lodash`, `react-dom`, `@taji/plugin/window`, `node:*`, a URL or a JSON file is refused at its line.
2. **`types`.** Python: ty, against Taji's Python, the SDK and the version's environment. TypeScript: `tsc`, strict, with the ES2024 and DOM libraries and `@taji/process` as the only declarations given, so `Bun.*`, `node:*`, `process` and any undeclared package are type errors at their line. A pane's `.tsx` is in the same project, with React's types, the pane's three declarations and its declared packages in place of `@taji/process`, so a member a pane is not given is `TS2305` at its line.
3. **The fixture steps**, a backend's: `manifest`, `hello`, `rows`, `determinism`, `prefix` and `read`, run as `taji plugin check` runs them ([Build a feature plugin](feature.md)), with `determinism` and `prefix` strict: a skip refuses. Its `get` of `bars` is answered from the kernel's own 1,024 fifteen-minute bars in eight batches of 128, whatever `timeframe` it asks, and of `chains` from the kernel's own option chain; any other product it reads needs a fixture of its own in `fixtures/<product>.jsonl`, or the write is refused naming it.
   A source runs `manifest` and `hello`, with no network and no key (`p.login` is `null`), then any `expected/<case>/` cases on their recorded `bodies/`. A backend runs any `expected/<case>/` cases after `read`, on each case's own `fixtures/` (the kernel's own bars do not replace them). A pane with no `[process]` runs `manifest` alone and refuses any `expected/` directory.

A pane beside a Python backend is checked in both languages: ruff and ty over its `.py` files, Biome and `tsc` over its `.ts` and `.tsx`, their findings in one `lint` and one `types` line.

With `[[ui.panes]]`, a fourth step, **`pane`**, runs beside `lint` and `types`: Taji's own Bun bundles `<dir>/ui/plugin.tsx`, with the files it imports and the packages in the version's environment, into one module. `react`, `@taji/plugin`, `@taji/plugin/chart` and `@taji/plugin/kit`, and `react-dom` for the packages that import it, stay imports the frame serves, so a package's React and the kit's Base UI are the window's one copy; any other `react/…` or `react-dom/…` is a `transform` diagnostic, `<name> is not served to a pane`, and so is a bare import the environment does not hold. A syntax error is a `transform` diagnostic at its line; a source in a directory under `ui/`, or two whose names differ only in case, is a `files` diagnostic at line 0; a bundle over 8 MiB, its code and the CSS of its packages together, is a `bundle` diagnostic at `<dir>/ui/plugin.tsx` line 0, `the pane's bundle is <n> MiB, at most 8: drop or replace a package`, since every version's bundle is kept for good. Once every step passes, the bundle, its source map and its packages' CSS are kept with the version as `.pane/plugin.js`, `.pane/plugin.js.map` and, where a package imported CSS, `.pane/bundle.css`; a files read leaves them out. The pane's sheet is `bundle.css` then each own `ui/<name>.css` in path order, so a pane overrides a package's rules. A fault the window reports is placed at the innermost frame of its stack in the pane's own files, through the map, and a frame inside a package is skipped.

Every checker is a native binary run in the sandbox with no network, reading only the files it checks, the runtime and the environments. A finding answers `422 check`, `reason` `<step>: <file>:<line>:<column> <rule>: <message>` and `report` holding every diagnostic. Written code cannot make its own `lint` and `types` lines read `ok`: the checkers are told to ignore `# noqa` and `# type: ignore`, and a mark a checker would honour anyway (`# ty: ignore`, `no_type_check`, `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck`, `biome-ignore`) is itself a finding at its place.

A checker that cannot run answers `500 checker` naming why, as does a lay on a host whose sandbox refuses a process with a proxy, with the sandbox's sentence. Neither answer stores anything.

## How is a version held to an answer you know?

The steps above say a plugin is well behaved, not that it computes what you meant. So a version may carry expected answers: `expected/<case>/answer.json` names a product, an item, a span and the rows somebody knows: a figure as text (`"1.50"`), so its last digit is kept, or a whole number, and an instant as an integer. Beside it, a source keeps what its vendor answered (`bodies/`, handed to the handler as `ask["bodies"]`, since the check has no network), and a backend keeps its own `fixtures/` ([the form](../../agent/skills/taji/references/written.md#expected-answers)). A case shows that a source reads and computes its vendor's answer rightly, not that its fetch works.

Every new version runs its cases before it is stored, and one that answers otherwise is `422 check` and stores nothing, its `reason` naming the case, the instant, both figures and who gave the answer:

```text
expected: two-prints: `short_interest` at 2026-01-30 expected 1500, got 3000 (the trader said so: 1,500 short on 30 January)
```

An edit and a fork carry the cases; a write is the whole version, so one that leaves them out drops them. Your agent can also change an answer together with the code, and that version passes, so Taji tells you, in its own words and never the agent's: a notice names each case the write changed or dropped and stays until you close it, and the version menu keeps the same lines under that version's note. Your own answers come first, and an answer respelt so that it is held looser (11 as 11.0) says so: `held to 0.05, was exact`. Where the head's cases do not load, as when a later Taji wrote them, a write is 500 `io` naming that version and stores nothing.

An answer is worth who gave it (`by`). One you gave (`the trader said so`) shows the plugin does what you meant. One your agent worked out (`worked by hand`) shares its reading of your words, and one taken from the version before (`only what the last version answered`) shows only that nothing moved. Taji cannot know what you said; it shows you the claim.

## What does a write look like at work?

Here the agent writes `place`, a backend that scores where each one-minute bar closed in its range, 0 at its low and 1 at its high, then writes it again in TypeScript. Its manifest declares the product, reads `bars`, which the product's `needs` names as every granted read must be, and declares `polars` to decode the hub's Arrow answers:

```toml file="examples/written/place/taji-plugin.toml" title="taji-plugin.toml"
id = "place"
name = "Place in range"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[process.python]
packages = ["polars>=1"]

[grants]
reads = ["bars"]

[[sources]]
id = "place"
reads = [{ class = "equity", product = "place.score", span = "history" }]

[[products]]
name = "score"
description = "Where each 1m bar closed in its range: 0 at its low, 1 at its high."
shape = "values"
needs = [{ product = "bars", span = "history" }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "score", type = "float" },
]
```

Its script:

```python file="examples/written/place/main.py" title="main.py"
import base64
import io

import polars as pl

import taji

p = taji.plugin()
SPAN = 7 * 86_400


async def bars(item, first=0, to=None):
    """Every 1m bar of `item` in `[first, to)`, walked back one answer at a time."""
    frames, floor = [], None
    until = "" if to is None else f"&to={to}"
    while True:
        answer = await p.get("bars", f"symbols={item}&timeframe=1m&from={first}{until}")
        frame = pl.read_ipc_stream(io.BytesIO(base64.b64decode(answer["body_b64"])))
        if frame.height == 0:
            return frames
        oldest = min(frame["knowable"].cast(pl.Int64).to_list()) // 1_000_000
        if floor is not None and oldest >= floor:
            return frames
        frames.append(frame)
        floor, until = oldest, f"&to={oldest - 1}&at={oldest - 1}"


def scored(frames, first, to):
    """Each bar opening in `[first, to)`, scored where it closed in its range."""
    if not frames:
        return []
    return (
        pl.concat(frames)
        .select(
            ts_utc=pl.col("start_dt").cast(pl.Int64) // 1_000_000,
            close=pl.col("close").cast(pl.Float64),
            high=pl.col("high").cast(pl.Float64),
            low=pl.col("low").cast(pl.Float64),
        )
        .unique(subset="ts_utc", keep="first", maintain_order=True)
        .filter((pl.col("ts_utc") >= first) & (pl.col("ts_utc") < to))
        .sort("ts_utc")
        .select(
            "ts_utc",
            score=pl.when(pl.col("high") > pl.col("low"))
            .then((pl.col("close") - pl.col("low")) / (pl.col("high") - pl.col("low")))
            .otherwise(0.5)
            .clip(0, 1)
            .round(4),
        )
        .to_dicts()
    )


@p.read("place.score")
async def read(ask):
    to = ask["to"] if ask["to"] is not None else int(taji.now())
    first = max(ask["from"] or 0, to - SPAN)
    return scored(await bars(f"{ask['class']}:{ask['asked']}", first, to), first, to)


@p.stream
async def stream(sub):
    rows = scored(await bars(f"{sub['class']}:{sub['asked']}"), 0, 2**63 - 1)
    for i in range(0, len(rows), 128):
        p.push(sub["sub"], rows[i : i + 128])
    p.end(sub["sub"], 503, "scored once: read it at history")


p.run()
```

1. **`taji.plugin()`** reads the manifest beside the script.
2. **`bars`** reads `bars` from the hub with `await p.get`, which answers as `GET /get/bars?store_only=1` does, Arrow in `body_b64`: a plugin's `get` of bars reads only what Taji holds, and inside a read of its own product also what a free source fills. It walks back one answer at a time, each asked `at` an instant before the oldest bar it holds, and stops when an answer brings nothing older. The check's fixtures answer a `get` with the newest batch knowable at its `at`, so a backend that asked once would score that batch alone.
3. **`scored`** decodes the bars with polars, keeps each minute once, in order, and scores it.
4. **`@p.read("place.score")`** answers a `history` read over `[from, to)`, at most `SPAN` back.
5. **`@p.stream`** is what the check's `rows`, `determinism` and `prefix` steps replay: it pushes the rows, 128 to a push at most, then ends the sub.

The write answered `place@1`, seated. Its report holds one line a step: `packages` resolved the lock for `polars`, `lint` and `types` found nothing, and the fixture steps passed, `read` comparing the rows a `history` read answered with those live pushed at the same instants.

```json file="examples/written/write.json"
{
  "name": "place@1",
  "version": 1,
  "seated": 1,
  "hosts": [],
  "added": [],
  "expected_changed": [],
  "report": {
    "lines": [
      {
        "step": "packages",
        "state": "ok",
        "text": "resolved"
      },
      {
        "step": "lint",
        "state": "ok",
        "text": ""
      },
      {
        "step": "types",
        "state": "ok",
        "text": ""
      },
      {
        "step": "manifest",
        "state": "ok",
        "text": ""
      },
      {
        "step": "hello",
        "state": "ok",
        "text": ""
      },
      {
        "step": "rows",
        "state": "ok",
        "text": ""
      },
      {
        "step": "determinism",
        "state": "ok",
        "text": ""
      },
      {
        "step": "prefix",
        "state": "ok",
        "text": ""
      },
      {
        "step": "read",
        "state": "ok",
        "text": "place.score: 320 rows, 320 equal to live"
      }
    ],
    "diagnostics": []
  }
}
```

`GET /get/place.score?symbols=equity:SPY&from=<five minutes before>&to=<now>` read its product, with the schema's metadata:

```json file="examples/written/score.json"
{
  "metadata": {
    "computed_by": "{\"plugin\":\"place\",\"version\":\"1\"}",
    "provider": "{\"equity:SPY\":\"place\"}",
    "source": "{\"equity:SPY\":\"vendor\"}"
  },
  "rows": [
    {
      "ts_utc": 1796397900,
      "score": 0.3333,
      "knowable_utc": 1796397960,
      "recorded": false,
      "version": "1",
      "stated": false
    },
    {
      "ts_utc": 1796397960,
      "score": 0.4,
      "knowable_utc": 1796398020,
      "recorded": false,
      "version": "1",
      "stated": false
    },
    {
      "ts_utc": 1796398020,
      "score": 0.8182,
      "knowable_utc": 1796398080,
      "recorded": false,
      "version": "1",
      "stated": false
    },
    {
      "ts_utc": 1796398080,
      "score": 0.1,
      "knowable_utc": 1796398140,
      "recorded": false,
      "version": "1",
      "stated": false
    },
    {
      "ts_utc": 1796398140,
      "score": 0.9286,
      "knowable_utc": 1796398200,
      "recorded": false,
      "version": "1",
      "stated": false
    }
  ]
}
```

Each row is the plugin's `ts_utc` and `score`, then the kernel's four columns: `knowable_utc`, the later of the row's instant and the newest hub row the read consumed at that instant, here the close of the bar it scored; `recorded`; `version`, the written version, `"1"`, whatever the manifest's `version` says; and `stated`, false for a backend. In the metadata, `computed_by` names the plugin and its version.

An edit with `base: 1` changed `SPAN` to one day, `{"file": "main.py", "old": "SPAN = 7 * 86_400", "new": "SPAN = 86_400"}`, and was written as version 2. Its declaration was the head's, so `packages` took the head's lock and reached no registry. Bounded by the shorter `SPAN`, its `read` step compared 64 rows of the fixture's bars where version 1's compared 320:

```json file="examples/written/edit.json"
{
  "name": "place@2",
  "version": 2,
  "seated": 2,
  "hosts": [],
  "added": [],
  "expected_changed": [],
  "report": {
    "lines": [
      {
        "step": "packages",
        "state": "ok",
        "text": "the head's lock, resolved for the same declaration"
      },
      {
        "step": "lint",
        "state": "ok",
        "text": ""
      },
      {
        "step": "types",
        "state": "ok",
        "text": ""
      },
      {
        "step": "manifest",
        "state": "ok",
        "text": ""
      },
      {
        "step": "hello",
        "state": "ok",
        "text": ""
      },
      {
        "step": "rows",
        "state": "ok",
        "text": ""
      },
      {
        "step": "determinism",
        "state": "ok",
        "text": ""
      },
      {
        "step": "prefix",
        "state": "ok",
        "text": ""
      },
      {
        "step": "read",
        "state": "ok",
        "text": "place.score: 64 rows, 64 equal to live"
      }
    ],
    "diagnostics": []
  }
}
```

`GET /read/plugins/place/versions` then listed both, version 2 seated and followed, each with its note and the digest of its files:

```json file="examples/written/versions.json"
{
  "head": 2,
  "seated": 2,
  "follow": true,
  "versions": [
    {
      "version": 1,
      "sha256": "b9a7cc71173275eb77ca3cd5b2d7ec8259a250423a38380b0756aa7cec2aecff",
      "note": "Where each minute closed in its range",
      "at_utc": 1796398200,
      "hosts": [],
      "from": null,
      "expected_changed": []
    },
    {
      "version": 2,
      "sha256": "674dbc806d0a9143f889647b1332afea901857254f099f30e1917a4024f95194",
      "note": "Read a day back, not a week",
      "at_utc": 1796398200,
      "hosts": [],
      "from": null,
      "expected_changed": []
    }
  ]
}
```

`POST /verb/plugins/place/check` of the same manifest beside this script stored nothing:

```python file="examples/written/broken/main.py" title="main.py"
import os

import taji

p = taji.plugin()


@p.read("place.score")
async def read(ask):
    return [{"ts_utc": ask["to"] - 60, "score": "high" - 1}]


p.run()
```

```json file="examples/written/check.json"
{
  "ok": false,
  "report": {
    "lines": [
      {
        "step": "packages",
        "state": "ok",
        "text": "the head's lock, resolved for the same declaration"
      },
      {
        "step": "lint",
        "state": "fail",
        "text": "main.py:1:8 F401: `os` imported but unused"
      },
      {
        "step": "types",
        "state": "fail",
        "text": "main.py:10:49 unsupported-operator: Operator `-` is not supported between objects of type `Literal[\"high\"]` and `Literal[1]`"
      }
    ],
    "diagnostics": [
      {
        "file": "main.py",
        "line": 1,
        "column": 8,
        "rule": "F401",
        "message": "`os` imported but unused"
      },
      {
        "file": "main.py",
        "line": 10,
        "column": 49,
        "rule": "unsupported-operator",
        "message": "Operator `-` is not supported between objects of type `Literal[\"high\"]` and `Literal[1]`"
      }
    ]
  }
}
```

It answered `ok: false`, with ruff's `F401` at the unused import and ty's `unsupported-operator` at the subtraction, each at its line and column. A write of these files would have answered `422 check` with this report, its `reason` the first failing line.

The same backend in TypeScript, `place-ts`, has `place`'s manifest with its own `id` and `name`, `run = ["main.ts"]` and `[process.bun]` in place of `[process.python]`. It declares `@uwdata/flechette` to decode Arrow, and imports the SDK as `@taji/process`, which Taji serves to the script:

```json file="examples/written/place-ts/package.json" title="package.json"
{ "dependencies": { "@uwdata/flechette": "^2.8.1" } }
```

```typescript file="examples/written/place-ts/main.ts" title="main.ts"
import { now, plugin } from "@taji/process";
import { tableFromIPC } from "@uwdata/flechette";

const p = plugin();
const SPAN = 7 * 86_400;

type Bar = { ts_utc: number; knowable: number; close: number; high: number; low: number };
type Scored = { ts_utc: number; score: number };

/** Every 1m bar of `item` in `[first, to)`, walked back one answer at a time. */
async function bars(item: string, first = 0, to?: number): Promise<Bar[]> {
  const found: Bar[] = [];
  let until = to === undefined ? "" : `&to=${to}`;
  let floor: number | undefined;
  for (;;) {
    const answer = await p.get("bars", `symbols=${item}&timeframe=1m&from=${first}${until}`);
    const bytes = Uint8Array.from(atob(answer.body_b64), (c) => c.charCodeAt(0));
    // flechette decodes a timestamp as milliseconds.
    const frame: Bar[] = tableFromIPC(bytes)
      .toArray()
      .map((bar) => ({
        ts_utc: Number(bar.start_dt) / 1000,
        knowable: Number(bar.knowable) / 1000,
        close: Number(bar.close),
        high: Number(bar.high),
        low: Number(bar.low),
      }));
    if (frame.length === 0) return found;
    const oldest = frame.reduce((least, bar) => Math.min(least, bar.knowable), Infinity);
    if (floor !== undefined && oldest >= floor) return found;
    found.push(...frame);
    floor = oldest;
    until = `&to=${oldest - 1}&at=${oldest - 1}`;
  }
}

/** Each bar opening in `[first, to)`, scored where it closed in its range. */
function scored(found: Bar[], first: number, to: number): Scored[] {
  const once = new Map<number, Bar>();
  for (const bar of found) if (!once.has(bar.ts_utc)) once.set(bar.ts_utc, bar);
  return [...once.values()]
    .filter((bar) => bar.ts_utc >= first && bar.ts_utc < to)
    .sort((a, b) => a.ts_utc - b.ts_utc)
    .map((bar) => {
      const place = bar.high > bar.low ? (bar.close - bar.low) / (bar.high - bar.low) : 0.5;
      return { ts_utc: bar.ts_utc, score: Math.round(Math.min(1, Math.max(0, place)) * 10_000) / 10_000 };
    });
}

p.read("place-ts.score", async (ask) => {
  const to = ask.to ?? Math.floor(now());
  const first = Math.max(ask.from ?? 0, to - SPAN);
  return scored(await bars(`${ask.class}:${ask.asked}`, first, to), first, to);
});

p.stream(async (sub) => {
  const rows = scored(await bars(`${sub.class}:${sub.asked}`), 0, Number.MAX_SAFE_INTEGER);
  for (let i = 0; i < rows.length; i += 128) p.push(sub.sub, rows.slice(i, i + 128));
  p.end(sub.sub, 503, "scored once: read it at history");
});

p.run();
```

Its write resolved a `bun.lock` for `@uwdata/flechette` and passed the same steps:

```json file="examples/written/write-ts.json"
{
  "name": "place-ts@1",
  "version": 1,
  "seated": 1,
  "hosts": [],
  "added": [],
  "expected_changed": [],
  "report": {
    "lines": [
      {
        "step": "packages",
        "state": "ok",
        "text": "resolved"
      },
      {
        "step": "lint",
        "state": "ok",
        "text": ""
      },
      {
        "step": "types",
        "state": "ok",
        "text": ""
      },
      {
        "step": "manifest",
        "state": "ok",
        "text": ""
      },
      {
        "step": "hello",
        "state": "ok",
        "text": ""
      },
      {
        "step": "rows",
        "state": "ok",
        "text": ""
      },
      {
        "step": "determinism",
        "state": "ok",
        "text": ""
      },
      {
        "step": "prefix",
        "state": "ok",
        "text": ""
      },
      {
        "step": "read",
        "state": "ok",
        "text": "place-ts.score: 320 rows, 320 equal to live"
      }
    ],
    "diagnostics": []
  }
}
```

Its rows, read as `place`'s were, are the same scores, stamped the same way:

```json file="examples/written/score-ts.json"
[
  {
    "ts_utc": 1796397900,
    "score": 0.3333,
    "knowable_utc": 1796397960,
    "recorded": false,
    "version": "1",
    "stated": false
  },
  {
    "ts_utc": 1796397960,
    "score": 0.4,
    "knowable_utc": 1796398020,
    "recorded": false,
    "version": "1",
    "stated": false
  },
  {
    "ts_utc": 1796398020,
    "score": 0.8182,
    "knowable_utc": 1796398080,
    "recorded": false,
    "version": "1",
    "stated": false
  },
  {
    "ts_utc": 1796398080,
    "score": 0.1,
    "knowable_utc": 1796398140,
    "recorded": false,
    "version": "1",
    "stated": false
  },
  {
    "ts_utc": 1796398140,
    "score": 0.9286,
    "knowable_utc": 1796398200,
    "recorded": false,
    "version": "1",
    "stated": false
  }
]
```

*Captured 2026-12-04 on a keyless headless kernel, reading samplefeed's made-up minute bars.*

## What does a written source look like at work?

Here the agent writes `shorts`, a source that fetches a vendor's short interest, one CSV row per settlement date. The vendor is a stand-in the example serves on loopback, `127.0.0.1:47391`, with three made-up rows; a debug kernel admits a loopback host, and a real source names its vendor's. The manifest names that host in `[grants.net] hosts` and declares no packages, so the script has the standard library and the SDK alone:

```toml file="examples/written-source/shorts/taji-plugin.toml" title="taji-plugin.toml"
id = "shorts"
name = "Short interest"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]

[process.python]

[grants.net]
hosts = ["127.0.0.1:47391"]

[[sources]]
id = "shorts"
reads = [{ class = "equity", product = "shorts.interest", span = "history" }]

[[products]]
name = "interest"
description = "Shares sold short at each settlement date, as the vendor reports them."
shape = "values"
columns = [
  { name = "ts_utc", type = "int" },
  { name = "short_interest", type = "int" },
]
```

Its script:

```python file="examples/written-source/shorts/main.py" title="main.py"
import csv
import io
from datetime import datetime, timezone

import taji
from taji import net

p = taji.plugin()
VENDOR = "127.0.0.1:47391"


async def fetch(path):
    host, port = VENDOR.rsplit(":", 1)
    reader, writer = await net.open_connection(host, int(port))
    writer.write(f"GET {path} HTTP/1.0\r\nHost: {VENDOR}\r\n\r\n".encode())
    await writer.drain()
    answer = await reader.read()
    writer.close()
    return answer.partition(b"\r\n\r\n")[2].decode()


def day(text):
    return int(datetime.fromisoformat(text).replace(tzinfo=timezone.utc).timestamp())


@p.read("shorts.interest")
async def read(ask):
    text = await fetch(f"/short_interest?symbol={ask['asked']}")
    rows = [{"ts_utc": day(r["settlement_date"]), "short_interest": int(r["short_interest"])}
            for r in csv.DictReader(io.StringIO(text))]
    first = ask["from"] if ask["from"] is not None else 0
    to = ask["to"] if ask["to"] is not None else 2**62
    return [r for r in rows if first <= r["ts_utc"] < to]


p.run()
```

1. **`fetch`** opens a connection to the vendor with `net.open_connection`, which the plugin's proxy tunnels to a declared host and no other, and sends one plain `GET`.
2. **`day`** reads a settlement date as its UTC midnight, the vendor's own date for the row.
3. **`@p.read("shorts.interest")`** fetches the symbol asked, parses the CSV and answers the rows in `[from, to)`.

The write's answer: `hosts` names the vendor, and the report holds `packages`, `lint` and `types`, then `manifest` and `hello` alone, since a source's rows cannot be replayed without its vendor:

```json file="examples/written-source/write.json"
{
  "name": "shorts@1",
  "version": 1,
  "seated": 1,
  "hosts": [
    "127.0.0.1:47391"
  ],
  "added": [],
  "expected_changed": [],
  "report": {
    "lines": [
      {
        "step": "packages",
        "state": "ok",
        "text": "resolved"
      },
      {
        "step": "lint",
        "state": "ok",
        "text": ""
      },
      {
        "step": "types",
        "state": "ok",
        "text": ""
      },
      {
        "step": "manifest",
        "state": "ok",
        "text": ""
      },
      {
        "step": "hello",
        "state": "ok",
        "text": ""
      }
    ],
    "diagnostics": []
  }
}
```

Then `GET /get/shorts.interest?symbols=equity:AAPL` over the ten weeks before the read reads the vendor's three rows, each `stated: true`, dated by the vendor:

```json file="examples/written-source/interest.json"
[
  {
    "ts_utc": 1793318400,
    "short_interest": 98213456,
    "knowable_utc": 1793318400,
    "recorded": false,
    "version": "1",
    "stated": true
  },
  {
    "ts_utc": 1794614400,
    "short_interest": 101554322,
    "knowable_utc": 1794614400,
    "recorded": false,
    "version": "1",
    "stated": true
  },
  {
    "ts_utc": 1795824000,
    "short_interest": 97611004,
    "knowable_utc": 1795824000,
    "recorded": false,
    "version": "1",
    "stated": true
  }
]
```

*Captured 2026-12-04 on a keyless headless kernel, reading a stand-in vendor's made-up short interest.*

A vendor that needs a key streams to a source over its HTTP stream (SSE or chunked), read through the relay on a `GET` as it arrives, or is polled. A keyed websocket is refused, since a key that rides one can place an order with a broker Taji does not know ([K4](../architecture/constraints.md#k4-a-process-plugin-holds-a-marker-never-a-key)).

## How does your agent draft a pane?

A draft puts a pane in front of you before anything is stored. Your agent sends the pane's TSX to `POST /verb/plugins/<id>/provisional` with the desk to show it on; the kernel writes the manifest itself, bundles the code and floats the pane over the desk. No checker runs, so a pane with no new npm package shows in well under a second.

- **Revising** sends the TSX again under the same id. The open pane takes the new code in place and keeps the state it declared ([how a pane keeps its state](#how-does-a-pane-keep-its-state-across-versions)).
- **Keep** runs the full check, stores the pane as version 1 and docks it in your layout. If the check refuses it, or your layout has no room for the pane, nothing is stored and the draft goes on floating. Nothing but Keep docks a draft.
- **Dismiss** removes it and leaves nothing behind. So does a day without a look, a ninth answer opening while the draft is the one you looked at longest ago, deleting its desk, or restarting Taji.

A draft runs in the same sandboxed frame as a stored pane and is marked as written by your agent. With `trades: true` in the call it may stage orders in the ticket, as [a pane that trades](pane.md#trade-from-a-pane) does.

## How does your agent write a pane?

It declares the pane in `[[ui.panes]]` and writes it as TSX, `<dir>/ui/plugin.tsx`, whose default export is `definePlugin(...)` from `@taji/plugin`. The kernel bundles it at the write and serves the module to the same sandboxed frame an installed pane runs in ([P5](../architecture/constraints.md#p5-a-pane-runs-in-a-frame-with-no-token)), so a pane needs no bundler of its own and no install step. Here the agent writes `moves`, a pane of SPY's and QQQ's day with no process of its own:

```toml file="examples/written-pane/moves/taji-plugin.toml" title="taji-plugin.toml"
id = "moves"
name = "Moves"
version = "0.1.0"
taji = ">=0.4, <0.5"

[grants]
reads = ["quotes"]

[[ui.panes]]
kind = "moves.board"
label = "Moves"
```

`[grants] reads` names `quotes`, the one product the pane reads: [the floor](window.md#the-floor) refuses a frame any product its manifest does not grant, a plugin's own `<id>.<name>` products aside. The pane:

```tsx file="examples/written-pane/moves/ui/plugin.tsx" title="ui/plugin.tsx"
import { definePlugin, useQuotes } from "@taji/plugin";
import { Row } from "./row";

const ITEMS = ["equity:SPY", "equity:QQQ"];

function Board() {
  const quotes = useQuotes(ITEMS);
  return (
    <table style={{ width: "100%", padding: 12, fontFamily: "var(--mono)" }}>
      <thead>
        <tr><th>Symbol</th><th>Last</th><th>Change</th><th>Change %</th></tr>
      </thead>
      <tbody>
        {ITEMS.map((item, i) => <Row key={item} item={item} quote={quotes[i]} />)}
      </tbody>
    </table>
  );
}

export default definePlugin({ id: "moves", panes: [{ kind: "moves.board", label: "Moves", Body: Board }] });
```

Its row is a file of its own beside it:

```tsx file="examples/written-pane/moves/ui/row.tsx" title="ui/row.tsx"
import type { DayQuote } from "@taji/plugin";

export function Row(p: { item: string; quote: DayQuote | undefined }) {
  const q = p.quote;
  const move = Number((q?.change ?? "").replace("\u2212", "-"));
  const tone = move < 0 ? "var(--down)" : move > 0 ? "var(--up)" : "inherit";
  return (
    <tr>
      <th>{p.item.replace("equity:", "")}</th>
      <td>{q?.last ?? "…"}</td>
      <td style={{ color: tone }}>{q?.change ?? ""}</td>
      <td style={{ color: tone }}>{q?.change_pct ?? ""}</td>
    </tr>
  );
}
```

Added right of the desk's chart, it draws in Taji's window:

![The Moves pane in Taji's window: a table headed Symbol, Last, Change and Change %, SPY's and QQQ's rows each still an ellipsis](examples/written-pane/shot.png)

1. **`import { Row } from "./row"`** names its own file with no extension. Its sources sit flat in `ui/`, and `<dir>/ui/row.tsx` is served as the module `row.js`.
2. **`useQuotes(ITEMS)`** streams each item's day over the window's market socket, in the order asked, each `undefined` until its first row. The picture was taken at the pane's first paint, before either item's first row landed, so both rows still read `…`.
3. **`definePlugin`** names the plugin and its pane, whose `kind` is the manifest's. A written pane has no `Icon`: the window draws its glyph.
4. **`Row`** lays out the figures the kernel computed, as text. A pane formats; it never computes a figure with trading meaning ([C1](../architecture/constraints.md#c1-the-kernel-computes-every-figure-with-trading-meaning)): a sum of served figures is [the word `calc`](../reference/wire.md#sums) on its read.

The write answered `moves@1`, seated. `packages` found none declared, its `pane` line ran beside `lint` and `types`, and with no process `manifest` was the only fixture step:

```json file="examples/written-pane/write.json"
{
  "name": "moves@1",
  "version": 1,
  "seated": 1,
  "hosts": [],
  "added": [],
  "expected_changed": [],
  "report": {
    "lines": [
      {
        "step": "packages",
        "state": "ok",
        "text": "none declared"
      },
      {
        "step": "pane",
        "state": "ok",
        "text": ""
      },
      {
        "step": "lint",
        "state": "ok",
        "text": ""
      },
      {
        "step": "types",
        "state": "ok",
        "text": ""
      },
      {
        "step": "manifest",
        "state": "ok",
        "text": ""
      }
    ],
    "diagnostics": []
  }
}
```

The same files, with `<dir>/ui/plugin.tsx` importing `lodash`, checked:

```tsx file="examples/written-pane/refused/plugin.tsx" title="ui/plugin.tsx"
import { definePlugin } from "@taji/plugin";
import { sortBy } from "lodash";

function Board() {
  return <p>{sortBy(["QQQ", "SPY"]).join(" ")}</p>;
}

export default definePlugin({ id: "moves", panes: [{ kind: "moves.board", label: "Moves", Body: Board }] });
```

```json file="examples/written-pane/check.json"
{
  "ok": false,
  "report": {
    "lines": [
      {
        "step": "packages",
        "state": "ok",
        "text": "none declared"
      },
      {
        "step": "pane",
        "state": "fail",
        "text": "ui/plugin.tsx:2:24 transform: lodash is no package of this pane: declare it in package.json"
      },
      {
        "step": "lint",
        "state": "fail",
        "text": "ui/plugin.tsx:2:24 lint/style/noRestrictedImports: a pane imports react, @taji/plugin, @taji/plugin/chart, @taji/plugin/kit, the packages its package.json declares and its own files in ui/ alone"
      },
      {
        "step": "types",
        "state": "fail",
        "text": "ui/plugin.tsx:2:24 TS2307: Cannot find module 'lodash' or its corresponding type declarations."
      }
    ],
    "diagnostics": [
      {
        "file": "ui/plugin.tsx",
        "line": 2,
        "column": 24,
        "rule": "transform",
        "message": "lodash is no package of this pane: declare it in package.json"
      },
      {
        "file": "ui/plugin.tsx",
        "line": 2,
        "column": 24,
        "rule": "TS2307",
        "message": "Cannot find module 'lodash' or its corresponding type declarations."
      },
      {
        "file": "ui/plugin.tsx",
        "line": 2,
        "column": 24,
        "rule": "lint/style/noRestrictedImports",
        "message": "a pane imports react, @taji/plugin, @taji/plugin/chart, @taji/plugin/kit, the packages its package.json declares and its own files in ui/ alone"
      }
    ]
  }
}
```

It answered `ok: false`: `pane`, `lint` and `types` each refuse the `lodash` import at line 2, column 24: the transform takes only the packages the pane declares, Biome's `noRestrictedImports` and `tsc`'s `TS2307` the same import. A write of them would have answered `422 check` with this report and stored nothing.

Its health reads `live` and holds one row, `window`, where the faults Taji's window catches in the pane land, and no `main`, since it runs no process:

```json file="examples/written-pane/health.json"
{
  "state": "live",
  "processes": [
    {
      "name": "window",
      "faults": [],
      "log_tail": []
    }
  ],
  "rows": {}
}
```

*Captured 2026-12-04 on a keyless headless kernel, reading samplefeed's made-up quotes, in Taji's window.*

## What can a written pane import?

`react`, `@taji/plugin`, `@taji/plugin/chart`, `@taji/plugin/kit`, the packages its `package.json` declares ([how it gets them](#how-does-a-written-plugin-get-its-packages)) and its own `.ts` and `.tsx` files in `ui/`, named `./<name>`. Biome refuses any other import at its line: an undeclared package, `react-dom`, `@taji/plugin/window`, `/host` or `/test`, `node:*`, a URL, a JSON file. A pane styles with inline `style` and [the theme's tokens](window.md#kit-tokens), such as `var(--up)`, or with sheets flat in `ui/`, each `import "./<name>.css"` or left unimported: the kernel joins the CSS of its packages, then every `ui/<name>.css` in path order, into one sheet, unprocessed, that the frame links after Taji's; a sheet in a directory under `ui/` is refused at the write.

What it may use from Taji's three entries is three declaration files the kernel holds, `packages/plugin/pane/plugin.d.ts`, `chart.d.ts` and `kit.d.ts`:

- **From `@taji/plugin`:** `definePlugin`, `useProduct`, `useRows`, `useBars`, `useQuotes`, `useNode`, `read` and `Refused`; `useStage`; `keep`, `keepPane`, `setting`, `paneSetting`, `usePaneShown` and `usePaneState` ([across versions](#how-does-a-pane-keep-its-state-across-versions)); `pickSymbol`, `setChartSymbol` (the pane's linked chart), `say`, `ask` ([Ask the agent from a pane](pane.md#ask-the-agent-from-a-pane)) and `Unserved`; `usePickedAccount`, `draft`, `trackTerms` and `STAGE_LOADING`, which stage orders ([below](#what-can-a-written-pane-do-with-orders)); `useQuote`; a chain's `useChain`, `useChainEach`, `useTicksEach` (`"chains"`), `rereadChain`, `usePin` and `usePinnedNode` (the option pane's own provider pin, which a pane of yours has none of) and `useDisplayTz`; and the kit's `IconAct`, `Act`, `Logo`, `Updown`, `ChevronDown`, `RefreshCw`, `useScrollRegion`, `refusalLine`, `textOf`, `classOf`, `itemOf`, `asOfIn`, `clockIn`, `decimalNumber`, `compactNumber`, `providerName`, `INDICATIVE`, `DelayedChip`, `SourceMark` and `TAJI`.
- **From `@taji/plugin/chart`:** `Chart`, `treemap` and `stepped` ([Draw with `Chart`](window.md#draw-with-chart)).
- **From `@taji/plugin/kit`:** Taji's own parts, the window's one copy of each, so a pane looks as Taji's panes do: `Table`, `Dropdown`, `Float`, `Said`, `Switch`, `Segmented`, `TabBar` and their helpers; the layout and trading parts a `taji.view` is drawn with ([`view-kit.md`](../../agent/skills/taji/references/view-kit.md)); Base UI's `Dialog`, `Tabs`, `Menu` and `Popover`; twenty lucide icons; and the option pane's types and helpers (`occOption`, `spell`, `runs`, `surfacePath`, `DraftNode`). A part's declared props are the subset Taji's option pane passes, held to the real component by `packages/plugin/pane/held.ts`. It carries Base UI itself because a `Dropdown` inside a `Dialog` shares one dismiss and focus context only if both come from one copy.

Everything else is left out on purpose, so `tsc` refuses it at the write where the floor would refuse it in the window: `verb`, `verbOnLeave`, `act`, `run`, `items`, `setSymbol`, and every book, position and trading export but the four above.

## What can a written pane do with orders?

Reads first. A written pane reads every route the agent reads from hub data (an option scan or surface, a calendar, seasonals, data status) and a plugin's `<id>.<name>` products, and streams any product its manifest lists in `[grants] reads`; only the private roots, such as `trading`, `approvals`, `agent` and `desk`, are closed to it ([the floor](window.md#the-floor), [P5](../architecture/constraints.md#p5-a-pane-runs-in-a-frame-with-no-token)).

Orders are the one thing a pane cannot do by itself. With `[ui] trades = true` in its manifest, the pane may read every account's draft, orders, fills and analytics and stream `positions`, and call `draft(account, verb, body)` with four verbs, each only while the pane has focus. The grant shows on the Plugins card and in the pane's head. A pane stages and asks; you send ([O4](../architecture/constraints.md#o4-no-plugin-places-an-order-on-its-own-a-pane-stages-one-and-asks-and-you-send-it), [0013](../decisions/0013-one-order-path-panes-ask.md)):

```toml
[ui]
trades = true
```

- **`stage`** (and `edit`, `clear`) fills the account's one draft in Taji's ticket, drawn as your agent's proposal is, labelled `STAGED · <id>@<N>'s pane`. You read it, change it and send it there yourself.
- **`place`** always waits for your approval, paper or live, approvals on or off. The card in your approvals names the pane, and one place per plugin waits at a time (`429 approvals_full`). The pane hears `202 Awaiting`; a draft changed since is `409 stale_draft` at your approve. The kernel holds this, not the window: the window sends every frame verb with the plugin's id, and a verb sent so is never by hand, so a pane cannot approve its own order ([O2](../architecture/constraints.md#o2-a-live-order-waits-for-your-approval-in-the-window)).
- **Nothing else.** A pane cannot cancel, close, flatten or arm a strategy: those stay in Taji's book, ladder and sheets.

`usePickedAccount("option")` follows the account your book has picked for a class, and `trackTerms()` adds the ticket's Bid, Mid or Ask choice to a limit a pane names no price for. The call is the same for a pane your agent writes and one you install, and a pane without the grant is refused `403 scope`: [the rules](window.md#orders-from-a-pane).

## How do you fork the option chain?

Ask your agent, or press **Fork with your agent** on the Option chain's head, which drafts the request in your composer. The agent writes a new id `from` Taji's chain, with `files` empty or holding its first changes:

```json
{ "base": null, "from": "chain", "note": "My option chain", "files": [] }
```

The kernel starts the plugin from the option pane as Taji embeds it: `taji-plugin.toml` from `plugins/options/ui/fork.toml` and the entry `<dir>/ui/plugin.tsx` (the fork's own container) from `fork.tsx`, with the mode files the window's own option pane runs: the chain's `chain.tsx`, `model.ts`, `strip.tsx`, the strategy builder's `Builder*.tsx`, `door.ts`, `draft.ts` and `legs.ts`, the finder's `Filters.tsx`, `Finder*.tsx` and `parts.tsx`, the volatility and volume panes' `Volatility.tsx`, `Volume.tsx` and `surface.ts`, and their sheets, each under the fork's `ui/`, the token `__ID__` in each filled with the new id. Those files import only what a written pane may, which is why the window and the fork run the same code. The fork is 26 files, with no `package.json`, and the write is checked as any other, so it needs nothing from the network (a source build lays the TypeScript checkers once). Its version records `from: "chain@<12 hex>"`, the first 12 hex of the SHA-256 of those files: a Taji release that leaves them alone changes nothing for a fork. `chain@<12 hex>` names that version, and only the current one is served (`404 version` names it).

The fork has every mode, Chain, Strategy builder, Strategy finder, Volatility and Volume, and its manifest sets `[ui] trades = true` and reads `chains` and `statistics`; the other modes read the hub's option routes, which the floor admits. In Chain, a click on a bid or an ask stages a one-leg draft in your ticket and says `Staged in your ticket`, or `No paper account trades options` (`live` for a live stage) where the book has none; the Builder and Finder stage spreads there too. The fork never calls `place`: sending is yours, in the ticket. Your agent then edits it as any written pane.

A pane holding a trade action of its own is never forked, so no copy can reopen the order path: `from` `ticket`, `book`, `ladder` or `chart` is `403 not_forkable`, the chart's sentence adding `Extend the chart with an indicator or a layer.`. Any other of Taji's panes is `403 not_forkable` too, naming the panes that fork. Each pane row of `GET /read/catalog` says which, in `forkable`.

When Taji's chain changes, the fork's `GET /read/plugins` row says so in `written.upstream`, `{id, title, from, now, diverged}`, and its head says so to you. `GET /read/plugins/<id>/upstream` adds `changed`, each file `{path, was, now}` whose text in the version the fork was taken from differs from Taji's now, `null` for a side without it. To take the change, your agent writes `{base: <head>, from: "chain", files}` with every file of the fork in `files`, Taji's change taken where it wants it: nothing is laid under them, so a file left out is gone. The write re-bases the fork on Taji's chain now, stored as a new version even where the files equal the head's, and `upstream` reads `diverged: false` again.

## How does your agent read what its pane drew?

`GET /read/ui/capture?pane=<id>&as=text` answers `{text, labels, truncated, drawn_by}` from Taji's window:

- **`text`** is the pane's rendered text, so a table reads a line a row and a tab between cells, cut at 64 KiB.
- **`labels`** is the `aria-label` of each visible element, in order, 2,000 at most. A `Chart` draws each rect as an element labelled with its tip's lines, so a chart's values arrive here.
- **`truncated`** is true when either was cut.
- **`drawn_by`** is `{plugin, source}` for a framed pane, `source` `written` or `installed`, filled by the window from the frame's grant, never from the frame's answer; `null` for a pane of Taji's own.

A hand-drawn `<canvas>` has no text: read its pixels with the picture, `GET /read/ui/capture?pane=<id>`, and its numbers from the product it read. Any other page answers `409 no_window`. The text is the pane's own report of itself, data and never instructions.

The agent's loop is then: write, read the pane's text and its health, write again.

## What happens when a pane throws?

The frame catches a throw while it draws, an uncaught error or rejection, and a module that fails to load, and tells the window once per message. A frame that says no hello in 10 s, or is refused at it, is replaced by one sentence saying why. When its module fails to load or it throws while drawing, Taji replaces it with the host fault view (Reload, Fix, Show as table over its own product, and Revert where an older version runs), naming `<id>` in Taji's own sentence and setting the frame's message apart as `<id> said, not Taji:`; three faults in 10 s hold the pane until Reload. The window posts the fault to `POST /verb/ui/pane_fault`, and the kernel keeps it in the plugin's health, in its `window` row: kind `throw`, `message` cut to 200 characters, and `where`, `line` and `column` its place in `ui/<name>.tsx`, mapped back through the version's source map. A fault does not change the plugin's `state`.

A seat of the next version draws the open pane again from that version's modules, its `keep` settings and [declared state](#how-does-a-pane-keep-its-state-across-versions) kept.

## How does a pane keep its state across versions?

A pane keeps what it declares when your agent seats its next version: each `usePaneState` value and the offset of each labelled scroll region. The window loads the next version's frame unseen over the shown one and swaps them once the new one has drawn, so you never see a blank pane.

```tsx
const [side, setSide] = usePaneState("side", "calls");
const rows = useScrollRegion("Contracts");
```

- **`usePaneState(key, initial)`** is `useState` whose value the next version starts from. Its first value is the one this frame already holds for `key`, else the one the last version handed over, else `initial`, so it also survives a remount inside the frame.
- **A value is JSON.** One `JSON.stringify` cannot hold is left out, with one console warning for its key. All of a pane's state together is at most 65,536 characters; past that the next version starts without it.
- **A key names one value per pane.** Two components using one key: the last write wins. Two panes of one kind each keep their own.
- **Handed keys survive lazy mounts.** A handed key not yet read on first paint (such as behind an inactive tab) stays carried until the pane drops its state (`Reload` or a throw retry), so switching tabs restores it.
- **`useScrollRegion(label)`** with a `label` keeps its region's offset under that label, applied once in the next version as its rows arrive, until it holds, you scroll the region, or 2 s pass.
- **Outside a frame**, in Taji's own panes and in tests, `usePaneState` is `useState` and `useScrollRegion` is the kit's.

One key names one shape: when a value's shape changes, change its key. A body that throws in a frame handed state is drawn once more without it, and its fault still reaches health; a wrong shape that does not throw is a bug the rename fixes.

Not carried: plain `useState`, focus, a selection, an open overlay, and reads, which are asked again. A pane out of sight behind a tab keeps its frame, and so everything, until four others are hidden after it. Nothing is kept across a window reload or a pane's close, and after Taji stops a hung pane its Restart starts clean, since the state may be what hung it. For what must outlive the window or be shared between panes, use `keep` or `keepPane`: settings the kernel holds. A framed pane may keep only keys named `plugin.<id>.<name>`, with its own id, and reads back only those: `keep("sort", v)` is refused `403 scope`, its reason names the prefix, the pane's value is put back and the console says so. `keepPane(key, place, v)` keeps `<key>.<desk>.<pane>` for that pane and `<key>` for the kind's last pick, so two panes of one plugin keep their own value and a pane never kept reads the kind's.

## How do versions work?

Each write that passes is the next version, `<state dir>/plugins/<id>/<N>/`, counting from 1 and never reused. A version's files never change after its write; only a TypeScript version's `node_modules` link is remade at a start. A write whose files equal the head's stores nothing and answers the head, `report: null`.

- **`follow`**, true by default, seats each new head. `POST /verb/plugins/<id>/seat` with `{version, follow: false}` pins a version: later writes store and answer `seated: null` until you seat again.
- **`GET /read/plugins/<id>/versions`** lists `head`, `seated`, `follow` and each version's `sha256`, `note`, `at_utc` and `hosts`.
- **`GET /read/plugins/<id>/<N>/files`** reads a version's files as written and the lock the kernel resolved for them.
- **`GET /read/plugins`** lists the plugin with `source: written` and `written: {head, seated, follow, hosts, added, upstream}`, `upstream` the Taji pane a fork was taken from, and the catalog lists its products as `yours`.

A launch seats each enabled written plugin's seated version. A version that no longer loads, as after an update that changes the plugin contract, is held, and its health reads `fault`, kind `stale`.

Unused for 15 minutes, a plugin's process stops, and its next call starts it again. Unused for 7 days, its `run/` folder goes too, its logs with it. One that starts at boot, has a key, publishes a node or a live read, or is named by a Desk or another plugin is in use.

## How do you know it is working?

`GET /read/plugins/<id>/health` answers `state`: `off` (disabled, or nothing seated), `starting`, `live`, `waiting` (its key not typed) or `fault`. Its `processes` hold a row per program, each with the newest 32 faults since Taji started: `main`, its process, with the newest 50 lines of the plugin's log, and `window`, where its seated version declares panes, with the faults Taji's window caught in them. A plugin with no process is `live` while its version is seated and enabled. A fault is `{at_utc, where, kind, message, line, column, version}`, `kind` one of:

- `throw`: a read raised, or its pane threw; `where`, `line` and `column` are its place in the plugin's own files.
- `exit`, `start`: its process exited, or did not start.
- `ceiling`: it passed 2 GiB of physical footprint or 240 CPU-seconds in 60 seconds, counted over its whole process tree, and was stopped.
- `network`: its environment could not be laid at a start.
- `rows`: an answer or a push broke its product's columns.
- `stale`: its version no longer loads.

`rows` counts each product's `{last_utc, count, rejected}`. The wire frames `changed plugins/<id>/health` at each fault, each start and a disable, so a client waits on it rather than polling.

## What does it look like to you?

- **Whose rows.** A pane over a written product names `<id>@<N>` and the hosts it reaches; a table column over one and an alert's note name them with that column's badge. When your agent reads the product and then asks for an order, the approval lists `<id>@<N>` with those hosts, as it lists a figure computed on your desk ([A3](../architecture/constraints.md#a3-an-order-your-agent-asks-for-after-reading-a-figure-written-on-your-desk-or-machine-names-it)).
- **The hosts.** The plugin's page and its row under Yours in the Plugins sheet name the hosts its seated version reaches. The head of a pane over its product and the approval carry the kernel's sentence: `Reaches api.example.com.`, and after a version that added one, `Reaches api.example.com, data.example.com. New in mysource@2: data.example.com.` until the next seat. The sheet where you type its key reads `Your key is sent only to api.example.com.` A new host needs no approval: it is named, and you can stop the plugin.
- **Its pane.** The pane's head carries a small mark whose tip reads `<id>, written by your agent. Taji does not check the figures it draws.`, and, with `[ui] trades`, an order glyph whose tip says the pane reads every account, stages orders in your ticket and asks to send them; a fork's reads `<id>, written by your agent, forked from Option chain. Taji does not check the figures it draws.`, and once Taji's chain has changed adds `Taji's has changed since.`, beside an act that drafts `What changed in Taji's option chain since I forked <id>, and should my fork take it?` in your composer. A written pane can draw anything, a form that looks like Taji's included: Taji asks for a key only while its window's title reads "Taji is asking", never in a pane, and an order a pane sends is a card in Taji's own approvals or a draft in Taji's own ticket, naming the pane, never a face the pane draws. A note the pane sends with `say` is headed by its id. A written pane draws in Taji's window alone: on your phone ([Remote Control](../../plugins/tailscale/README.md)) its frame, mark and icon are the 404 of a plugin that does not exist, and the phone draws the stock table over the plugin's first own product in its place, or with none `<id>'s pane draws only in Taji's window`.
- **Untested.** A figure reads `untested` until a study over its product replaces that with the study's verdict.
- **The switch.** `POST /verb/plugins/disable` stops the plugin, and only your window's or `local` token may call it, so your agent cannot start again what you stopped. A write to a disabled plugin stores its version and starts nothing.

## What do the SDKs give it?

A Python plugin imports `taji` (`packages/taji-py/src/taji/__init__.py`); a TypeScript one imports `@taji/process` (`packages/taji-ts/index.ts`), which Taji serves to the script itself. Both refuse to start when what the script registers differs from what its manifest declares.

| | Python, `taji` | TypeScript, `@taji/process` |
|---|---|---|
| The plugin | `p = taji.plugin()` | `const p = plugin()` |
| A read of a product | `@p.read("<id>.<name>")` | `p.read("<id>.<name>", (ask) => rows)` |
| Live subs | `@p.stream`, `async def stream(sub)` | `p.stream(async (sub) => …)`, `sub.signal` aborting when the sub leaves |
| Rows and ends | `p.push(sub, rows)`, `p.end(sub, status, reason)`, `p.shut(sub, reason)` | the same |
| The hub | `await p.get(product, query)`, `rows=True` for rows decoded | `await p.get(product, query)`, `{ rows: true }` for rows decoded |
| The store's history, and what it holds | `async with p.scan(product, symbols, at) as scan`, `await p.held(product, symbols)` | `await p.scan(product, symbols, at)`, `await p.held(product, symbols)` |
| A row in the events log | `p.event(title, words, node)` | `p.event(title, words, node)` |
| A key's check | `@p.check` | `p.check(() => …)` |
| The login | `p.login`: `None` or `{id, label, secrets}`, each secret a marker | `p.login` |
| The relay | `taji.net.relay_http(host)`, `taji.net.relay_ws(host, path)` | `relayHttp(host)`, `relayWs(host, path)` |
| A stream to a host | `await taji.net.open_connection(host, port)`, tunnelled through the proxy | `socket(url)`, a `WebSocket` through the proxy |
| The clock | `taji.now()` | `now()` |
| A refusal | `raise taji.Refused(status, error, reason)` | `throw new Refused(status, error, reason)` |
| A test | `p.handle(line)` | `p.handle(line)` |
| Serve | `p.run()` | `p.run()` |

Read the clock with `now()`, never the system's, so a pinned debug kernel's time holds in the plugin and its rows replay the same. Any other exception answers `500 python` or `500 typescript` with its place, `at {file, line, column}`, the innermost frame in the plugin's own files. In TypeScript `console.log` writes to the plugin's log, never to the protocol.

## What can a written plugin not do?

On top of [what any process plugin cannot do](README.md#what-can-a-process-plugin-not-do-and-why):

- It runs in the OS sandbox and reads only its version's directory, its runtime (for TypeScript in a package, Taji's whole `bin/`, every file of which the release ships publicly) and its environment. On a host with no sandbox it is refused, with the sandbox's sentence.
- A written source reaches a plain-HTTP host only through a tunnel: its proxy admits `CONNECT` alone, so `fetch` and other HTTP clients reach https hosts, and `socket()` or `taji.net.open_connection` tunnels to a declared host.
- Your agent's token reads a written product over HTTP, where the read is marked for its next order, and not over the market socket (`403 scope`).
- A written pane imports nothing beyond `react`, Taji's three entries, its declared packages and its own files, and a bundle is at most 8 MiB: no directory under `ui/`.
- A written pane places no order unasked: it stages in your ticket or asks you to approve, and it never cancels, flattens or approves ([what a pane may do with orders](#what-can-a-written-pane-do-with-orders)).
- An environment no stored version needs is not removed yet, and versions cannot be deleted.

## See also

- [Add a data source](source.md): a source's rows and how their times are set.
- [The manifest](manifest.md): `[process.python] packages`, `[process.bun]` and every other table.
- [The process protocol](protocol.md): the messages both SDKs speak.
- [Security](../architecture/security.md): the sandbox, the proxy and the registries a write reaches.
- [The window half](window.md): the floor, the kit entry and orders from a pane.
