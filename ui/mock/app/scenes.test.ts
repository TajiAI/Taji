import { expect, test } from "bun:test";
import { CLASSES } from "../../src/connections/model";
import { chainPath } from "@taji/plugin/test/data";
import { checkNow, CONNECTIONS, clipTick, DESK, FIXTURES, fixtureOf, layerScene, NOW, SCENES, type CheckInput } from "./scenes";

type Json = Record<string, unknown>;
const isObject = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);

/**
 * The keys of `mock` against the kernel's `wire`, at every depth the fixture
 * fills: an array's row against the fixture's row of its keys, else at its index, else its first.
 * A null or empty value says nothing; a map keyed by name (`link`'s `venues`, and
 * its `data`, where a provider switched off reads `{enabled: false}`; a coverage row's `fills` by product) may be, and
 * is held to the fixture only under the names the fixture has. A plugin row's `ui`, an installed window half's, is held
 * nowhere: the fixture's kernel composes the built-in plugins, none with one (its keys: `plugin.rs` `ui_row`).
 */
const KINDS = new WeakMap<unknown[], Map<string, unknown>>();
const MISMATCHES: string[] = [];

function sameShape(mock: unknown, wire: unknown, at: string) {
  if (Array.isArray(mock) && Array.isArray(wire)) {
    // A row of a kind the fixture holds (a watchlist's section among its symbols, a crypto row, a provider's class row) is
    // held to that kind's row: the same keys, class and provider, so a Yahoo option row is not held to Alpaca's depths; a plugin row's `ui` is no part of its kind.
    const kind = (one: unknown) => (isObject(one) ? `${Object.keys(one).filter((key) => key !== "ui").sort().join()}:${String(one.class)}:${String(one.provider)}` : "");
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
  const keys = Object.keys(mock).filter((key) => !(key === "ui" && /:plugins\[\d+\]$/.test(at))).sort().join();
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
        { id: "p.profile", label: "Profile", product: "p.strikes", renderer: "taji.profile", slot: "dock" },
        { id: "p.walls", label: "Levels", product: "p.levels", renderer: "taji.levels", slot: "above" },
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
      layers: [{ id: "p.foot", label: "Foot", product: "p.cells", renderer: "taji.footprint", slot: "main" }],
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
    layers: [{ id: "p.heat", label: "Heat", product: "p.depth", renderer: "taji.heatmap", slot: "behind" }],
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
