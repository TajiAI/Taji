# Compatibility

Source of truth: `schema/wire.json` and `schema/taji.json`, classified change by change by hand: a change's CHANGELOG line names its class, and its `git diff schema/` is reported with it. `the_wire_fixture_is_the_kernels` (`engine/crates/taji/src/wire/fixture.rs`) holds `wire.json`, and `taji.json`'s `Strategy*` `$defs`, to the kernel, and `wire.json`'s `info.version` is `routes::API`; `api_moves_with_the_schema` (`engine/crates/taji-plugin/tests/schema.rs`) holds `taji.json` to its version. Taji's API is those two files; this page says which changes to them break a client and how the versions move. The wire is at `0.12.0` and the plugin contract at `0.4.0`.

## The two files

| File | What it is | Version | Held by |
|---|---|---|---|
| `schema/wire.json` | The wire as an OpenAPI 3.1 document: every route a token opens with its scopes, query words, body and answers, every data product and word, every socket frame | `info.version`, `routes::API` (`engine/crates/taji/src/wire/routes.rs`) | `the_wire_fixture_is_the_kernels` |
| `schema/taji.json` | The plugin contract: the manifest, the messages of `taji-plugin/1`, a strategy lane's (`Strategy*`) and a window half's (`Frame*`) | `version`, `taji_plugin::API` (`engine/crates/taji-plugin/src/lib.rs`) | `api_moves_with_the_schema`; its `Strategy*` `$defs`, `the_wire_fixture_is_the_kernels` |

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

## The SDKs

`@taji/plugin` (`private`) and the `taji-plugin` crate (`publish = false`) are not published; with the Python module `taji` (`packages/taji-py`) they come from this repository. While `taji.json`'s version is 0.x, a name in an SDK can be renamed or removed in any release with no version change; only the two files under `schema/` are held to the rules above. `packages/plugin/entries.test.ts` lists the names an installed pane's frame imports, so a change to them shows in review.

## Indicators

A [custom indicator](../indicators/README.md) is stored as its Rust source, and the running release compiles it with the indicator SDK that release ships. An update therefore recompiles every stored version, and no build an earlier release made is used.

Before 1.0 the SDK can change in any release, with no version change. A stored version can then stop compiling, or compile and read a value differently (a unit, or what stands for an unknown). Taji never rewrites it:

- A version that no longer compiles is still held as `name@N`. The boot's log names it with the compiler's first line, its row in the Desk's versions says `"runs": false`, and a binding on it draws nothing and carries a `compile` fault at the compiler's line as `meta.fault` in `GET /get/indicators`. Writing the corrected source makes the next version.
- `Bar` can gain a field, so a script reads the bars it is given and builds none: `Bar { … }` is refused by the compiler.

## Not yet recorded

These can change with no version change:

- Which code a process plugin's refusal of a data read is served as: its 404 as `not_listed`, 400 as `bad_ask`, 501 `not_served` as `not_served`, any other as 502 `vendor`.
- A query word's accepted spellings beyond its type and its `enum` (a date's forms, a symbol list's syntax): they are in its `description`.
