# Compatibility

Source of truth: `schema/wire.json` and `schema/taji.json`, classified change by change by hand: a change's CHANGELOG line names its class, and its `git diff schema/` is reported with it. `the_wire_fixture_is_the_kernels` (`engine/crates/taji/src/wire/fixture.rs`) holds `wire.json`, and `taji.json`'s last `$defs`, to the kernel, and `wire.json`'s `info.version` is `routes::API`; `api_moves_with_the_schema` (`engine/crates/taji-plugin/tests/schema.rs`) holds `taji.json` to its version. Taji's API is those two files; this page says which changes to them break a client and how the versions move. The wire is at `0.13.0` and the plugin contract at `0.4.0`.

## The two files

| File | What it is | Version | Held by |
|---|---|---|---|
| `schema/wire.json` | The wire as an OpenAPI 3.1 document: every route a token opens with its scopes, query words, body and answers, every data product and word, every socket frame | `info.version`, `routes::API` (`engine/crates/taji/src/wire/routes.rs`) | `the_wire_fixture_is_the_kernels` |
| `schema/taji.json` | The plugin contract: the manifest, the messages of `taji-plugin/1`, a window half's (`Frame*`), an expected answer's file (`PluginAnswer`, a written plugin's `answer.json`; `IndicatorAnswer`, an item of an indicator's) and a strategy lane's (`Strategy*`) | `version`, `taji_plugin::API` (`engine/crates/taji-plugin/src/lib.rs`) | `api_moves_with_the_schema`; its last `$defs`, an expected answer's and `Strategy*`, `the_wire_fixture_is_the_kernels` |

A running kernel serves its own `wire.json` at `GET /read/openapi`: one operation per row of `GET /read/routes`, then the rows its enabled plugins add. It names the wire's version as `x-taji-api` on every answer and as `api` in `GET /read/routes`; `x-taji-version`, and that answer's `version`, are the kernel's release. A socket's auth may say the version its client was written for, as `api`: the kernel closes one it does not speak 4400, naming both.

```sh
curl -s -H "x-taji-token: $(cat "$TAJI_STATE_DIR/wire-token")" "http://127.0.0.1:$(cat "$TAJI_STATE_DIR/wire-port")/read/routes" | jq -r .api
```

`wire.json` omits the routes no token opens (`POST /app/token` and the phone's door, `POST /verb/remote/pair/options`, `/pair` and `/challenge`), and a sub-form a row's header spells inside another's has no operation of its own (`GET /describe/catalog/<kind>/<id>` is spelled in the row of `GET /read/catalog/<kind>/<id>`). A client does not generate either.

## What a client tolerates

None of these is a breaking change:

- A member it does not know in an answer or a frame, and members in any order.
- A value it does not know where the schema lists an `enum`.
- A route, product, word or frame it does not know.

## What breaks a client

Nothing compares two schemas for you: whoever makes a change classes it by this table. Read each change on the side it touches. A request is a route's `parameters` and `requestBody`, a word, a socket's client frames, and the schemas only those reach; an answer is a route's `responses`, a node, a field, a socket's kernel frames, and the schemas only those reach. A schema both reach is read on both sides, and `taji.json` is always read on both.

| Change | Request | Answer |
|---|---|---|
| A route, product, word, frame, member or `$defs` entry added | additive | additive |
| One removed, or a member renamed (a removal and an addition) | breaking | breaking |
| A product column's `unit` added, changed or removed: a stored sum (`calc`) is worked out by it | additive | breaking |
| A word the kernel reads on a product's read added (`READ_WORDS`, `Product`'s `words` `name` `not` `enum`): a stored plugin whose product takes a word of that name no longer loads | breaking | breaking |
| A member's `type` changed | breaking | breaking |
| A member becoming `required`, or added `required` | breaking | additive |
| A `required` member becoming optional | additive | breaking |
| A member gaining `null` in its `type`, or a new `anyOf` / `oneOf` branch | additive | breaking |
| A member losing `null` | breaking | additive |
| An `enum` value (a word's value included) added | additive | additive |
| An `enum` value removed | breaking | additive |
| A member set `deprecated: true` | additive | additive |
| A bound, format, pattern or `$ref` changed | breaking | breaking |
| A `200` where the route answered a refusal, such as a table served while it is still read | additive | breaking |
| A route's `x-taji.scopes` narrowed | breaking | breaking |
| A route's `x-taji.gate` or `x-taji.effect` changed or removed | breaking | breaking |
| A route's `operationId` changed | breaking | breaking |
| A refusal status added to or removed from a route's `responses`, or a code to or from its `description` | additive | additive |

`description`, `summary`, `title` and `example` are prose, and may change in any release. A refusal's `error` is a value of `schema Code`; its `reason` is prose for a person and is in no schema.

A body member the kernel does not know is refused 400 `bad_ask`, so a client sends only what the schema names.

## The versions

| Change in a file | Its version |
|---|---|
| Breaking | The minor is raised in the same change (`0.15` to `0.16`) |
| Additive | Unchanged |

A person applies these rules; the two tests above hold only that each file is current and that `taji.json` changes with its version. While a version is 0.x a breaking change may land in any release, and that release's [CHANGELOG](../../CHANGELOG.md) names it: read it before you update a client.

No rules exist yet for 1.0.

## What you made in Taji

A view, a pane or a Python or TypeScript backend your agent wrote, an indicator, a playbook and a desk recipe made with one release, from 0.6.0 on, open in every later one. So what they are written in only gains optional parts, whatever the versions above say: a view's schema, the language of a sum (`calc`), a written plugin's manifest and messages, the file of an expected answer, and the names a written pane, a backend or an indicator imports. The kernel reads no new word on a product's read, for a stored backend may have a word of its own by that name.

Each release leaves such a set of tools in `engine/crates/taji/tests/fixtures/made/<version>/`, frozen, and every later build must open them all:

| Tool | Held by |
|---|---|
| A view | `every_releases_view_opens` (`engine/crates/taji/src/stock_panes.rs`) |
| A desk recipe, a playbook, an indicator and its expected answers | `heavy_every_releases_desk_playbook_and_indicator_open` (`engine/crates/taji/src/recipe.rs`) |
| A backend, a word of its own and its expected answers | `heavy_every_releases_typescript_backend_answers` and `every_releases_python_backend_answers` (`engine/crates/taji/src/plugin_check.rs`) |
| A pane | `plugins/stock/ui/eject.test.ts` type-checks its source; `packages/plugin/frame/kit.runtime.test.tsx` mounts the bundle its release made |
| A backend's and a pane's manifest | `every_releases_manifest_is_admitted` (`engine/crates/taji/src/written.rs`) |

`every_release_left_its_tools_and_none_was_edited` (`engine/crates/taji/src/made.rs`) refuses an edit of a frozen one. The next release's set, `made/next/`, uses every part of a view (`the_next_view_uses_every_part`) and every name a written pane may import (`packages/plugin/entries.test.ts`), and holds sums, expected answers and a word of a backend's own (`the_next_tools_ask_sums_and_keep_expected_answers`, `engine/crates/taji/src/made.rs`); nothing holds it to every name of a backend's or an indicator's SDK, or every function of a sum. The tests hold that a tool opens and that its expected answers stand, not that it draws every figure it drew.

A tool also states what it was written for:

- **A view's `v`**, the version it is written for, is optional, and absent means 1, the one this release reads. A pane whose view states a later one is kept as it is and drawn unread: `this view is written for a later Taji (version 2; this one reads 1)`.
- **A written plugin's `taji` range** is asked when your agent writes it, and never of a version already stored, so no later plugin contract stops it. A plugin installed from a file, a folder or a registry is asked at each launch.

## The SDKs

`@taji/plugin` (`private`) and the `taji-plugin` crate (`publish = false`) are not published; with the Python module `taji` (`packages/taji-py`) they come from this repository. What a written pane (`packages/plugin/pane/`) or a written backend (`packages/taji-ts`, `packages/taji-py`) imports only gains ([What you made in Taji](#what-you-made-in-taji)). While `taji.json`'s version is 0.x, any other name in an SDK can be renamed or removed in any release with no version change. `packages/plugin/entries.test.ts` lists the names an installed pane's frame imports, so a change to them shows in review.

## Indicators

A [custom indicator](../indicators/README.md) is stored as its Rust source, and the running release compiles it with the indicator SDK that release ships. An update therefore recompiles every stored version, and no build an earlier release made is used.

The SDK only gains names ([What you made in Taji](#what-you-made-in-taji)), but before 1.0 a stored version can read a value differently after an update (a unit, or what stands for an unknown), and one written before 0.6.0 can stop compiling. Taji never rewrites it:

- A version that no longer compiles is still held as `name@N`. The boot's log names it with the compiler's first line, its row in the Desk's versions says `"runs": false`, and a binding on it draws nothing and carries a `compile` fault at the compiler's line as `meta.fault` in `GET /get/indicators`. Writing the corrected source makes the next version.
- `Bar` can gain a field, so a script reads the bars it is given and builds none: `Bar { … }` is refused by the compiler.

## Not yet recorded

These can change with no version change:

- Which code a process plugin's refusal of a data read is served as: its 404 as `not_listed`, 400 as `bad_ask`, 501 `not_served` as `not_served`, any other as 502 `vendor`.
- A query word's accepted spellings beyond its type and its `enum` (a date's forms, a symbol list's syntax): they are in its `description`.
