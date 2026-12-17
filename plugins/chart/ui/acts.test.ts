import { expect, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import { setSymbol, setView } from "@taji/plugin";
import { closePosition, reversePosition, queryClient, send, stageOrder, type Post } from "@taji/plugin/window";
import * as acts from "./acts";
import { offersOf, sameStudy } from "./AlertDialog";
import { formOf, pendingLevels } from "./alerts";
import type { Watch } from "@taji/kit/chart/alerts";

const DESK = "01994f5c-8f00-7000-8000-00000000cafe";
const CHART = `desk/${DESK}/chart/1`;
const ID = "01994f5c-8f00-7000-8000-0000000e0001";
const STYLE: acts.Style = { color: "#538ae6", opacity: 1, width: "medium", line_style: "dashed" };

/** What a post puts on the wire: its patches are the window's alone. */
const wire = ({ path, body }: Post): Post => ({ path, body });

test("an alert's session is sent on a level and carried by an edit, never on a drawing", () => {
  const watch = {
    id: ID,
    symbol: "equity:SPY",
    when: "crosses",
    price: 100,
    upper: null,
    trigger: "every",
    expires_utc: null,
    message: "SPY Crossing 100.00",
    name: null,
    notify: { toast: true, sound: true, sound_secs: 0, schedule: "24/7" },
    session: "extended",
  } as unknown as Watch;
  const form = formOf(watch);
  expect(form.session).toBe("extended");
  expect(acts.editAlert(DESK, ID, form).body).toMatchObject({ session: "extended" });
  expect(acts.addAlert(DESK, { ...form, session: "regular" }).body).toMatchObject({ session: "regular" });
  expect(acts.addAlert(DESK, { ...form, session: "24h" }).body).toMatchObject({ session: "24h" });
  const drawn = acts.addAlert(DESK, { ...form, drawing: ID }).body as Record<string, unknown>;
  expect(drawn.drawing).toBe(ID);
  expect("session" in drawn).toBe(false);
});

test("the alert dialog offers a binding's plots under its definition as bound and matches a stored alert's pinned one; a dataset column is refused by its name", () => {
  const meta = { name: "RSI TS", definition: "rsi_ts@1", legend: [{ text: "14", key: "length" }], levels: [], fills: [], show: { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true } };
  const [custom, column] = offersOf(
    [
      { id: "c", definition: { id: "rsi_ts@1", source: "RSI TS", params: { length: 14 } }, series: ["rsi"] },
      { id: "s", definition: { id: "series:series:breadth", source: "series:breadth", params: { dataset: "series:breadth", column: "adv" } }, series: ["adv"] },
    ],
    [{ id: "c", name: "rsi", meta, plot: { title: "RSI", color: "", offset: 0, width: 1, visible: true }, v: [] }],
  );
  expect(custom).toEqual({ id: "c", plot: { name: "rsi_ts@1", params: { length: 14 }, plot: "rsi", title: "RSI TS (14)" }, plots: [{ name: "rsi", label: "RSI" }], refused: null });
  expect([column!.plot.title, column!.refused]).toEqual(["breadth", "An alert takes an indicator; breadth is a data series"]);
  // A stored alert names the version pinned at add: editing it still finds its offer, and only at its params.
  expect(sameStudy({ name: "rsi_ts@1", params: { length: 14 }, plot: "rsi" }, custom!)).toBe(true);
  expect(sameStudy({ name: "rsi_ts", params: { length: 14 }, plot: "rsi" }, custom!)).toBe(true);
  expect(sameStudy({ name: "rsi_ts@1", params: { length: 21 }, plot: "rsi" }, custom!)).toBe(false);
  expect(sameStudy({ name: "rsi@1", params: { length: 14 }, plot: "rsi" }, custom!)).toBe(false);
});

test("an alert on a Desk custom bound at its version keeps the version, so a plugin script of its name never takes it", () => {
  const [custom] = offersOf([{ id: "c", definition: { id: "foo@2", source: "Foo", params: {} }, series: ["v"] }]);
  expect(custom!.plot.name).toBe("foo@2");
  expect(sameStudy({ name: "foo@2", params: {}, plot: "v" }, custom!)).toBe(true);
});

test("the cursor posts to ui/cursor, time and price null off the plot", () => {
  expect(acts.setCursor(DESK, 1, { time: 1_790_000_000, price: 184.8 }, [ID])).toEqual({
    path: "ui/cursor",
    body: { desk: DESK, pane: 1, time: 1_790_000_000, price: 184.8, selection: [ID] },
  });
  expect(acts.setCursor(DESK, 2, null, []).body).toEqual({ desk: DESK, pane: 2, time: null, price: null, selection: [] });
});

test("a chart order stages a draft, replacing a working order when it names one", () => {
  const ACCT = "alpaca_paper_1";
  const o = { symbol: "AAPL", price: "183.50", spot: "185.22", side: "buy" as const, order_type: "limit" as const, live: false };
  expect(stageOrder(ACCT, o)).toEqual({ path: `trading/${ACCT}/draft/stage`, body: o });
  const pairs = [{ take: "185.00", stop: "182.80" }];
  expect(stageOrder(ACCT, { ...o, replaces: ID, qty: "50", pairs }).body).toEqual({ ...o, replaces: ID, qty: "50", pairs });
});

test("a crypto pair's close and reverse escape its slash: the kernel takes `positions/<symbol>` as one segment", () => {
  expect(closePosition("alpaca_paper_1", "BTC/USD", false, "1").path).toBe("trading/alpaca_paper_1/positions/BTC%2FUSD/close");
  expect(reversePosition("alpaca_paper_1", "BTC/USD", false, "1").path).toBe("trading/alpaca_paper_1/positions/BTC%2FUSD/reverse");
});

test("a Risk field stages its dollars as risk_budget and its percent as risk_pct, which the kernel turns into dollars", () => {
  const o = { id: ID, symbol: "AAPL", side: "long" as const, entry: 100.4, stop: 98.9, target: 103 };
  const risk = (unit: acts.RiskUnit, text: string) => acts.stagePosition("acct", o, 100.4, 2, false, { unit, text }).body as Record<string, unknown>;
  expect(risk("%", "0.1")).toMatchObject({ risk_pct: "0.1" });
  expect(risk("$", " 225 ")).toMatchObject({ risk_budget: "225" });
  expect(risk("%", "0.1")).not.toHaveProperty("risk_budget");
  expect(risk("$", "")).not.toHaveProperty("risk_budget");
  expect(risk("%", " ")).not.toHaveProperty("risk_pct");
});

test("a ray extends past its second click, on that click's side", () => {
  const a: acts.TimePrice = { kind: "time_price", time: 1_790_000_000, price: 182.1 };
  const b: acts.TimePrice = { kind: "time_price", time: 1_790_003_000, price: 184.4 };
  const flags = (post: Post) => (post.body as { primitive: { payload: { extend_left: boolean; extend_right: boolean } } }).primitive.payload;
  expect(flags(acts.addTrendline(CHART, a, b, STYLE, true))).toMatchObject({ extend_left: false, extend_right: true });
  expect(flags(acts.addTrendline(CHART, b, a, STYLE, true))).toMatchObject({ extend_left: true, extend_right: false });
});

// The agent's `set_provider` is not yet a tool: the chip calls its route.
test("the chip's switch pins and clears the pane's provider on chart/set_provider", () => {
  expect(wire(acts.setProvider(CHART, "databento"))).toEqual({ path: `desk/${DESK}/chart/set_provider`, body: { pane_id: 1, provider: "databento" } });
  expect(wire(acts.setProvider(`desk/${DESK}/chart/3`, null))).toEqual({ path: `desk/${DESK}/chart/set_provider`, body: { pane_id: 3, provider: null } });
});

test("a schedule's zone is named by its offset, in the display timezone", () => {
  const october = Date.UTC(2026, 9, 14, 12);
  expect(acts.zoneWord("America/New_York", october)).toBe("UTC-4");
  expect(acts.zoneWord("Europe/London", october)).toBe("UTC+1");
  expect(acts.zoneWord("Asia/Kolkata", october)).toBe("UTC+5:30");
  expect(acts.zoneWord("UTC", october)).toBe("UTC");
});

test("a new drawing posts the strip's Sync pick as its scope; a kept global reads as in layout; a position is the desk's; a copy keeps its own", async () => {
  const { keep } = await import("@taji/plugin");
  const real = globalThis.fetch;
  globalThis.fetch = (async () => Response.json({})) as unknown as typeof fetch;
  const line = { kind: "time_price" as const, time: 1_790_000_000, price: 180 };
  const scopeOf = (post: Post) => (post.body as { scope: unknown }).scope;
  const scope = () => scopeOf(acts.addTrendline(CHART, line, { ...line, price: 190 }, STYLE));
  const position = () => scopeOf(acts.addPosition(CHART, "long", line, 1_790_006_000, 179, 182, STYLE));
  const pasted = () => scopeOf(acts.addDrawing(CHART, { kind: "position", payload: { entry: line, end: { kind: "time_only", time: 1_790_006_000 }, stop: 179, target: 182 } }, STYLE, { side: "long" }));
  try {
    expect(scope()).toEqual({ kind: "desk" });
    keep(acts.SYNC_KEY, { on: true, global: true });
    expect(scope()).toEqual({ kind: "desk" });
    keep(acts.SYNC_KEY, { on: false });
    expect(scope()).toEqual({ kind: "pane", pane_id: 1 });
    expect(scopeOf(acts.addText(CHART, line, "x", STYLE))).toEqual({ kind: "pane", pane_id: 1 });
    expect(position()).toEqual({ kind: "desk" });
    expect(pasted()).toEqual({ kind: "desk" });
    expect(scopeOf(acts.addDrawing(CHART, { kind: "text", payload: { anchor: line } }, STYLE, { label: "x", scope: "global" }))).toEqual({ kind: "global" });
  } finally {
    keep(acts.SYNC_KEY, null);
    globalThis.fetch = real;
  }
});

test("Visual order's posts go one after another and stop at the first refusal", async () => {
  const sent: string[] = [];
  let open = 0;
  const posts = ["a", "b", "c"].map((id, z) => acts.restack(CHART, id, z));
  const refused = await acts.inOrder(posts, async (post) => {
    const id = (post.body as { id: string }).id;
    expect(open).toBe(0);
    open++;
    await Promise.resolve();
    open--;
    sent.push(id);
    return id === "b" ? { status: 422, body: { error: "locked" } } : { status: 200, body: {} };
  });
  expect(sent).toEqual(["a", "b"]);
  expect(refused).toEqual({ status: 422, body: { error: "locked" } });
  expect(await acts.inOrder(posts.slice(0, 1), async () => ({ status: 200, body: {} }))).toBeNull();
});

test("a partial erase removes the stroke and redraws each run left with its tool, style and scope, whatever the strip's Sync pick", async () => {
  const { keep } = await import("@taji/plugin");
  const real = globalThis.fetch;
  globalThis.fetch = (async () => Response.json({})) as unknown as typeof fetch;
  const at = (time: number) => ({ kind: "time_price" as const, time, price: 180 });
  const runs = [[at(1), at(2)], [at(4)]];
  try {
    keep(acts.SYNC_KEY, { on: true });
    const posts = acts.eraseRuns(CHART, ID, runs, STYLE, { tool: "brush", scope: "pane" });
    expect(posts[0]).toEqual(acts.deleteObject(CHART, ID));
    expect(posts.slice(1).map((post) => post.body)).toEqual(
      runs.map((points) => ({ primitive: { kind: "drawing", payload: { tool: "brush", points } }, style: STYLE, scope: { kind: "pane", pane_id: 1 } })),
    );
    keep(acts.SYNC_KEY, { on: false });
    expect((acts.eraseRuns(CHART, ID, runs, STYLE, { tool: "highlighter", scope: "desk" })[1]!.body as { scope: unknown }).scope).toEqual({ kind: "desk" });
  } finally {
    keep(acts.SYNC_KEY, null);
    globalThis.fetch = real;
  }
});

test("the Create alert dialog's pending lines: a condition one, a channel two, a plot any number; a move, bound kind, drawing or non-positive price none", () => {
  const plain = { when: "crosses" as const, price: "1,778.10", upper: "0.00" };
  expect(pendingLevels(plain, false)).toEqual([{ key: "price", price: 1778.1 }]);
  expect(pendingLevels({ ...plain, when: "entering_channel", upper: "790" }, false)).toEqual([
    { key: "upper", price: 790 },
    { key: "price", price: 1778.1 },
  ]);
  expect(pendingLevels({ ...plain, when: "entering_channel", upper: "790", kinds: { upper: "price" } }, false)).toEqual([{ key: "price", price: 1778.1 }]);
  expect(pendingLevels({ ...plain, when: "moving_up" }, false)).toEqual([]);
  const rsi = { ...plain, of: { indicator: { name: "rsi", params: {}, plot: "rsi" } } };
  expect(pendingLevels({ ...rsi, price: "70" }, false)).toEqual([{ key: "price", price: 70 }]);
  expect(pendingLevels({ ...rsi, price: "-0.5" }, false)).toEqual([{ key: "price", price: -0.5 }]);
  for (const price of ["", " ", "abc"]) expect(pendingLevels({ ...rsi, price }, false)).toEqual([]);
  expect(pendingLevels({ ...plain, kinds: { price: "price" } }, false)).toEqual([]);
  expect(pendingLevels(plain, true)).toEqual([]);
  for (const price of ["", "0", "-5", "abc"]) expect(pendingLevels({ ...plain, price }, false)).toEqual([]);
});

/** Each of `post`'s sends over `node` at `key`, the kernel's answer held: what the cache holds before a 200, after it, before a 409 and after it. */
async function sentOver(key: string, node: unknown, post: () => Post): Promise<unknown[]> {
  const real = globalThis.fetch;
  const answers: ((status: number) => void)[] = [];
  globalThis.fetch = (() => new Promise<Response>((done) => answers.push((status) => done(Response.json(status === 200 ? {} : { error: "refused" }, { status }))))) as unknown as typeof fetch;
  const held = () => queryClient.getQueryData(["read", key]);
  const seen: unknown[] = [];
  try {
    for (const status of [200, 409]) {
      queryClient.setQueryData(["read", key], node);
      const sent = send(post());
      seen.push(held());
      await until(() => answers.length > 0);
      answers.pop()!(status);
      await sent;
      seen.push(held());
    }
  } finally {
    globalThis.fetch = real;
    queryClient.clear();
  }
  return seen;
}

test("a view act shows on the pane before the kernel answers; a 200 keeps it and a refusal restores the field", async () => {
  const VIEW = `${CHART}/view`;
  const view = { symbol: "equity:SPY", timeframe: "5m", instrument: { class: "equity" }, settings: { countdown: true, grid_v: false }, pin: null };
  const field = (seen: unknown[], key: string) => seen.map((one) => (one as Record<string, unknown>)[key]);
  // The instrument is the kernel's to resolve: the old one stays until its frame.
  const symbol = await sentOver(VIEW, view, () => setSymbol(CHART, "equity:AAPL"));
  expect(field(symbol, "symbol")).toEqual(["equity:AAPL", "equity:AAPL", "equity:AAPL", "equity:SPY"]);
  expect(field(symbol, "instrument")).toEqual(Array(4).fill(view.instrument));
  expect(field(await sentOver(VIEW, view, () => acts.setTimeframe(CHART, "1h")), "timeframe")).toEqual(["1h", "1h", "1h", "5m"]);
  expect(field(await sentOver(VIEW, view, () => acts.setProvider(CHART, "databento")), "pin")).toEqual(["databento", "databento", "databento", null]);
  const set = await sentOver(VIEW, view, () => setView(CHART, { style: "line", settings: { countdown: false } }));
  expect(field(set, "style")).toEqual(["line", "line", "line", undefined]);
  // Settings merge one level: a key the act leaves out keeps its value.
  expect(field(set, "settings")).toEqual([...Array(3).fill({ countdown: false, grid_v: false }), view.settings]);
  // Unread, or already so: the node is left as it is.
  expect(setSymbol(CHART, "equity:SPY").patches![0]!.apply(view)).toBe(view);
  expect(setView(CHART, { settings: { countdown: true } }).patches![0]!.apply(view)).toBe(view);
  expect(acts.setTimeframe(CHART, "1h").patches![0]!.apply(undefined)).toBeUndefined();
});

test("an indicator's remove leaves the chart's list before the kernel answers, and a refusal puts it back", async () => {
  const bound = [{ id: "a" }, { id: "b" }];
  const ids = (seen: unknown[]) => seen.map((one) => (one as { id: string }[]).map((row) => row.id).join());
  expect(ids(await sentOver(`${CHART}/indicators`, bound, () => acts.removeIndicator(CHART, "a")))).toEqual(["b", "b", "b", "a,b"]);
  expect(acts.removeIndicator(CHART, "z").patches![0]!.apply(bound)).toBe(bound);
});

test("an alert line dragged keeps its new price before the kernel answers; a stop, restart or remove shows at once; a refusal restores the list", async () => {
  const WATCHES = `desk/${DESK}/watches`;
  const watch = { id: ID, symbol: "SPY", when: "crosses", price: 100, upper: null, state: "active", trigger: "every", expires_utc: null, message: "", name: "", notify: acts.NOTIFY };
  const watches = [watch, { ...watch, id: "other" }];
  const mine = (seen: unknown[], pick: (row: Record<string, unknown>) => unknown) => seen.map((one) => (one as Record<string, unknown>[]).filter((row) => row.id === ID).map(pick)[0]);
  expect(mine(await sentOver(WATCHES, watches, () => acts.moveAlert(DESK, ID, "price", 780)), (row) => row.price)).toEqual([780, 780, 780, 100]);
  expect(mine(await sentOver(WATCHES, watches, () => acts.pauseAlert(DESK, ID)), (row) => row.state)).toEqual(["paused", "paused", "paused", "active"]);
  const paused = [{ ...watch, state: "paused" }];
  const form = formOf(paused[0] as unknown as Watch);
  expect(mine(await sentOver(WATCHES, paused, () => acts.restartAlert(DESK, ID, form)), (row) => row.state)).toEqual(["active", "active", "active", "paused"]);
  expect(mine(await sentOver(WATCHES, watches, () => acts.removeAlert(DESK, ID)), (row) => row.id)).toEqual([undefined, undefined, undefined, ID]);
});

test("a drawing's group and paint order show in its body before the kernel answers, and a refusal restores them", async () => {
  const OBJECT = `${CHART}/objects/${ID}`;
  const body = { primitive: { kind: "horizontal" }, group: null, z_index: 0 };
  const field = (seen: unknown[], key: string) => seen.map((one) => (one as Record<string, unknown>)[key]);
  expect(field(await sentOver(OBJECT, body, () => acts.regroup(CHART, ID, "Group 1")), "group")).toEqual(["Group 1", "Group 1", "Group 1", null]);
  expect(field(await sentOver(OBJECT, body, () => acts.restack(CHART, ID, 3)), "z_index")).toEqual([3, 3, 3, 0]);
  expect(acts.regroup(CHART, ID, null).patches![0]!.apply(body)).toBe(body);
});

test("a staged position's link follows whichever side moved, and the other's echo does nothing", () => {
  const was = "600.00|620.00|590.00";
  const moved = "580.00|640.00|570.00";
  const seen = { draft: was, drawing: was };
  // An agent's set_anchors moved the drawing: the draft takes its levels.
  expect(acts.linkStep(seen, was, moved)).toBe("reprice");
  expect(acts.linkStep({ draft: was, drawing: moved }, moved, moved)).toBeNull();
  // The ticket moved the draft: the drawing takes its levels.
  expect(acts.linkStep(seen, moved, was)).toBe("move");
  expect(acts.linkStep({ draft: moved, drawing: was }, moved, moved)).toBeNull();
  // Both at once, or a first sight that disagrees: the draft wins, as Place sends it.
  expect(acts.linkStep(seen, moved, "570.00|650.00|560.00")).toBe("move");
  expect(acts.linkStep({ draft: null, drawing: null }, was, moved)).toBe("move");
  // A refused reprice leaves them apart: nothing posts again until one moves.
  expect(acts.linkStep({ draft: was, drawing: moved }, was, moved)).toBeNull();
});
