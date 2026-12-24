# A plugin's window half

Source of truth: `schema/taji.json` (the `Frame*` types) and `packages/plugin/`; `schema_defs_documented` in `engine/crates/taji-docs/tests/docs.rs` holds this page to the schema, `packages/plugin/entries.test.ts` and `packages/plugin/frame/surface.test.ts` to the package.

This page is the contract between a plugin's window half, a frame, and Taji's window, for an installed plugin and for one your agent writes: what the frame is, the messages on its port, the names `@taji/plugin` exports, what a plugin contributes, what the floor allows and the theme tokens. To build a pane, follow [a pane](pane.md).

## A minimal window half

The smallest window half is one file, `plugin.tsx` in the plugin's `ui` directory: [the Memo pane](pane.md)'s, one pane that draws its plugin's node `memo`.

```tsx file="examples/pane/memo/ui/plugin.tsx" title="ui/plugin.tsx"
import { definePlugin, useNode } from "@taji/plugin";

function Memo() {
  const memo = useNode<{ text: string }>("memo");
  return <p style={{ padding: 12 }}>{memo.data?.text ?? "No memo yet"}</p>;
}

export default definePlugin({ id: "memo", panes: [{ kind: "memo.view", label: "Memo", Icon: () => <i />, Body: Memo }] });
```

1. **`definePlugin`** is the default export: the plugin's `id` and its `panes`, which `hello` offers and the manifest's `[ui]` must equal.
2. **`useNode("memo")`** reads `GET /read/memo` through [the floor](#the-floor) and again on each change.

Packed with `bun run ui/pack.ts <dir>` and placed right of a chart, it draws:

![The Memo pane in Taji's window, headed Memo, saying hello from the wire](examples/pane/shot.png)

*Captured 2026-12-04 on a keyless headless kernel, in Taji's window.*

## The frame

| Fact | Value |
|---|---|
| Where it runs | A sandboxed iframe (`sandbox="allow-scripts"`) at `GET /plugin/<id>/frame`: an opaque origin, no token, no network (`connect-src 'none'`). [Security](../architecture/security.md#what-can-a-pane-reach) holds the rest |
| Who mounts it | Taji's window, and a paired phone for an installed plugin. A local browser draws `<name> runs only in Taji's window`; a phone draws a written plugin's pane as the stock table over its first own product, else `<id>'s pane draws only in Taji's window` |
| On a phone | Path-loaded frame files carry the URL's `key` |
| Regions | `FrameCall` `mount` takes `panes`, `pages` or `home`. An installed plugin's host mounts `panes`, and `home` (one hidden frame, drawing nothing, where its items run) when it declares `[[ui.items]]` |
| Hello | The bundle sends `hello` with what `definePlugin` contributes. A disagreement with `[ui]`, or no `hello` within 10 s, renders the reason in place of the frame |
| Hung | Each plugin's frames, its layer renderers' too, load from `http://<label>.localhost:<port>` (`<label>` its id, `_` written `-0` and `-` written `-1`: `gate_tick` loads from `gate-0tick.localhost`) and run in a process of their own, so a frame that never yields freezes only its own plugin. From its `hello` the window pings each frame every second on its port; one that leaves a ping unanswered for 5 s is hung, and the window kills that plugin's frames process (a frame that says no hello within 10 s of loading reads "did not start" instead, with Restart too). Each of its panes then draws `<name> stopped responding, so Taji stopped it.`, `<name>` its manifest's `name`, with a Restart button, and each of its layers fails its builds with that sentence, its legend row's `!` carrying Restart too. A Restart mounts every frame of the plugin again in a new process: its panes, its items' hidden frame and its layers. Taji restarts nothing on its own: a loop would loop again. For a plugin your agent writes, the sentence is also a fault of its `window` row in `GET /read/plugins/<id>/health`, so your agent reads it, can fix the plugin and seat it again. A phone frames every plugin in one process and watches none: reload the page |
| New version | A pane whose plugin's row changes, a new version included, loads its next frame unseen over the shown one, which that frame replaces once its `mount` answers, so the pane shows no blank frame |
| Missing plugin | A pane whose plugin is not installed draws Not built, with the kernel's sentence |
| Chrome | The window's title reads "Taji is asking" only while Taji's own sheet holds the keyboard; a frame cannot change it. Ask for a key through a `[[link]]` form, never a field in a pane |

## The channel

One `MessagePort` joins the frame and the window. The window posts it on load with the message `taji-plugin/frame`. Each side calls functions the other serves, structured-cloned: a function inside `args` or a value crosses as a `FrameFn`, an event as `undefined`, and a refusal as data the receiver rebuilds as `Refused`.

| Type | Is |
|---|---|
| `FrameMessage` | The envelope: a call `{call, fn, args}` (`fn` a served name, or a `FrameFn`'s number), an answer `{answer, value}`, `{answer, refused: {path, status, body}}` or `{answer, thrown}`, or `{release}` for a handed function the receiver dropped |
| `FrameFn` | `{$fn: n}`: a function handed across, called by its number |
| `FrameOffer` | `{id, panes, items}`: what a bundle contributes, each list sorted, items as `<slot>/<id>`. `hello`'s offer must equal the manifest's `[ui]`, else `409 manifest` |
| `FrameHostCall` | A call of a name the window serves ([below](#calls-the-window-serves)) |
| `FrameCall` | A call of a name the frame serves ([below](#calls-the-frame-serves)) |
| `FrameAsk` | A message a frame sends on `/ws/market`: `get`, `stream`, `unsubscribe` |
| `FrameRefusal` | The window's answer to a `FrameAsk` it does not send: the kernel's error frame under the ask's id, `403` `scope`, no `seq` |

`packages/plugin/frame/surface.test.ts` pins each name, its fewest and most arguments, and every message against the schema. A change to any of them raises the schema's `version`, by its minor while it is 0.x. `hello` names the major alone (`API` in `packages/plugin/frame/channel.ts`, `0` today), so it does not tell one 0.x from another.

### Calls the window serves

`FrameHostCall`. Every call but `hello` and `fault` is refused `409 api` until a `hello` of this API's major has passed. A sentence names a plugin your agent wrote by its id.

| Name | Arguments | Does |
|---|---|---|
| `hello` | `{api, offer}` | Opens the channel. `api` other than this kernel's is `409 api`; an `offer` that differs from the manifest is `409 manifest`; either replaces the frame with the reason |
| `read` | `path` | `GET /read/<path>` where [the floor](#the-floor) admits it, else `403 scope`. `ui/settings` is answered with the frame's own keys and `taji.ticket.track` |
| `verb` | `path, body` | `POST /verb/<path>` where the floor admits it, else `403 scope`, sent with `x-taji-pane: <plugin id>` from the frame's grant, so the kernel holds it to a pane's rule ([orders](#orders-from-a-pane)); answers `{status, body}` |
| `verbOnLeave` | `path, body?` | The same post, under the same header, sent as the pane closes |
| `openSocket` | `path, {frame, opened, down}` | One socket per path, only `/ws/market` and `/ws/live`; its handlers are called with each frame. On `/ws/market` only a `FrameAsk` is sent; on `/ws/live` each header is held to the read floor |
| `run` | `id, args?` | A command the frame may run ([commands](#commands)), else `403 scope` |
| `key` | `init` | A chord (⌘, Ctrl or ⌥) always reaches Taji's keymap, whatever the frame did with it; a bare key reaches it when the pane left it unhandled outside a field. `403 scope` from a frame without focus |
| `overlay` | `depth` | How many overlays the frame holds open; Taji's Esc then calls `closeTopmost` |
| `pickSymbol` | none | Taji's symbol search; answers the picked item, or `null` when dismissed |
| `say` | `note` | One line in the window's note under the plugin's name (a written plugin's id), at most 200 characters |
| `setChartSymbol` | `symbol` | Sets the symbol of the chart the pane is linked to; `403 scope` from a pane linked to none |
| `ask` | `{text, rows}` | A draft in the trader's composer: `text` where the draft is empty, `rows` as JSON on a chip `taji://plugin/<id>/ask/<n>`; answers `"drafted"`, `"kept"` (the trader's own draft stood over `text`; the chip is added either way), `"full"` (five mentions already, or over 64 KiB together: nothing added) or `"none"` (no composer); refused only for the pane's own mistakes: `403 scope` without focus, `413 too_large` over 16 KiB of rows, `400 bad_ask` with neither or a `text` that is no string. Nothing is sent without Enter ([Ask the agent from a pane](pane.md#ask-the-agent-from-a-pane)) |
| `fault` | `{message, stack}` | The frame's fault: before a `hello` it replaces the frame with a fixed sentence and the frame's own words under it, set apart as the plugin's. It is logged, its message cut to 200 characters; a plugin your agent wrote has it posted to `POST /verb/ui/pane_fault`, its stack cut to 8 KiB, and reads it in its health's `window` row |
| `picked` | `fn`, `cls?` | Calls `fn` with the book's pick (`{id, alias, live}` or `null`), now and on each change; given a class `cls`, the book's account among those that trade it. Answers a function that stops it |
| `pointer` | none | A pointer pressed in the frame, pressed on its iframe so the grid focuses the pane and Taji's menus close |
| `state` | `snapshot?` | With a string, holds it as the pane's declared state in place of the last and answers `null`: `400 bad_state` when it is no string, `413 too_large` over 65,536 characters, the last standing. With none, answers what the pane holds, or `null`. The window never reads it and keeps it while the pane is open, for its next frame alone ([`usePaneState`](written.md#how-does-a-pane-keep-its-state-across-versions)) |

`read`, `verb`, `verbOnLeave`, `run`, `key`, `overlay`, `say`, `ask`, `setChartSymbol`, `state` and `fault` share one bucket, 50 a second with a burst of 100; past it the call is refused `429 rate`.

### Calls the frame serves

`FrameCall`.

| Name | Arguments | Does |
|---|---|---|
| `mount` | `region, id, props` | Draws the region's contribution, `id` the pane's `kind`; answers once it has drawn: its first commit in, its reads in or 2 s passed, a kept scroll offset restored |
| `props` | `props` | Draws it again with new props; before the body is first drawn, they take the place of `mount`'s |
| `closeTopmost` | none | Closes the frame's topmost overlay, on Esc |
| `item` | `slot, id, payload` | Runs the plugin's item. The payload is a `MenuAt` for `chart.menu@1` and `{arg, at}` for `composer.command@1`; a `chart.menu@1` rejection is said through `say`, any other rejects to the caller |
| `rendered` | none | Answers `{text, labels, truncated}`: the frame's `innerText`, the `aria-label` of each visible element, and whether either was cut (text at 64 KiB, 2,000 labels of 200 characters). It waits up to 2 s for the frame's reads to land |

### Asks on `/ws/market`

`FrameAsk`. A `stream` the window refuses is answered a `FrameRefusal` and never sent; a `get` goes on under your plugin's id, and the kernel refuses it.

| Ask | Fields | Refused when |
|---|---|---|
| `get` | `id`, `product`, `query` | The product, or one its `calc` reads, is neither the plugin's own `[[products]]` nor in `[grants] reads`, or the ask carries `refresh` |
| `stream` | `id`, `product`, and the product's words | The same; or it is `positions` without `[ui] trades` (with it, `positions` needs no listing), or another chart's `indicators` |
| `unsubscribe` | `id` | Never |

## `@taji/plugin` exports

Frames import `packages/plugin/index.ts`. `packages/plugin/entries.test.ts` lists its names and separates them from `window.ts` (the window's realm: the trade acts, `queryClient`, `market`) and `host.ts` (the shell), which a frame build does not resolve. [While 0.x](../reference/compatibility.md#the-sdks) a name no written pane may import can change in any release.

| Export | Signature |
|---|---|
| `definePlugin` | `(p: Plugin) => Plugin`; the default export of `<dir>/ui/plugin.tsx`. An installed plugin contributes `FramePlugin`, `{id, panes?, items?}`: write `definePlugin({…} satisfies FramePlugin)` to have the compiler hold it there |
| `useProduct`, `getProduct` | `<T>(product: Product, query: string \| null) => {data, error, pending, at}`, `at` the millisecond the answer or refusal landed; `getProduct<T>(product, query, signal?)` reads once. An own product is `<plugin>.<name>`, e.g. `useProduct<RowsBody>("acme.levels", "symbols=index:%24PULSE&from=…")` |
| `useRows`, `getRows` | `useProduct` and `getProduct` typed to a `RowsBody`: every product of Taji's answers one, however many symbols it is asked for and whether or not a sum is among its columns. `useDetails(item)` reads one symbol's `details` row, `detailsOf(body)` its row in a body held |
| `useTicks` | `(product: TickProduct, item: string \| null, words?: {ticks?: number}) => {rows: ArrowRow[]; lapsed: string \| null; provider?: string; refused?: Refused}`, `provider` who serves it and `refused` what refused the stream, e.g. `useTicks("acme.levels", "index:$PULSE")`; `TickProduct` is `depth`, `trades` or an own product; `ticks` folds a depth book to rows of that many ticks. It holds each frame's newest row, `depth` excepted (the book whole); a pane that lists rows as they stream accumulates them itself |
| `useNode`, `useNodes` | `<T>(path: string \| null, select?) => {data, error, pending}`; the same over `paths: string[]` |
| `read`, `verb`, `verbOnLeave` | `read(path, signal?)`; `verb(path, body, signal?) => Promise<{status, body}>`; `verbOnLeave(path, body?)` posts as the pane closes. `Refused` is the error of a refusal: `path`, `status`, `body`, its `message` the refusal as one sentence |
| `setting`, `keep`, `onSettings` | `setting<T>(key, fallback): T`; `keep(key, value \| null)` writes through the kernel; `onSettings(listener)` returns its stop |
| `run` | `<K extends keyof Commands>(id: K, ...args) => Promise<…>`, refused `no_command` where none provides it |
| `items` | `<K extends keyof Items>(slot: K) => Item[]` of that slot |
| `pickSymbol`, `say`, `sayRefused`, `ask`, `mention`, `usePickedAccount` | `() => Promise<string \| null>`, Taji's symbol search, `null` when dismissed; `(note: string) => void`, one plain line of at most 200 characters; `(body: unknown) => void`, a refusal's `body` as one sentence, marked refused (in a frame a plain line); `({text, rows}) => Promise<"drafted" \| "kept" \| "full" \| "none">` drafts a question, as the frame's `ask` above; `(path, name, text) => void` puts `text` on the agent's draft as a chip named `name` under `taji://<path>`, and in a frame does nothing; `(cls?: string) => {id, alias, live} \| null`, the book's picked account, or given a class, the book's account among those that trade it |
| `draft`, `DraftVerb` | `(account, act: DraftVerb, body) => Promise<{status, body}>`, `POST /verb/trading/<account>/draft/<act>`; `DraftVerb` is `stage`, `edit`, `clear` or `place`. A frame's passes only under `[ui] trades` ([orders](#orders-from-a-pane)) |
| `trackTerms` | `() => {track?: "bid" \| "mid" \| "ask"}`: what a stage or edit of a limit with no price adds to its body, the ticket's kept Bid, Mid or Ask choice (`taji.ticket.track`) |
| `useStage`, `STAGE_LOADING` | `() => "paper" \| "live" \| null`, the window's stage, `null` until `ui` answers; `STAGE_LOADING`, the sentence to show while it is `null` |
| `usePaneShown`, `useOverlay` | `() => boolean`, false while a page hides the pane; `(close: () => void, on = true)` takes Esc for `close` |
| `usePaneState`, `useScrollRegion` | `<T>(key: string, initial: T \| (() => T)) => [T, set]`, a `useState` whose JSON value the pane's next frame starts from; `(label?: string)`, the props of a focusable scroll region, whose offset a `label` keeps for the next frame. Outside a frame, `useState` and the kit's region |
| `SourceMark`, `TAJI` | `({eid, product, item?, by, delay?, plain?}) => ReactElement \| null`: who served a pane's figures, `by` the providers its answers name and `TAJI` what the kernel worked out. In Taji's own panes a press lists who could answer; in a frame it is words alone |
| `PaneSource`, `SourceRefused` | The pane's pin as a React context, `{deskId, paneId, product, provider, tell}`, `null` outside one; `({error}) => ReactElement \| null`, the line over a pane whose pinned provider refused, with the way back to Auto. Set by the window, `null` in a frame |
| `useBars`, `useQuote`, `useChain`, `useBook`, `usePositions`, `useQuotes`, … | Taji's own data hooks, with `*Each` forms. In a frame each reads through the floor, so one whose product or path the manifest does not grant is refused |

Three more entries are a frame's: `@taji/plugin/chart` (`Chart`, `treemap`, `stepped`, `Units`, `PlotTokens`: [Draw with `Chart`](#draw-with-chart); [a chart with no backend](pane.md#draw-a-chart-with-no-backend)), `@taji/plugin/kit` and `@taji/plugin/layer` (`defineLayer`, `columnsOf` and the layer contract's types: [a chart layer](layer.md)). `packages/plugin/entries.test.ts` holds the chart entry's names and that it reaches no window module.

`@taji/plugin/kit` (`packages/plugin/kit/index.ts`) is Taji's own parts: `Table`, `Dropdown`, `Float`, `Said`, `Switch`, `Segmented`, `TabBar` and their helpers, the layout and trading parts a `taji.view` is drawn with (`Stack`, `Card`, `Stat`, `Slider`, `SymbolInput`, `Words`, `Candles`, `Listing`, `Payoff` and the rest, their props in [`view-kit.md`](../../agent/skills/taji/references/view-kit.md)), Base UI's `Dialog`, `Menu`, `Popover` and `Tabs`, and a set of lucide icons. `SymbolInput` takes `label`, `value`, `onValueChange` and `eid`; `Words` `text` and `figures`; `Candles` `of` and `levels`. The frame runtime serves the window's one copy of each, so a kit part and a pane's own Base UI part share one dismiss and focus context. A written pane's checker types it by `packages/plugin/pane/kit.d.ts`, whose props are the subset Taji's option pane passes.

A pane adds nothing up itself. A part whose `words` hold `calc` draws a sum the kernel worked out ([Sums](../reference/wire.md#sums)): its figure, or its column's head, says the formula on hover, on focus and to a screen reader, its source line reads `Worked out by Taji` before the providers, and it is read again as a quote the sum read moves. A hook takes the word in its `query`. `[grants] reads` lists every product a sum reads beside the one it is asked on, `calc` among them where that is the product; a sum over another is refused (`scope`).

The rest (`act`, `setSymbol`, `setView`, the display-zone helpers) are Taji's own acts and types; the complete list is `INDEX` in `packages/plugin/entries.test.ts`.

## Draw with `Chart`

### What `Chart` gives you

`Chart` (`packages/plugin/chart/index.tsx`) draws the `Shapes` your function returns as DOM, so you write none of this:

- A tile for each rect, in the theme's colours.
- The `labels` you ask for, boxed in each tile at the largest size that fits and dropped where none does.
- A tooltip of the `tip` columns of the row under the pointer or the focused tile, printed by each column's unit.
- Arrow keys that move between tiles, Home and End that reach the first and the last, and Enter, Space or a click that calls `onPick(row)`.
- On a phone, the tooltip docked to the plot's foot, a tap focusing a tile, a tap on the focused one picking and a finger drawn across focusing each tile it passes; drawn up or down, it scrolls the page.
- A place in `GET /read/ui/capture`, since the tiles are DOM.

A `Chart` states what it drew in `data-chart-shapes` as `{"rects", "labels"}`, with `"marks"` where it drew lines, areas, bands or scatter, which `check` reads.

### `shapes` and when it reruns

`shapes(size, tokens)` returns the picture for a plot of `size` pixels (`{w, h}`) and the theme's `tokens` (`up`, `down`, `ink`, `muted`, `surface1`, `surface2`, each `0xRRGGBBAA`). It runs when `rows`, the plot's size or the tokens change, and not on any other render. Build `rows` in `useMemo`, as [the pane guide's scaffold](pane.md#draw-a-chart-with-no-backend) does: a new object each render redraws each render.

### `treemap` and `stepped`

`treemap(rows, opts, size, tokens)` (`packages/plugin/chart/treemap.ts`) tiles each row by its `size` column, squarified, with the rows grouped under header strips by the `group` column where you name one; `labels` are the columns written in each tile. A row whose size is not above 0 draws nothing, and the shapes' `note` says `N of M sized`. With `colour`, each tile takes `stepped(value, step, tokens)` (`packages/plugin/chart/stepped.ts`): seven steps, `step` apart and clamped at three either side of 0, so `step: 1` runs from −3% to +3%, with 0 a neutral grey. A null `colour` cell is `NaN`, drawn `surface2` as no quote, never as step 0. Without `colour` every tile is `surface2`. A tile's area is its datum, so small tiles stay small (WCAG 2.5.8's essential exception), and every tile is reached by the arrow keys; a pane that picks from tiles also offers the pick another way where it can (a search, a list).

### `units`

`units` names each column's `Unit`: `price`, `usd`, `shares`, `contracts`, `ratio`, `percent` or `count`. `{unit: "percent", signed: true}` also prints a `+` on a positive cell, so the tooltip reads `+3.77%` and `−3.01%` for a change. A column with no unit prints on the K, M, B ladder.

### Rows to columns

`columnsOf(rows, numeric, lists, strings)` (`packages/plugin/layer/rows.ts`) turns served rows into the columns `treemap` reads: each `numeric` column a `Float64Array`, a null `NaN`, and each `strings` column an array of text, a null cell `""`. A Decimal128 column arrives in the row as a string of its exact digits, `"215600000.0000000000"`, so a figure keeps every digit through the page (`cellOf` in `packages/plugin/state/data.ts`); `columnsOf` converts the columns you name `numeric` to numbers, and it converts nothing else.

## Panes and slots

`Plugin` is `{id, panes?, pages?, fills?, items?, commands?}` (`packages/plugin/plugin.ts`). An installed plugin contributes `panes` and `items`, and a written one `panes` alone, each declared in `[ui]` and equal to its `hello` (a disagreement is `409 manifest`), and `pages` from its manifest alone: a pane `[ui]` marks `page`; [layers](layer.md) need no bundle. A taken id, pane kind, item, command or page, or a page id that is one of the shell's own views, leaves an installed plugin out of the window, with a console warning; a compiled-in one throws at registration.

### `panes`

`Pane` is `{kind, label, Icon, Body, Preview?, size?, Tools?, link?, bare?, keep?, source?}`.

| Field | Meaning |
|---|---|
| `kind`, `label` | The kernel's pane kind, `<plugin id>.<word>`, and its name |
| `Icon` | The dock's and the gallery's glyph. An installed pane's is its `[[ui.panes]]` `icon`, else its label's first letter |
| `Body` | `ComponentType<PaneProps>`, a pane in the canvas, a tab or the dock's popup |
| `Preview?`, `Tools?` | The gallery card's still sketch (compiled-in panes only); a component drawn in the host's head after the title |
| `size?` | `{w?, h?, min?: {w, h}}` in px: the popup's first size, absent 480x420; `min` the least a popup's corner leaves it, absent 200x120 |
| `link?` | `true`: the body follows `chart`, and the host's head leads with the link key |
| `bare?` | `true`: the host draws no `.pane-body`, and on a phone no head |
| `keep?` | `true`: the body stays mounted under a page, hidden and inert (`usePaneShown` false); any other renders nothing there |
| `source?` | The one product the kind is about: the provider pinned to the pane answers the body's reads of it (`PaneSource`) |

An installed pane's entry in the window is `kind`, `label`, `Icon` and `Body` (`ui/src/shell/installed.tsx`); the other fields apply to a compiled-in pane's.

`PaneProps`:

| Prop | Type | Meaning |
|---|---|---|
| `deskId`, `chart` | `string \| null` | The open desk, and the node of the chart the pane follows: its link group's first chart, else the focused one |
| `place` | `string` | `<desk>/<pane>`: key per-pane settings by it, so two panes of one kind keep each their own |
| `paneId` | `number` | The pane's id in the layout |
| `props` | `unknown` | The pane's props as the layout holds them, checked against its kind's schema by the kernel and replaced whole by `layout/set_props`; `null` or absent where it holds none |
| `active`, `maximized` | `boolean` | Whether the pane is the focused one, and whether it fills the canvas |
| `onMaximize` | `(() => void) \| null` | Maximizes the pane (a phone's Expand, the head menu's Maximize); `null` where there is none |
| `linked` | `boolean` | The pane is in a link group with a chart on this layout, so `chart` is that group's; a chart pane is a member and keeps the focused chart |

### `items`

`Item` is `{slot, id, order, label, hint?, run}`: a row a Taji surface draws. `id` is `<plugin id>.<word>`, `label` 1 to 40 characters in `[[ui.items]]`, `order` the position among rows, lowest first. An item joins an `Items` slot (`@n` its version); a slot Taji does not know stays dormant.

| Slot | `run` is called with | Drawn |
|---|---|---|
| `chart.menu@1` | `(at: MenuAt)`: `{chart, symbol, price, time}`, `price` the menu's price word or `null`, `time` the bar's `t` in UTC seconds or `null` | A row in the chart's right-click menu, when a symbol is set. A rejection is said through `say` |
| `composer.command@1` | `(arg: string, at: CommandAt)`: `{deskId, chart}` | `/<word>` in the composer, from `id` `<plugin>.<word>`; two plugins sharing `<word>` both show with their plugin's name. `hint`, up to 200 characters, is the row's second line; a rejection shows its words in the composer |

### Pages

A `[[ui.panes]]` row with `page = true` ([the manifest](manifest.md#uipanes)) is also a left bar entry, at most 4 a plugin. Each is a `pane` page: its `id` is the pane's kind lowercased with every character outside `[a-z0-9_]` written `_`, its `order` 1000 plus its index among the plugin's page panes, and its icon and label the pane's. It opens that pane on the active desk, like Taji's own views, and is off while no desk is open; its tip names the plugin by id. A phone shows no pane page.

### Compiled-in only

`fills` and `commands` are not contributed by an installed plugin.

| Contribution | Shape | Meaning |
|---|---|---|
| `fills` | `{slot, order, Body}` | A body drawn in a `Slots` slot: `toolbar.{left,center,right,trade}@1` (`ToolbarProps`), `details.sections@1` (`{item, keyStats, shown}`), and `details.news@1` (`{symbol}`) |
| `commands` | `{[id]: fn}` | What a plugin gives others to `run` |

### Commands

`Commands` (`packages/plugin/plugin.ts`): each takes at most one argument.

| Command | Takes |
|---|---|
| `chart.showTable@1`, `chart.downloadData@1` | none |
| `chart.openSettings@1` | `{chart, tab?}` |
| `chart.wantAlert@1`, `chart.wantSelected@1` | `id \| null` |
| `chart.autoTimeframe@1` | `{chart}`, answers a promise |
| `reference.showNews@1` | `symbol \| null` |
| `reference.showFilings@1` | `Shown \| null` |
| `reference.showFinancials@1` | `{item, tab?}` |
| `watchlist.openNotes@1` | `item \| null` |

A frame's `run` takes `reference.showNews@1`, `reference.showFilings@1`, `reference.showFinancials@1`, `watchlist.openNotes@1`, `chart.showTable@1`, and `chart.openSettings@1` on its own chart: the six of `FrameCommands`.

## Pack, serve and open

| Item | Rule |
|---|---|
| Source | `<dir>/ui/plugin.tsx` default-exports `definePlugin({id, panes, items})` from `@taji/plugin`, never `@taji/plugin/window` or `@taji/plugin/host`: a frame build resolves neither (`ui/mock/frame/vite.config.ts`). A plugin your agent writes is transformed by the kernel at its write instead of packed ([how your agent writes a pane](written.md#how-does-your-agent-write-a-pane)) |
| Pack | `bun run ui/pack.ts <dir> [--out <out dir>] [--watch]` writes `<dir>/ui/index.js`, and `<dir>/ui/index.css` where it imports a sheet; `--out` writes them to another directory. `--watch` repacks, and the pane, closed and opened again, loads the new bundle. Exit 1 on a failed build, or with neither a `plugin.tsx` nor a layer builder to pack (`ui/pack.ts`) |
| Frame document | `GET /plugin/<id>/frame` while the row is enabled, under `Content-Security-Policy: sandbox allow-scripts; default-src 'none'`, `Cache-Control: no-store`, in one of two forms by what the package holds. Packed: `/app/frame/kit.css`, the package's `<dir>/ui/index.css` where there is one, `<div id="root">` and `<dir>/ui/index.js`. Modules, where it holds `.pane/plugin.js` (a written plugin's), which wins: `kit.css`, the runtime's sheet, the version's own `pane.css` where it holds one, an import map naming `react`, `react/jsx-runtime`, `react-dom`, `@taji/plugin`, `@taji/plugin/chart` and `@taji/plugin/kit` in the runtime under `/app/frame/runtime/0/`, and the runtime's `boot.js`, which imports the pane's `plugin.js`, its one bundled module, by the URL `#root` names; its `script-src` holds the map's hash and those two paths alone, its `style-src` the runtime's and the version's sheets. 404 for an id no plugin holds |
| Frame files | `GET /plugin/<id>/ui/<file>`: `<dir>/ui/index.js`, `<dir>/ui/index.css`, a declared icon or a layer's `ui/<name>.js`; a written pane's module `.pane/<name>.js` at `ui/<nonce>/<N>/<name>.js`, `<nonce>` drawn at each launch and `<N>` the seated version, never its source or its map, and its sheet `.pane/pane.css` there; 404 for any other file. No token; on a phone the `key` (`engine/crates/taji/src/wire/plugin_ui.rs`) |
| Refused row | A package missing `<dir>/ui/index.js` (unless its `[ui]` holds [layers](layer.md) alone) or a declared icon |
| Add a pane | `POST /verb/desk/<id>/layout/add_pane {"anchor_pane_id": <paneId>, "position": "right", "kind": "<plugin>.<word>"}` |
| Close a pane | `POST /verb/desk/<id>/layout/close_pane {"pane_id": <paneId>}` |
| Find a pane | `GET /read/desk/<id>/layout`: `panes[]` holds each `paneId` and `kind` |
| Open the window | `TAJI_STATE_DIR=<state> TAJI_WIRE=<port> taji ui` against a running kernel (`TAJI_WIRE` defaults to `7780`; `<state>/wire-port` holds the port of a kernel booted with `TAJI_WIRE=0`). A debug kernel starts `<repo>/window`, keyed; `TAJI_WINDOW=<window dir>` runs that directory unkeyed. End both with `POST /verb/ui/quit` |

## The floor

The window holds every frame to its manifest and denies by default (`packages/plugin/frame/floor.ts`, `packages/plugin/frame/host.tsx`); `packages/plugin/frame/floor.test.ts` holds the reads against every `/read/` route of `schema/wire.json`.

| Call | Admitted | Else |
|---|---|---|
| `verb`, `verbOnLeave` | Its pane's chart's `set_symbol`; its own `plugin.<id>.*` settings; a route of its own `[[kernel.verbs]]`, none under `trading/`, `link/`, `agent/`, `ui/` or `plugins/`, and the verb's `scopes` must hold `page`; under `[ui] trades`, `trading/<acct>/draft/{stage,edit,clear,place}` of any account, only while the frame has focus | `403 scope` |
| `read` | Every root but the private ones (`DENIED_ROOTS`: `agent`, `approvals`, `strategies`, `busy`, `channels`, `desk`, `desks`, `events`, `flows`, `link`, `plugins`, `recorder`, `remote`, `reports`, `trading`, `ui`, `voice`), so what Taji computes from market data reads as the agent reads it. Under a private root it reads `ui` itself, its chart and under it, and its claimed nodes directly or after `desk/<word>/`. `ui/settings` is answered with its own `plugin.<id>.*` keys and `taji.ticket.track`. Under `[ui] trades`, `trading/book` and `trading/<acct>/<read>` of any account, `<read>` one of `draft`, `ticket`, `account`, `capability`, `orders`, `fills`, `trades`, `groups`, `analytics`, `awaiting` (`TRADING_READS`); no other `trading/` read | `403 scope` |
| `/ws/market` | `get` and `stream` of its own `[[products]]` and `[grants] reads`, and a `stream` of `positions` under `[ui] trades`; never with `refresh` | `403` `scope` |
| `/ws/live` | Headers naming only paths it may read; any other change arrives as the paths of its own reads it makes stale | none |
| `run` | The six commands above | `403 scope` |
| Rate | 50 calls a second, burst 100, of `read`, `verb`, `verbOnLeave`, `run`, `key`, `overlay`, `say`, `ask`, `setChartSymbol`, `state` and `fault` together | `429 rate` |

A path the browser's URL parser would change (a `..` or `.` segment, an empty one, `\`, `#`, a space) is refused `scope`, and a verb path carries no query. The four draft verbs are the only order verbs that pass.

### Orders from a pane

`[ui] trades = true` in the manifest grants a pane the trading reads, the `positions` stream and the four draft verbs above. The Plugins card and the pane's head show the grant. With it, a pane stages and asks; you send:

- **Stage.** `draft(account, "stage", body)` puts the order in Taji's ticket for that account, its face marked as the pane's. You read it, change it and send it there as your own.
- **Place.** `draft(account, "place", body)` always waits for your approval, whatever the account, paper or live, and whether approvals are on or off. The kernel holds this, not the window: the host sends every frame verb with `x-taji-pane`, and a verb under that header is never by hand, so a pane cannot approve its own order. On approve, the order is sent as yours.
- **No other order verb.** A pane cannot cancel, flatten or arm a strategy; those stay in Taji's book, ladder and sheets.

Each draft verb needs the frame's focus, so only the pane you are using acts. `usePickedAccount(cls)` follows the account the book has picked, and `trackTerms()` adds the ticket's Bid, Mid or Ask choice to a limit you name no price for.

## Kit tokens

The frame loads Taji's theme, `/app/frame/kit.css` (`packages/kit/tokens.css`), whose colours go vivid on a wide-gamut screen as the page's do, and whose `#root` is what a pane's body is in Taji's window: a flex column filling the frame, its type sized as a pane's; the package's own `<dir>/ui/index.css` is drawn as written, its own `@media (color-gamut: p3)` rules included. A `<select>`, a `<textarea>`, and an `<input>` or `<button>` with no class take the kit's ground, rim and type; any rule of yours wins. The promised tokens: `--ground`, `--surface-1`, `--surface-2`, `--surface-3`, `--line`, `--line-strong`, `--ink`, `--ink-2`, `--ink-3`, `--accent`, `--on-accent`, `--up`, `--down`, `--well`, `--focus`, `--sans`, `--mono`, `--fs-micro`, `--fs-dense`, `--fs-body`, `--fs-ui`, `--fs-title`, `--fs-table`, `--fs-table-2`, `--fs-table-3`, `--sp-2`, `--sp-4`, `--sp-8`, `--sp-12`, `--sp-16`, `--sp-24`, `--r-control`, `--r-card`, `--dur-1`, `--dur-2`, `--ease-out`, `--surface-card`, `--hair-glass`, `--up-list`, `--series-1`, `--series-2`, `--series-3`, `--series-4`, `--series-5`, `--series-6`, `--fs-figure`, `--sp-32`, `--sp-48`. Only these are promised; any other kit token may be renamed or removed.

## See also

- [A pane](pane.md): build and pack one.
- [Plugins your agent writes](written.md#how-does-your-agent-write-a-pane): a pane your agent writes, which the kernel transforms.
- [A chart layer](layer.md): draw on the chart with no frame.
- [The manifest](manifest.md): the `[ui]` table a frame's offer must equal.
- [The process protocol](protocol.md)
- [Security](../architecture/security.md#what-can-a-pane-reach): what a frame cannot reach.
