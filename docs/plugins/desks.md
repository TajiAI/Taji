# A plugin on each desk

**A process plugin can serve each desk on its own: a verb under `desk/{desk}/`, a node read afresh for each desk, a key in a desk's summary, a folder of records per desk that the kernel makes and removes, rows in the events log, notices, words for desk search and items in Quit's list.** The kernel checks every desk id before your code sees it, and everything your process pushes speaks under its own id, never over a core name.

A [desk](../reference/glossary.md#desk) is one line of work, and a plugin that works per desk keeps something different on each: [GEX](../../plugins/taji-gex/README.md) watches its own symbols on each desk, reads each desk's levels from them, names them in the desk's summary, keeps the list in that desk's folder and says when net gamma turns. This page uses it as its example throughout.

```mermaid
flowchart LR
  clients["Window and agent"] -->|"verb, read"| kernel["Kernel"]
  kernel -->|"checks the desk"| list["Desk list"]
  kernel -->|"verb, node, desk calls"| process["Plugin process"]
  process -->|"changed, field, event, search, busy"| kernel
  kernel -->|"makes, removes"| records["Records folder"]
  process -->|"reads, writes"| records
  kernel -->|"summary, events, search, busy"| clients
```

Read it from the left. Your window and your agent call a plugin's desk verb or read its desk node through the kernel, which first checks the desk against its own list. Only then does it call the process. The process answers, and on its own pushes what has moved: a node that changed, a summary key, an event row, search words, busy items. The kernel makes each desk's records folder and removes it with the desk; the process reads and writes inside it. What the process pushed reaches your window and your agent through the kernel's own reads.

## What does a plugin declare to serve a desk?

Each piece is a manifest row ([the manifest](manifest.md)); GEX declares all of them.

| Piece | Declared as | What the kernel does |
|---|---|---|
| A verb per desk | `[[kernel.verbs]]` whose `route` starts `desk/{desk}/` | checks the desk, then calls the process with `bindings.desk` |
| A node per desk | `[[kernel.nodes]]` whose `path` holds `{` | asks the process for the value at each read it does not keep ([below](#how-is-a-desks-node-read)) |
| A key in a summary | `[[kernel.fields]]` on `desk/{desk}` or `""`, the root | holds the value the process pushes until it exits |
| Records | `desk_records = true` | makes `<state dir>/plugins/<id>/data/desks/<desk id>/` and removes it with the desk |
| Notices | `notices = true` | may toast an event row the process asks to, at most one every 30 s |

GEX's manifest, `plugins/taji-gex/taji-plugin.toml`, declares all five.

Each consent line the install page shows comes from these rows: `desk_records` reads "Keeps records for each desk in its own folder. Deleting a desk deletes them; a desk snapshot does not carry them.", and `notices` "Can show notices in Taji's window, at most one every 30 s."

## How does the kernel check a desk?

Against its own list of the desks it holds, before any plugin's verb or node runs. A `{desk}` binding the list lacks is answered `404 no_node`, `no node at desk/<id>`, as `GET /read/desk/<id>` answers it, and the call never reaches the process. So the kernel calls the process only for a desk on its list, and a verb can trust its desk id.

The list follows the desks the kernel holds, not their directories: a desk made with no directory, a stateless kernel's (`TAJI_STATELESS=1`) and a snapshot boot's are in it, and their verbs and nodes answer. A compiled-in plugin's desk routes are checked the same way. A process plugin's desk verb is a row of `GET /read/routes`, beside the kernel's own.

## How is a desk's node read?

A node whose path holds `{` is pulled: each read the kernel does not keep is a `node` call to the process, `{path, bindings, query}`, made off the kernel's thread, so a slow answer holds up no other read. A process not running is started for it. It is answered within `call_timeout_s`, else `504 timeout`; if the process exits before it answers, or is waiting out its restart delay, `502 plugin_exited`; while it is off until the next boot (a first line that is not the hello, or a fifth exit in 10 minutes), `403 plugin_disabled`; or with the plugin's own refusal.

The kernel keeps the plugin's last 64 answers, by path and query, and answers a kept read again with no call. A value moves when the plugin says so: it sends `{"changed": {"path": "desk/<id>/taji-gex/levels"}}`, and the kernel drops the reads it keeps at and under that path and frames `changed <path>`, so a window drawing the node reads it again. The process's exit drops them all. There is no timer: the plugin knows when its figure moves, and a desk nobody reads costs no call. A `changed` path must bind one of the plugin's own `{` nodes; any other, `changed events` or a core node, is dropped and logged once, so a plugin cannot make Taji re-read what is not its own. A `set` of a `{` path is dropped too, since one value would then serve every desk.

`GET /describe` of a process plugin's node ends `; computed by <id>, not a Taji study`: the figure is the plugin's, never a study the kernel computed and tested. A compiled-in plugin's line carries no such label, since it is part of the build. An order your agent asks for after reading a process plugin's node, or a Desk's summary holding one of its keys, names the plugin on its approval card the same way: `Read <id>: computed by <id>, not a Taji study`.

## How does a verb that works on report back?

A verb declared `answers = "changes"` is answered `202` at once, `{"node": "desk/<id>/taji-gex/levels"}`, the verb's node bound as the call is, while the process keeps the call. The call stays open until the process answers it, exits, the desk is deleted or 30 minutes pass, and shows meanwhile in Quit's list as `<id>: <route>`. Its outcome is the node's next value: the process sends `changed` for it once done. A plugin holds at most 8 such calls; a ninth is `429 busy` and never reaches the process. [History and purchases](data.md#how-long-does-a-call-stay-open) says why the call is bounded: a plugin buys data only inside one.

## What does a plugin add to a desk's summary and the root?

A key it declares in `[[kernel.fields]]`, pushed while it runs: `{"field": {"node": "desk/<id>", "key": "taji-gex", "value": {"watching": ["equity:SPY"]}}}` puts that value under `taji-gex` in `GET /read/desk/<id>`, and `node: ""` puts a key in `GET /`. `value: null` removes it, a value is at most 4 KiB as JSON, and a key or node the manifest does not declare, or a desk the kernel does not hold, is dropped and logged once.

The key is one of the plugin's claims, or `<claim>_<word>`, for every plugin, compiled in or a process; a core key of the same name always wins, and a key another plugin already adds to the same node refuses the second plugin's seat. So a plugin cannot replace what your agent reads as `agent` or `desk` on the root.

A pushed key lasts until the process exits, then goes with everything else it pushed, so nothing stale stays behind a process that can no longer correct it. A process starts at its first call, so its keys appear once something calls it; a plugin whose keys must be there from the start declares `start = "boot"` ([Sidecars and children](sidecars.md#what-runs-from-boot)). GEX starts at first use, and at its first call tells the key of each desk its hello lists ([below](#how-does-a-plugin-learn-of-desks)) that has a watch list, so after a restart a desk's key appears once anything calls GEX.

## Where does a plugin keep a desk's records?

In `<state dir>/plugins/<id>/data/desks/<desk id>/`, which its process sees as `$HOME/desks/<desk id>/`, under `desk_records = true`. GEX keeps each desk's `watch.json` there.

- **Made** by the kernel for each desk with a directory: when the plugin is seated, when a desk is made and when one is restored at boot.
- **Removed** when a desk's delete is recorded, from every plugin's folder on disk, seated or not, so a plugin turned off when you delete a desk keeps nothing of it, and all of them with the plugin's home when you uninstall it. A desk missing at boot removes nothing, and a snapshot boot removes nothing.
- **Through a directory handle.** The process writes its `data/` while the kernel acts, so the kernel makes and removes these folders inside a handle on the plugin's folder whose lookups never leave it: a link the plugin plants at `data`, `desks` or a desk's folder is never followed out of its folder, and a removal follows none at all. A folder the plugin made read-only is still removed.
- **Not in a desk snapshot.** Restoring a desk does not bring its plugins' records back.

The hello's `records` says whether this boot keeps them. On a stateless or snapshot boot it is `false`: the kernel holds no desks root, and a folder an earlier boot made is not this boot's record, so keep and read none; GEX then answers its verbs `409 no_records`. The kernel does not enforce this: the process's `data/` stays writable on such a boot.

## How does a plugin learn of desks?

From two places in [the protocol](protocol.md#helloanswer):

- **The hello.** `desks` names the desks the kernel holds as it greets, each start's hello afresh, a desk with no directory included.
- **A `desk` call** for each desk made, restored or deleted while the process runs, `{"desk": {"made": "<id>"}}` and its kin, answered `null`. None is sent while the process is down, and none starts it. One that comes while the process starts is sent once it runs, so it may repeat a desk already known; treat `made` of a desk you hold as nothing. A `deleted` first settles the plugin's open calls on that desk, and its records folder goes with it.

## What does a plugin add to the events log?

A row under its own id: `{"event": {"title", "words"?, "node"?, "notice"?}}`, `title` at most 120 characters, `words` 1,000 and `node` one under its claims. `GET /read/events` lists it as a `plugin` row naming the plugin. Each plugin's rows are a ring of 100 of its own, apart from the 500 trading, link and agent rows, so a chatty plugin never pushes a fill out of the log.

A row is a notice when the manifest declares `notices = true`, the row asks for it, and the plugin had none in the last 30 s. Taji's window toasts it as `<id> · plugin: <title>`, its words under it; no linked channel tells it. A notice shows the plugin's id beside a plugin mark that none of Taji's own notices carry, never the name the plugin chose and never over the whole window, so a plugin named "Taji" or "Approvals" cannot pass for them. A row past the 30 s is kept and not toasted, and a plugin row sounds no alert unless it is a notice. GEX tells a sign change of net gamma between the two newest chain days it holds this way, once.

A process plugin's row names no account. A compiled-in plugin's may name an account handle, which the kernel resolves against your linked accounts as it does for trading rows.

## How does a plugin add to desk search and Quit's list?

**Search.** `{"search": {"desk", "texts", "found"?}}` replaces the plugin's texts for one desk, at most 16 KiB together. `GET /read/desks?q=` scores each query word found in them as it scores a desk's notes, and a ranked row shows `found` under the plugin's id, so two plugins that both find a desk both show. GEX searches each desk on its watched symbols and finds it as `GEX of SPY, QQQ`.

**Busy.** `{"busy": {"items"}}` replaces the plugin's items in `GET /read/busy`'s `running`, at most 8 of 80 characters, each shown `<id>: <item>` after one line per open `answers = "changes"` call. Quit's dialog lists them, so you see what quitting would stop. GEX says which day a backfill is quoting or buying.

Search texts and busy items vanish at the exit, as summary keys do. A `found`, a busy item and an event's title and words hold no control character, new lines included, and no bidi control: each is shown under the plugin's id, and a line that holds one is dropped.

## What does GEX answer on a desk?

Watching SPY on the boot desk, `POST /verb/desk/<id>/taji-gex/watch` `{"symbols": ["equity:SPY"]}`, is a `direct` verb, answered with the list GEX kept in the desk's folder:

```json file="examples/desks/watch.json"
{
  "symbols": [
    "equity:SPY"
  ]
}
```

GEX then pushes its summary key, `"taji-gex": {"watching": ["equity:SPY"]}` in `GET /read/desk/<id>`, and says its levels node changed. `GET /describe` of that node carries the label:

```json file="examples/desks/describe.json"
{
  "line": "GEX levels of each symbol the desk watches, from its newest held option chain (gamma, every expiry, USD per 1% move, rate 4%), and the desk's last backfill; computed by taji-gex, not a Taji study"
}
```

`GET /read/desk/<id>/taji-gex/levels` is a `node` call to the process, which reads the chain day the store holds with `held` and `scan`:

```json file="examples/desks/levels.json"
{
  "backfill": null,
  "symbols": [
    {
      "levels": {
        "above_spot": 40487453.86010844,
        "below_spot": -19390767.993270136,
        "call_wall": "143",
        "calls": 382920254.10353917,
        "delay_s": null,
        "delayed": null,
        "flip": "131.619428125",
        "magnet": "143",
        "max_pain": "141",
        "move": null,
        "move_high": null,
        "move_low": null,
        "move_used": null,
        "net": 21096685.866838455,
        "oi_date": null,
        "put_wall": "141",
        "puts": -361823568.2367007,
        "same_day": 0.0,
        "spot": "141.28",
        "ts_utc": 1796398200
      },
      "missing": null,
      "symbol": "equity:SPY"
    }
  ]
}
```

A backfill is an `answers = "changes"` verb: `POST /verb/desk/<id>/taji-gex/backfill` `{"symbol": "equity:SPY", "from": <four days back>}` is answered `202` at once with the node its outcome lands in.

```json file="examples/desks/backfill.json"
{
  "node": "desk/01a241ad-34c0-75ea-b767-427c00000002/taji-gex/levels"
}
```

That outcome, the node's `backfill`, is in [History and purchases](data.md#when-may-a-plugin-buy).

*Captured 2026-12-04 on a keyless headless kernel, with GEX staged in `TAJI_PLUGINS`, reading samplefeed's made-up SPY chain, which a `GET /get/chains?symbols=equity:SPY` before the watch put in the store.*

## What does a compiled-in plugin use?

The same table, through `taji_plugin`: `Build::pull` for a node read per request, `Plugin::on_desk` for each desk move, and `Emit::field`, `search`, `busy`, `record`, `cleared`, `event` and `changed` for what it pushes. The kernel turns a process's messages into the same frames, so a desk's summary, search, events and Quit's list read one source whatever kind of plugin wrote to them.

## What does a plugin your agent writes get?

Less: a [written plugin](written.md) declaring `desk_records`, `notices`, `[[kernel.fields]]`, `[grants] desks` or a node path holding `{` is refused at the write, `409 manifest`, as its verbs and skill already are. Its `busy` and `search` lines are dropped. It may add event rows, which are never notices.

## Which SDK serves it?

Each process SDK. In `taji-sdk`, the Rust SDK, `Plugin::pull` serves a desk node, `Plugin::on_desk` hears a desk move, and `Cx::desks`, `Cx::records`, `Cx::changed`, `Cx::field`, `Cx::event`, `Cx::notice`, `Cx::search` and `Cx::busy` do the rest (`packages/taji-rs/src/serve.rs`). Python's `taji` has `@p.pull`, `@p.on_desk`, `p.desks`, `p.records` and `p.changed` through `p.busy`; TypeScript's `@taji/process` has `p.pull`, `p.onDesk` and the same names ([each SDK's names](README.md#which-call-has-which-name-in-each-sdk)). A program of any language may send the [protocol's](protocol.md#pluginmessage-unasked) lines itself.

## What proves it?

`catalog_gate.sh` (`engine/crates/taji/scripts/`) boots GEX on temporary directories with no venue and checks the desk check, a pulled read, its summary key under a core one, its skill files, records swept with a deleted desk and kept on a snapshot boot. The headless test `catalog` (`engine/crates/taji-open/tests/headless/catalog.rs`) and GEX's own `plugins/taji-gex/tests/desks.rs` hold the rest.

## See also

- [History and purchases](data.md): `scan`, `held` and `buy`, the open call and the budget.
- [The process protocol](protocol.md): every call and message on this page, key by key.
- [The manifest](manifest.md): `[[kernel.verbs]]`, `[[kernel.nodes]]`, `[[kernel.fields]]`, `desk_records` and `notices`.
- [GEX](../../plugins/taji-gex/README.md): the plugin this page follows.
- [Use plugins](../guide/plugins.md): what you see of a plugin's notices and budget in the window.
