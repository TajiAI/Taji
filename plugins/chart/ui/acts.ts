// Every chart act the window makes, as the one post the MCP tools make for it
// (`agent/src/mcp/wire.ts`): the same verb on the same node with the same body,
// so the window and the agent drive one kernel the same way. A view act carries
// its patches, what the window already knows it changes, which `send` paints
// before the post leaves (`state/act.ts`).
import type { Session } from "@taji/kit/state/item";
import { FIB_LEVELS, takesLevels, type DrawingTool } from "./drawings";
import { WIDTHS } from "./objects";
import { fieldPatch, setting, type Node, type Patch } from "@taji/plugin";
import type { Post } from "@taji/plugin/window";
import { type Kind, type Notify, type When, channel, isTool, moving } from "@taji/kit/chart/alerts";

/** List node `key` with its row `id` made `change(row)`, null dropping it; the list itself where unread, without it or unchanged. */
const rowPatch = (key: string, id: string, change: (row: Node) => Node | null): Patch => ({
  key,
  field: [],
  apply: (prior) => {
    if (!Array.isArray(prior)) return prior;
    const rows = prior as Node[];
    const at = rows.findIndex((row) => row.id === id);
    if (at < 0) return prior;
    const now = change(rows[at]!);
    if (now === rows[at]) return prior;
    return now === null ? rows.filter((_, i) => i !== at) : rows.map((row, i) => (i === at ? now : row));
  },
});

const watchPatch = (deskId: string, id: string, change: (row: Node) => Node | null) => [rowPatch(`desk/${deskId}/watches`, id, change)];
const stated = (state: string) => (row: Node) => (row.state === state ? row : { ...row, state });

/** The style `add_annotation` and `update_annotation` take. */
export type Style = { color: string; opacity: number; width: Width; line_style: "solid" | "dashed" | "dotted"; text?: TextStyle };
/** A note's or callout's settings rows, as the kernel's `TextStyle` keeps them; colours `#RRGGBB` or `#RRGGBBAA`. */
export type TextStyle = {
  color: string;
  size: number;
  bold: boolean;
  italic: boolean;
  background: string | null;
  border: string | null;
  border_width: number;
  wrap: boolean;
  title: string | null;
  visibility: Visibility | null;
};
/** An interval unit's inclusive `[from, to]` count, null unticked. */
export type Span = [number, number] | null;
export type Visibility = { ticks: boolean; seconds: Span; minutes: Span; hours: Span; days: Span; weeks: Span; months: Span; ranges: boolean };
export type Width = keyof typeof WIDTHS;

/** One condition on the price: a level (`upper` only on a channel), or a move's `value` over `bars` (`moving_*`); `of` an
 *  indicator source (absent, the price) and `kinds` a bound that is the price or a plot in place of its typed value. */
export type Condition = { when: When; price: number; upper: number; value?: number; bars?: number; of?: Kind; kinds?: { price?: Kind; upper?: Kind } };
/** Whether a side is read over bars: a plot or a product's column; a table's value has no series. */
const series = (one: Kind | undefined) => typeof one === "object" && !isTool(one);
/** Whether `c` reads a plot, which the kernel computes over the Interval's bars. */
export const plotted = (c: Pick<Condition, "when" | "of" | "kinds">) =>
  series(c.of) || (!moving(c.when) && (series(c.kinds?.price) || (channel(c.when) && series(c.kinds?.upper))));
/** An alert as the Create alert dialog sends it (`watches/add`); an empty message the default. A move's or a
 *  drawing's `interval` absent is the chart's; `and` is a second condition both must meet; `drawing` an annotation's id,
 *  whose level the kernel computes each poll in place of `price`. */
export type AlertForm = Condition & {
  symbol: string;
  drawing?: string;
  interval?: string | null;
  /** The session the alert's spot drains in; on a drawing the kernel reads its chart's, so it is never sent. */
  session?: Session;
  and?: Condition[];
  trigger: "once" | "every";
  expires_utc: number | null;
  message: string;
  name: string;
  notify: Notify;
};

/** `zone`'s offset at `ms` as a schedule's zone is named: `UTC-4`, `UTC+5:30`, `UTC`. */
export function zoneWord(zone: string, ms: number): string {
  const name = new Intl.DateTimeFormat("en-US", { timeZone: zone, timeZoneName: "shortOffset" }).formatToParts(ms).find((part) => part.type === "timeZoneName")?.value;
  return (name ?? "GMT").replace(/^GMT/, "UTC").replace(/^UTC[+-]0$/, "UTC");
}
/** A new alert's, the defaults. */
export const NOTIFY: Notify = { toast: true, sound: true, sound_secs: 0, schedule: "24/7", agent: false };

/** A condition's own keys, as `watches::adding` takes them. */
const conditionBody = ({ when, price, upper, value, bars, of, kinds }: Condition) => {
  const source = of && of !== "price" ? { of } : {};
  const lo = kinds?.price ?? price;
  const hi = kinds?.upper ?? upper;
  return moving(when) ? { when, ...source, value, bars } : channel(when) ? { when, ...source, price: lo, upper: hi } : { when, ...source, price: lo };
};

/** An edit always carries `and`, so a removed second condition is dropped. */
const alertBody = ({ when, price, upper, value, bars, of, kinds, interval, and, drawing, session, ...form }: AlertForm, edit = false) => ({
  ...form,
  ...(session && !drawing ? { session } : {}),
  ...(drawing ? { drawing, when } : conditionBody({ when, price, upper, value, bars, of, kinds })),
  // An edit back to the price says so: the kernel keeps a key the body leaves out.
  ...(edit && !drawing && (!of || of === "price") ? { of: "price" } : {}),
  ...((drawing || plotted({ when, of, kinds }) || [{ when }, ...(and ?? [])].some((one) => moving(one.when))) && interval ? { interval } : {}),
  ...(and && (and.length > 0 || edit) ? { and: and.map(conditionBody) } : {}),
});

export const addAlert = (deskId: string, form: AlertForm): Post => ({ path: `desk/${deskId}/watches/add`, body: alertBody(form) });
/** The whole form: the kernel re-arms the alert on any edit, the Save. */
export const editAlert = (deskId: string, id: string, form: AlertForm): Post => ({ path: `desk/${deskId}/watches/edit`, body: { id, ...alertBody(form, true) } });
/** One bound moved: the line dragged. */
export const moveAlert = (deskId: string, id: string, key: "price" | "upper", price: number): Post => ({
  path: `desk/${deskId}/watches/edit`,
  body: { id, [key]: price },
  patches: watchPatch(deskId, id, (row) => (row[key] === price ? row : { ...row, [key]: price })),
});
export const pauseAlert = (deskId: string, id: string): Post => ({ path: `desk/${deskId}/watches/pause`, body: { id }, patches: watchPatch(deskId, id, stated("paused")) });
/** Restart: the alert's own form saved again, which re-arms it. */
export const restartAlert = (deskId: string, id: string, form: AlertForm): Post => ({ ...editAlert(deskId, id, form), patches: watchPatch(deskId, id, stated("active")) });
export const removeAlert = (deskId: string, id: string): Post => ({ path: `desk/${deskId}/watches/remove`, body: { id }, patches: watchPatch(deskId, id, () => null) });
/** Mark as read: every fire of `ids`' alerts (every alert's when absent), or with `at_utc` that one alert's one fire. */
export const readAlerts = (deskId: string, ids?: string[], at_utc?: number): Post => ({
  path: `desk/${deskId}/watches/read`,
  body: { ...(ids ? { ids } : {}), ...(at_utc === undefined ? {} : { at_utc }) },
});
/** The Clone: a new active copy of each, beside a live source too. */
export const cloneAlerts = (deskId: string, ids: string[]): Post => ({ path: `desk/${deskId}/watches/clone`, body: { ids } });
export const clearAlertLog = (deskId: string): Post => ({ path: `desk/${deskId}/watches/clear_log`, body: {} });

/** `chart` is `desk/<id>/chart/<pane>`: the pane is the path's, never the body's. */
export const addIndicator = (chart: string, definition: string, params: unknown): Post => ({
  path: `${chart}/add_indicator`,
  body: { definition, params },
});

/**
 * `params` replaces the indicator's wholesale, its look under the reserved `style`. One post, one undo step. The window's
 * settings dialog adds what the agent's tool lacks: `preview` applies with no undo step, `was` the params its step returns to,
 * `expect` the params it believes the binding holds (else 409 `changed`), `client` its `/ws/live` connection (a preview's lease).
 */
export const updateIndicator = (chart: string, id: string, change: { params: unknown; preview?: true; was?: unknown; expect?: unknown; client?: string }): Post => ({
  path: `${chart}/update_indicator`,
  body: { id, ...change },
});

/** Who sees a drawing: its pane (No sync), the Desk's charts of its symbol (Sync in layout), every Desk (Sync globally). */
export type Sync = "pane" | "desk" | "global";
/**
 * The strip's Sync drawings button: on (Sync in layout, the Desk's charts of the symbol on every layout)
 * by default, off No sync. Its "globally" stays disabled: the kernel keeps drawings per Desk, so a global drawing would
 * show on this Desk alone; a kept `global` reads as in layout.
 */
export type SyncPick = { on: boolean };
export const SYNC_KEY = "taji.drawings.sync";
export const syncPick = (kept: unknown = setting<unknown>(SYNC_KEY, null)): SyncPick => ({ on: (kept as Partial<SyncPick> | null)?.on !== false });
export const NO_GLOBAL = "Taji keeps drawings per desk; a global drawing would show on this desk only";
/** Every new drawing's scope: the strip's pick. */
export const newSync = (): Sync => (syncPick().on ? "desk" : "pane");
const scopeOf = (chart: string, sync: Sync) => (sync === "pane" ? { kind: "pane", pane_id: Number(chart.split("/").at(-1)) } : { kind: sync });

export const removeIndicator = (chart: string, id: string): Post => ({
  path: `${chart}/remove_indicator`,
  body: { id },
  patches: [rowPatch(`${chart}/indicators`, id, () => null)],
});

export const addHorizontal = (chart: string, price: number, style: Style, label?: string): Post => ({
  path: `${chart}/add_annotation`,
  body: {
    primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price } } },
    style,
    scope: scopeOf(chart, newSync()),
    ...(label === undefined ? {} : { label }),
  },
});

/** A point a trendline or rectangle is pinned to: a bar's time (UTC seconds) and a price. */
export type TimePrice = { kind: "time_price"; time: number; price: number };

/** `ray` extends past `b`, on `b`'s side: right when it is the later click, else left. */
export const addTrendline = (chart: string, a: TimePrice, b: TimePrice, style: Style, ray = false): Post => ({
  path: `${chart}/add_annotation`,
  body: {
    primitive: { kind: "trendline", payload: { a, b, extend_left: ray && b.time < a.time, extend_right: ray && b.time >= a.time } },
    style,
    scope: scopeOf(chart, newSync()),
  },
});

/** A retracement from `a` (0) to `b` (1) at the usual levels, carried to the right edge. */
export const addFib = (chart: string, a: TimePrice, b: TimePrice, style: Style): Post => ({
  path: `${chart}/add_annotation`,
  body: {
    primitive: { kind: "fib_retracement", payload: { a, b, levels: FIB_LEVELS, extend_right: true } },
    style,
    scope: scopeOf(chart, newSync()),
  },
});

/** A note at `anchor`; its text is the label. */
export const addText = (chart: string, anchor: TimePrice, label: string, style: Style): Post => ({
  path: `${chart}/add_annotation`,
  body: { primitive: { kind: "text", payload: { anchor } }, style, scope: scopeOf(chart, newSync()), label },
});

/** The box's right edge. */
export type TimeOnly = { kind: "time_only"; time: number };
export type Side = "long" | "short";

/** A long or short position from `entry` to `end`; its side is fixed for life. */
export const addPosition = (chart: string, side: Side, entry: TimePrice, end: number, stop: number, target: number, style: Style): Post => ({
  path: `${chart}/add_annotation`,
  body: {
    primitive: { kind: "position", payload: { side, entry, end: { kind: "time_only", time: end }, stop, target } },
    style,
    // It drives the account's draft: the Desk's, whatever the strip's Sync pick.
    scope: { kind: "desk" },
  },
});

/**
 * A position staged on `account`'s draft as a limit at its entry with one
 * bracket pair at its target and stop, in the one post, so a refused pair
 * stages nothing; it replaces whatever was staged. `risk` sizes it through the
 * kernel's `risk_budget` (`$`) or `risk_pct` of the equity (`%`); none, or a
 * blank one, takes the kernel's default size.
 * Prices go as the kernel takes them, at the instrument's digits.
 */
export const stagePosition = (
  account: string,
  o: { id: string; symbol: string; side: Side; entry: number; stop: number; target: number },
  spot: number,
  digits: number,
  live: boolean,
  risk?: { unit: RiskUnit; text: string },
): Post => ({
  path: `trading/${account}/draft/stage`,
  body: {
    symbol: o.symbol,
    object: o.id,
    price: o.entry.toFixed(digits),
    spot: spot.toFixed(digits),
    side: o.side === "long" ? "buy" : "sell",
    order_type: "limit",
    live,
    pairs: [{ take: o.target.toFixed(digits), stop: o.stop.toFixed(digits) }],
    ...(risk?.text.trim() ? { [risk.unit === "$" ? "risk_budget" : "risk_pct"]: risk.text.trim() } : {}),
  },
});

export type RiskUnit = "$" | "%";

/** A staged position's drawing moved: its draft, read at `rev`, takes the new entry and pair. */
export const repricePosition = (account: string, rev: string, o: { entry: number; stop: number; target: number }, digits: number): Post => ({
  path: `trading/${account}/draft/edit`,
  body: { rev, price: o.entry.toFixed(digits), pairs: [{ take: o.target.toFixed(digits), stop: o.stop.toFixed(digits) }] },
});

/**
 * What a staged position's link does now, given its draft's and its drawing's levels as keys and the keys last `seen`:
 * a changed draft moves the drawing to it, else a changed drawing reprices the draft. Levels that agree do nothing, so
 * the other's echo cannot loop, and each side acts once per change of its own levels.
 */
export const linkStep = (seen: { draft: string | null; drawing: string | null }, draft: string, drawing: string): "move" | "reprice" | null =>
  draft === drawing ? null : seen.draft !== draft ? "move" : seen.drawing !== drawing ? "reprice" : null;

/** Every working order of ours on the account, on every symbol. */
export const cancelAll = (account: string): Post => ({ path: `trading/${account}/orders/cancel_all`, body: {} });

export const addRectangle = (chart: string, a: TimePrice, b: TimePrice, style: Style): Post => ({
  path: `${chart}/add_annotation`,
  body: { primitive: { kind: "rectangle", payload: { a, b } }, style, scope: scopeOf(chart, newSync()) },
});

/** Moves or reshapes a drawing; the anchors' kind is the drawing's own. */
export type Anchors =
  | { kind: "horizontal"; payload: { anchor: { kind: "price_only"; price: number } } }
  | { kind: "vertical"; payload: { anchor: { kind: "time_only"; time: number } } }
  | { kind: "trendline" | "rectangle" | "fib_retracement"; payload: { a: TimePrice; b: TimePrice } }
  | { kind: "text"; payload: { anchor: TimePrice } }
  | { kind: "drawing"; payload: { points: TimePrice[] } }
  | { kind: "position"; payload: { entry: TimePrice; end: TimeOnly; stop: number; target: number } };

/** What anchors leave out and a copy carries: a trendline's extends, a fib's levels and extend, a text's label, a position's side, a drawing's tool. */
export type Extra = {
  extend?: { left: boolean; right: boolean };
  levels?: number[];
  label?: string;
  side?: Side;
  tool?: DrawingTool;
  /** The copied drawing's scope, a pane-scoped one kept to the pane it lands on; absent is the strip's Sync pick. */
  scope?: Sync;
  /** Its drawing group, posted after the add (`regroup`): `add_annotation` takes none. */
  group?: string;
};

/** A new drawing on `anchors`, as the vertical tool, a clone or a paste makes one, with what `extra` carries. */
export const addDrawing = (chart: string, anchors: Anchors, style: Style, extra: Extra = {}): Post => ({
  path: `${chart}/add_annotation`,
  body: {
    primitive:
      anchors.kind === "trendline"
        ? { kind: "trendline", payload: { ...anchors.payload, extend_left: extra.extend?.left ?? false, extend_right: extra.extend?.right ?? false } }
        : anchors.kind === "fib_retracement"
          ? { kind: "fib_retracement", payload: { ...anchors.payload, levels: extra.levels ?? FIB_LEVELS, extend_right: extra.extend?.right ?? true } }
          : anchors.kind === "position"
            ? { kind: "position", payload: { side: extra.side ?? "long", ...anchors.payload } }
            : anchors.kind === "drawing"
              ? { kind: "drawing", payload: { tool: extra.tool, ...anchors.payload, ...(extra.tool && takesLevels(extra.tool) ? { levels: extra.levels ?? FIB_LEVELS } : {}) } }
              : anchors,
    style,
    scope: scopeOf(chart, extra.scope ?? (anchors.kind === "position" ? "desk" : newSync())),
    ...(extra.label === undefined ? {} : { label: extra.label }),
  },
});

export const setAnchors = (chart: string, id: string, anchors: Anchors): Post => ({ path: `${chart}/set_anchors`, body: { id, anchors } });

export const restyle = (chart: string, id: string, style: Style): Post => ({
  path: `${chart}/update_annotation`,
  body: { id, patch: { style } },
});

/** A text drawing's new content. */
export const relabel = (chart: string, id: string, label: string): Post => ({
  path: `${chart}/update_annotation`,
  body: { id, patch: { label: { set: label } } },
});

export const deleteObject = (chart: string, id: string): Post => ({ path: `${chart}/delete_object`, body: { id } });

/** The partial erase: the stroke removed, each run left of it (`runs`) a new stroke of its tool, style and scope. */
export const eraseRuns = (chart: string, id: string, runs: TimePrice[][], style: Style, extra: { tool: DrawingTool; scope?: Sync }): Post[] => [
  deleteObject(chart, id),
  ...runs.map((points) => addDrawing(chart, { kind: "drawing", payload: { points } }, style, extra)),
];

/** A drawing into the named group `group`, or out of its group with null. */
export const regroup = (chart: string, id: string, group: string | null): Post => ({
  path: `${chart}/update_annotation`,
  body: { id, patch: { group: group === null ? "clear" : { set: group } } },
  patches: [fieldPatch(`${chart}/objects/${id}`, "group", () => group)],
});

/** The Visual order: the drawing's paint order among the chart's, higher over lower. */
export const restack = (chart: string, id: string, z: number): Post => ({
  path: `${chart}/update_annotation`,
  body: { id, patch: { z_index: z } },
  patches: [fieldPatch(`${chart}/objects/${id}`, "z_index", () => z)],
});

/** `posts` one after another, each awaited; the first refusal stops the rest and is answered, else null. */
export async function inOrder(posts: Post[], send: (post: Post) => Promise<{ status: number; body: unknown }>): Promise<{ status: number; body: unknown } | null> {
  for (const post of posts) {
    const answer = await send(post);
    if (answer.status !== 200) return answer;
  }
  return null;
}

/** One session a pick offers: its wire word, the bottom bar's short word and the menus' name. */
export type SessionItem = { id: Session; word: string; name: string };

/** The sessions a stock takes, the order and words. */
export const SESSIONS: readonly SessionItem[] = [
  { id: "regular", word: "RTH", name: "Regular trading hours" },
  { id: "extended", word: "ETH", name: "Extended trading hours" },
  { id: "24h", word: "24H", name: "24 hours" },
];

/** A future's two, narrow to wide: its regular is RTH, its extended the whole Globex session (the "Electronic trading hours"); no 24h. */
export const FUTURE_SESSIONS: readonly SessionItem[] = [SESSIONS[0]!, { id: "extended", word: "ETH", name: "Electronic trading hours" }];

/** `ui/cursor`, the window's alone: `at` null off every plot, `price` null over a strip. */
export const setCursor = (desk: string, pane: number, at: { time: number; price: number | null } | null, selection: string[]): Post => ({
  path: "ui/cursor",
  body: { desk, pane, time: at?.time ?? null, price: at?.price ?? null, selection },
});

export const setTimeframe = (chart: string, timeframe: string): Post => ({
  path: `${chart}/set_timeframe`,
  body: { timeframe },
  patches: [fieldPatch(`${chart}/view`, "timeframe", () => timeframe)],
});

/** Pins the pane's bars to `provider`, null back to the hub's ranking (Auto); the kernel re-subscribes the pane. */
export const setProvider = (chart: string, provider: string | null): Post => {
  const at = chart.lastIndexOf("/");
  return { path: `${chart.slice(0, at)}/set_provider`, body: { pane_id: Number(chart.slice(at + 1)), provider }, patches: [fieldPatch(`${chart}/view`, "pin", () => provider)] };
};

/** The post clearing a pane's `pin` once its stream answers `not_linked` (the provider unlinked since), else null. */
export const unpinned = (chart: string, pin: string | null, code: string | null | undefined): Post | null => (pin !== null && code === "not_linked" ? setProvider(chart, null) : null);

/** UTC seconds; a start behind the loaded bars loads history first (202). */
export const setVisibleRange = (chart: string, from: number, to: number): Post => ({
  path: `${chart}/set_visible_range`,
  body: { from, to },
});
