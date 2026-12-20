import { expect, test } from "bun:test";
import { IMAGE_TYPES } from "../../src/agent/composer";
import { CLASSES } from "../../src/connections/model";
import { chainPath } from "@taji/plugin/test/data";
import { checkNow, CONNECTIONS, clipTick, DESK, FIXTURES, fixtureOf, layerScene, NOW, SCENES, type CheckInput } from "./scenes";
import { createHash } from "node:crypto";
import { day, dayPrints, footprintRows, priceAt, readsLink, readsPlan, spanOf, WALLS } from "./site";
import { climbed } from "./siteTrade";
import absorption from "./site/absorption.json";
import { tape } from "./site/absorption";

type Json = Record<string, unknown>;
const isObject = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * The keys of `mock` against the kernel's `wire`, at every depth the fixture
 * fills: an array's row against the fixture's row of its keys, else at its index, else its first.
 * A null or empty value says nothing; a map keyed by name (`link`'s `venues`, and
 * its `data`, where a provider switched off reads `{enabled: false}`; a coverage row's `fills` by product) may be, and
 * is held to the fixture only under the names the fixture has. A plugin row's `ui`, an installed window half's, and its
 * `sandbox`, a process plugin's, are held nowhere: the fixture's kernel composes the built-in plugins, none with either
 * (`ui`'s keys: `plugin.rs` `ui_row`).
 */
const KINDS = new WeakMap<unknown[], Map<string, unknown>>();
const MISMATCHES: string[] = [];

function sameShape(mock: unknown, wire: unknown, at: string) {
  if (Array.isArray(mock) && Array.isArray(wire)) {
    // A row of a kind the fixture holds (a watchlist's section among its symbols, a crypto row, a provider's class row) is
    // held to that kind's row: the same keys, class and provider, so a Yahoo option row is not held to Alpaca's depths; a plugin row's `ui` and `sandbox` are no part of its kind.
    const kind = (one: unknown) =>
      isObject(one) ? `${Object.keys(one).filter((key) => key !== "ui" && key !== "sandbox").sort().join()}:${String(one.class)}:${String(one.provider)}` : "";
    if (wire.length === 0) return;
    // Each kind's first row, indexed once: a scan per row was quadratic on a chain's or a series' thousands of rows.
    let first = KINDS.get(wire);
    if (!first) {
      first = new Map();
      for (const row of wire) if (!first.has(kind(row))) first.set(kind(row), row);
      KINDS.set(wire, first);
    }
    mock.forEach((one, i) => sameShape(one, first.get(kind(one)) ?? wire[i] ?? wire[0], `${at}[${i}]`));
    return;
  }
  if (!isObject(mock) || !isObject(wire) || Object.keys(wire).length === 0 || Object.keys(mock).length === 0) return;
  // A depth is `{since_utc}` or `{rolling_days}`, one row's against another's.
  if (/\.depth\.(1m|5m|30m|D)$/.test(at)) return;
  if (at.endsWith(".venues") || at.endsWith(":link.data") || at.endsWith(".fills")) {
    for (const name of Object.keys(wire)) sameShape(mock[name], wire[name], `${at}.${name}`);
    return;
  }
  const keys = Object.keys(mock).filter((key) => !((key === "ui" || key === "sandbox") && /:plugins\[\d+\]$/.test(at))).sort().join();
  const wireKeys = Object.keys(wire).sort().join();
  // Collected, then held once: an expect per node was most of this test's time.
  if (keys !== wireKeys) MISMATCHES.push(`${at}: ${keys} | the kernel's: ${wireKeys}`);
  for (const key of Object.keys(wire)) sameShape(mock[key], wire[key], `${at}.${key}`);
}

test("every node a scene adds or patches has the kernel's keys where it has a fixture", () => {
  for (const scene of SCENES) {
    for (const [path, node] of Object.entries(scene.tree)) {
      if (FIXTURES[path] === node) continue;
      const wire = fixtureOf(path);
      if (wire !== undefined) sameShape(node, wire, `${scene.id}:${path || "/"}`);
    }
  }
  expect(MISMATCHES).toEqual([]);
});

test("every connections scene answers every read the page makes", () => {
  const ids = ["connections", "connections-options", "connections-futures", "connections-ibkr", "connections-agent"];
  for (const id of ids) {
    const tree = SCENES.find((scene) => scene.id === id)?.tree;
    expect(tree).toBe(CONNECTIONS);
    for (const path of ["data/coverage", "link", "data/freshness", ...CLASSES.map((c) => `data/coverage/${c.id}`)]) {
      expect([id, path, fixtureOf(path) !== undefined || tree![path] !== undefined]).toEqual([id, path, true]);
    }
  }
});

const scene = (id: string) => SCENES.find((one) => one.id === id)!.tree as Record<string, any>;

test("the SPY chain scenes list each expiry at its days from NOW and price the chain at the chart's last close", () => {
  const today = Date.parse(new Date(NOW * 1000).toLocaleDateString("en-CA", { timeZone: "America/New_York" }));
  for (const id of ["o-legend-default", "phone-chain", "phone-chain-legs", "readme-panes"]) {
    const tree = scene(id);
    const { spot, expiries } = tree[chainPath("equity:SPY")].parts[0].rows;
    expect({ id, close: tree[`desk/${DESK}/chart/1/series`].rows.at(-1).c }).toEqual({ id, close: spot });
    for (const { expiry, dte } of expiries) expect({ id, expiry, dte }).toEqual({ id, expiry, dte: (Date.parse(expiry) - today) / 86_400_000 });
  }
});

test("the clip's position carries the P&L of its tick's price, at rest and on every tick", () => {
  const path = "trading/robinhood_live_00002/account";
  const [basis, net] = [576.8, 10];
  const held = (account: Record<string, any>) => account.positions[0];
  const owed = (price: number) => ({ mark: price.toFixed(2), unrealized: ((price - basis) * net).toFixed(2), pct: (((price - basis) / basis) * 100).toFixed(2), ticks: String(Math.round((price - basis) * 100)) });
  const pick = (position: Record<string, string>) => ({ mark: position.mark, unrealized: position.unrealized, pct: position.pct, ticks: position.ticks });
  for (const id of ["clip-desk", "clip-agent", "clip-phone"]) expect(pick(held(scene(id)[path]))).toEqual(owed(clipTick(0).price));
  for (let i = 1; i <= 20; i++) expect(pick(held(clipTick(i).account[path] as Record<string, any>))).toEqual(owed(clipTick(i).price));
});

test("the clip's phone is on the clip's desk", () => {
  expect(scene("clip-phone").desks).toEqual(scene("clip-desk").desks);
});

test("a dock profile's strikes leave the price to the pane's autoscale over the candles; a levels layer's prices stay in frame", () => {
  const prices = [{ name: "ts_utc", type: "int" }, { name: "price", type: "list<decimal>", unit: "price" }, { name: "flip", type: "decimal", unit: "price" }];
  const input: CheckInput = {
    plugin: {
      id: "p",
      version: "1.0.0",
      name: "P",
      layers: [
        { id: "p.profile", label: "Profile", product: "p.strikes", renderer: "taji.profile", slot: "dock", streams: true },
        { id: "p.walls", label: "Levels", product: "p.levels", renderer: "taji.levels", slot: "above", streams: true },
      ],
      products: [
        { product: "p.strikes", description: "", shape: "profile", columns: prices.slice(0, 2) },
        { product: "p.levels", description: "", shape: "values", columns: [prices[0]!, prices[2]!] },
      ],
    },
    item: "index:SPX",
    spots: [[NOW - 120, 6000], [NOW - 60, 6010]],
    rows: { "p.strikes": [{ ts_utc: NOW - 60, price: ["5750", "6300"] }], "p.levels": [{ ts_utc: NOW - 60, flip: "5750" }] },
    layers: ["p.profile", "p.walls"],
  };
  const view = (layer: string) => Object.entries(layerScene(input, layer)).find(([path]) => path.endsWith("/chart/1/view"))![1] as { ratio: number | null };
  expect(view("p.profile").ratio).toBeNull();
  expect(view("p.walls").ratio).toBeNumber();
});

test("a main layer's scene frames the fixture's bars alone, short of the last, and pads their prices by a tenth", () => {
  const input: CheckInput = {
    plugin: {
      id: "p",
      version: "1.0.0",
      name: "P",
      layers: [{ id: "p.foot", label: "Foot", product: "p.cells", renderer: "taji.footprint", slot: "main", streams: true }],
      products: [{ product: "p.cells", description: "", shape: "cells", columns: [{ name: "ts_utc", type: "int" }, { name: "price", type: "list<decimal>", unit: "price" }] }],
    },
    item: "future:ESZ26",
    spots: [[NOW, 5000], [NOW + 60, 5001], [NOW + 120, 5000.5]],
    rows: { "p.cells": [{ ts_utc: NOW, price: ["4999.5", "5001"] }] },
    layers: ["p.foot"],
  };
  const view = Object.entries(layerScene(input, "p.foot")).find(([path]) => path.endsWith("/chart/1/view"))![1] as { visible_range: { start_utc: number; end_utc: number }; price_range: { low: string; high: string } };
  const first = Math.floor(NOW / 60) * 60;
  expect(view.visible_range).toEqual({ start_utc: first - 30, end_utc: first + 120 - 1 });
  expect(Number(view.price_range.low)).toBeCloseTo(4999.35);
  expect(Number(view.price_range.high)).toBeCloseTo(5001.15);
});

/** A check input of one `cells` layer, its rows a book around 100 whose `step` (0.25) is a price-unit column. */
const cellsInput = (t: number): CheckInput => ({
  plugin: {
    id: "p",
    version: "1.0.0",
    name: "P",
    layers: [{ id: "p.heat", label: "Heat", product: "p.depth", renderer: "taji.heatmap", slot: "behind", streams: true }],
    products: [
      {
        product: "p.depth",
        description: "",
        shape: "cells",
        columns: [
          { name: "ts_utc", type: "int" },
          { name: "span_ms", type: "int" },
          { name: "step", type: "decimal", unit: "price" },
          { name: "price", type: "list<decimal>", unit: "price" },
          { name: "value", type: "list<float>" },
        ],
      },
    ],
  },
  item: "equity:TOY",
  spots: [[t, 100], [t + 60, 100.5], [t + 119, 101]],
  rows: { "p.depth": [{ ts_utc: t, span_ms: 1000, step: "0.25", price: ["99.75", "100.25"], value: [5, 7] }, { ts_utc: t + 130, span_ms: 1000, step: "0.25", price: ["100.75", "101.25"], value: [3, 4] }] },
  layers: ["p.heat"],
});

test("a check's page clock stands just past its newest spot or row, so the window's read to now holds every row", () => {
  expect(checkNow(cellsInput(NOW + 86_400))).toBe(NOW + 86_400 + 131);
  expect(checkNow(cellsInput(NOW - 86_400))).toBe(NOW - 86_400 + 131);
});

test("a cells layer's price axis fits its prices, not its step: a cell's height is no level", () => {
  const view = Object.entries(layerScene(cellsInput(NOW), "p.heat")).find(([path]) => path.endsWith("/chart/1/view"))![1] as { price_range: { low: string; high: string } };
  expect(Number(view.price_range.low)).toBeGreaterThan(99);
  expect(Number(view.price_range.high)).toBeLessThan(102);
});

test("the film's day: every print inside its bar's range, and the footprint the sum of the prints by bar, row and side", () => {
  const rows = day();
  const prints = dayPrints(rows);
  for (const one of prints) {
    const bar = rows.find((b) => b.t === one.ts_utc - (one.ts_utc % 300))!;
    expect([one.ts_ms, bar.l <= one.price && one.price <= bar.h]).toEqual([one.ts_ms, true]);
  }
  const cells = footprintRows(rows) as { buy: number[]; sell: number[] }[];
  const sum = (side: number) => prints.filter((one) => one.side === side).reduce((a, one) => a + one.size, 0);
  expect([cells.flatMap((c) => c.buy).reduce((a, b) => a + b, 0), cells.flatMap((c) => c.sell).reduce((a, b) => a + b, 0)]).toEqual([sum(1), sum(-1)]);
});

test("chapter 2's link, moved again, holds each brokerage once", () => {
  const sheet = SCENES.find((one) => one.id === "site-data-sheet")!.tree.link as Parameters<typeof readsLink>[0];
  const ids = readsLink(sheet, true, true).accounts.map((row) => row.id);
  expect(ids).toEqual([...new Set(ids)]);
});

test("chapter 2's plan is the link's: Flow needs Unusual Whales until it is linked, then every read is ready", () => {
  const sheet = SCENES.find((one) => one.id === "site-data-sheet")!.tree.link as Parameters<typeof readsLink>[0];
  const states = (uw: boolean) => readsPlan(readsLink(sheet, uw, false)).items.map((row) => row.state);
  expect(states(false)).toEqual(["ready", "ready", "ready", "no_data", "ready", "ready"]);
  expect(new Set(states(true))).toEqual(new Set(["ready"]));
});

test("chapter 6's staged bracket, placed from the window on TradeStation paper, works: the agent's, sent by you; the account's day reads a Today line", async () => {
  const page = globalThis as unknown as Record<string, unknown>;
  const stored = new Map<string, string>();
  [page.window, page.location] = [globalThis, new URL("http://mock/app/")];
  page.sessionStorage = { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, value: string) => void stored.set(key, value) };
  const { install } = await import("./kernel");
  const { SITE_TRADE } = await import("./scenes");
  const staged = SCENES.find((one) => one.id === "site-trade-alert")!;
  const uninstall = install({ ...staged, tree: structuredClone(staged.tree) });
  try {
    const account = "tradestation_2290";
    expect(SITE_TRADE.account).toBe(account);
    const read = (path: string) => fetch(`http://mock/read/${path}`).then((answer) => answer.json());
    const row = ((await read("link")) as { accounts: { id: string; brokerage: string; classes: string[]; live: boolean }[] }).accounts.find((one) => one.id === account)!;
    expect([row.brokerage, row.classes, row.live]).toEqual(["tradestation", ["future"], false]);
    const { day } = (await read(`trading/${account}/account`)) as { day: { since_utc: number; pnl: string } };
    const { curve } = (await read(`trading/${account}/analytics?from=${day.since_utc}`)) as { curve: { pnl: string }[] };
    expect([curve.length, Number(day.pnl) < Number(curve.at(-1)!.pnl)]).toEqual([3, true]);
    const ticket = (await read(`trading/${account}/ticket`)) as { rev: string; route: { alias: string }; actor: { chip: string } | null };
    expect([ticket.route.alias, ticket.actor?.chip]).toEqual(["TradeStation ····2290", "PROPOSAL · agent"]);
    const placed = await fetch(`http://mock/verb/trading/${account}/draft/place`, { method: "POST", body: JSON.stringify({ rev: ticket.rev, one_click: true }) });
    expect(placed.status).toBe(202);
    const orders = (await read(`trading/${account}/orders`)) as { rows: { state: string; intent: { source: unknown; kind: { Order: { exits: { take: string }[] } } } }[] };
    expect(orders.rows.map((one) => [one.state, one.intent.source, one.intent.kind.Order.exits[0]!.take])).toEqual([["Acked", { Agent: "taji-agent" }, "21444.00"]]);
    const plans = (await read(`trading/${account}/plans`)) as { symbol: string; legs: { label: string; price: string }[] }[];
    expect(plans.map((one) => [one.symbol, one.legs.map((leg) => `${leg.label} ${leg.price}`)])).toEqual([["future:NQZ26", ["TP1 21444.00", "SL1 21495.00"]]]);
    expect([await read(`trading/${account}/draft`), await read(`trading/${account}/ticket`)]).toEqual([null, { staged: false }]);
    const events = (await read("events")) as { rows: { kind: string; who: string; sent_by: string; account: { id: string } }[] };
    expect(events.rows.filter((one) => one.kind === "placed").map((one) => [one.who, one.sent_by, one.account.id])).toEqual([["agent", "you", account]]);
  } finally {
    uninstall();
  }
});

test("chapter 6's alert is NQ's price crossing up the call wall `taji-gex.levels` serves; its words name the absorption's side as its mark does, the sellers'", () => {
  const kept = SCENES.find((one) => one.id === "site-trade-kept")!;
  const [alert] = kept.tree[`desk/${DESK}/watches`] as { id: string; symbol: string; when: string; of: unknown; price: unknown; message: string }[];
  expect([alert!.id, alert!.symbol, alert!.when, alert!.of, alert!.price]).toEqual(["al1", "future:NQZ26", "crosses_up", "price", { product: { name: "taji-gex.levels", column: "call_wall", label: "Call wall" } }]);
  expect(alert!.message).toMatch(/^NQ crossed the call wall · sellers absorbed the buying at the wall · tested: \d+ of \d+$/);
});

test("absorption.json is taji-orderflow's reading of today's tape, one mark at the call wall, and chapter 6 serves its rows on its binding's words", () => {
  expect(absorption.tape, "stale: from ui/, bun run mock/app/site/absorption.ts").toBe(createHash("sha256").update(tape()).digest("hex"));
  expect(absorption.rows.map(({ price, side, threshold }) => [price, side, threshold])).toEqual([[WALLS.call_wall, -1, 700]]);
  for (const one of SCENES.filter((each) => each.id.startsWith("site-trade-"))) {
    const tree = one.tree as Record<string, any>;
    expect(tree["get/taji-orderflow.absorption"].rows, one.id).toEqual(absorption.rows);
    // The tape so far: no print, best bid and ask, depth row or mark past the scene's clock (a marks slice is served only once closed).
    for (const row of [...tree["get/taji-orderflow.prints"].rows, ...absorption.rows]) expect(row.ts_ms, one.id).toBeLessThanOrEqual(one.now! * 1000);
    for (const row of tree["get/taji-orderflow.bbo"].rows) expect(row.ts_utc, one.id).toBeLessThanOrEqual(one.now!);
    for (const row of tree["get/taji-orderflow.depth"].rows) {
      expect(row.ts_utc, one.id).toBeLessThanOrEqual(one.now!);
      expect(row.ts_ms, one.id).toBeLessThanOrEqual(one.now! * 1000);
    }
    const series = Object.entries(tree).filter(([path]) => path.endsWith("/series")).flatMap(([, v]) => (v?.indicators ?? []) as { meta: { definition: string; reads: unknown[] } }[]);
    expect(series.find((each) => each.meta.definition === "taji-orderflow.absorption")!.meta.reads[0], one.id).toEqual({
      product: "taji-orderflow.absorption",
      query: "symbols=future:NQZ26&min_volume=700&sd_minutes=10&sd_mult=2.0&window_s=5.0",
    });
  }
});

test("chapter 6's forming bar touches the call wall before the clock, and its four wall lifts trade where its path is", () => {
  const now = SCENES.find((one) => one.id === "site-trade-kept")!.now!;
  const rows = climbed();
  const bar = rows.at(-1)!;
  const lifts = dayPrints(rows, now).filter((one) => one.ts_utc >= bar.t && one.price === WALLS.call_wall && [190, 230, 260, 210].includes(one.size));
  expect(lifts.map((one) => one.size)).toEqual([190, 230, 260, 210]);
  for (const one of lifts) expect(Math.round(priceAt(bar, one.ts_ms / 1000 - bar.t, spanOf(bar, now)) * 4) / 4, String(one.ts_ms)).toBe(one.price);
  expect(lifts.at(-1)!.ts_ms).toBeLessThanOrEqual((bar.t + 150) * 1000);
});

test("chapter 1's question attaches five images of types the composer takes", () => {
  const frames = SCENES.find((one) => one.id === "site-desk-open")!.chats![DESK]!.frames;
  const prompt = frames.find((f) => f[0] === "prompt")![1] as { images: { mimeType: string }[] };
  expect(prompt.images).toHaveLength(5);
  for (const image of prompt.images) expect(IMAGE_TYPES).toContain(image.mimeType);
});

test("every scene's every approval states its stakes, and no word of them is a handle, a route or a snake_case id", () => {
  const machinery = /[a-z]+_[a-z]+|\w+\/\w+\/\w+/;
  const seen: string[] = [];
  for (const scene of SCENES) {
    const approvals = scene.tree.approvals as { id: string; stakes?: { verb: string; sentence: string; details: { label: string; value: string }[] } }[] | undefined;
    for (const one of approvals ?? []) {
      const at = `${scene.id}: ${one.id}`;
      seen.push(at);
      expect(one.stakes?.verb, at).toBeTruthy();
      expect(one.stakes?.sentence, at).toBeTruthy();
      for (const text of [one.stakes!.verb, one.stakes!.sentence, ...one.stakes!.details.flatMap((row) => [row.label, row.value])]) expect(text, at).not.toMatch(machinery);
    }
  }
  expect(seen.length).toBeGreaterThan(10);
});

test("every scene has its own id: the dumps, reach and the pickers key a scene by it", () => {
  const ids = SCENES.map((scene) => scene.id);
  expect(ids.filter((id, k) => ids.indexOf(id) !== k)).toEqual([]);
});
