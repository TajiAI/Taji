import { expect, test } from "bun:test";
import { favourites, listed, MINE, PROFILE, readied, starred, stepped, type CatalogRow } from "./Catalog";

const row = (name: string, title: string, category: string, about = ""): CatalogRow => ({
  id: name,
  kind: category === "Plugins" ? "layer" : "indicator",
  title,
  about,
  origin: category === MINE ? "yours" : "taji",
  schema: null,
  indicator: { name, short: title, category, defaults: {} },
});
const ROWS = [
  row("RSI", "Relative strength index", "Momentum", "Wilder's oscillator"),
  row("MACD", "Moving average convergence divergence", "Momentum"),
  row("SMA", "Moving average simple", "Trend", "Mean of the window"),
  row("EMA", "Exponential moving average", "Trend"),
];
/** The Desk's customs, as `desk/<id>/catalog` lists them after the built-ins. */
const CUSTOMS = [row("rsi_ts", "rsi_ts", MINE), row("breadth", "breadth", MINE, "Advancers less decliners")];
const names = (groups: ReturnType<typeof listed>) => groups.map((group) => [group.name, group.rows.map((one) => one.indicator.name)]);

test("Technicals lists the catalog A–Z by title under Script name, Profiles the volume profile", () => {
  expect(names(listed(ROWS, "", "technicals", "indicators", []))).toEqual([["Script name", ["EMA", "MACD", "SMA", "RSI"]]]);
  expect(listed(ROWS, "", "technicals", "profiles", [])[0]!.rows).toEqual([PROFILE]);
});

test("a search matches a title, name or description, whatever the section", () => {
  expect(names(listed(ROWS, "strength", "favorites", "indicators", []))).toEqual([["Momentum", ["RSI"]]]);
  expect(names(listed(ROWS, "rs", "technicals", "profiles", []))).toEqual([["Momentum", ["RSI"]]]);
  expect(names(listed(ROWS, "window", "technicals", "indicators", []))).toEqual([["Trend", ["SMA"]]]);
  expect(listed(ROWS, "nothing", "technicals", "indicators", [])).toEqual([]);
});

test("a star puts a script in Favorites, and a second takes it out", () => {
  const stars = starred(starred([], "SMA"), "Volume Profile");
  expect(names(listed(ROWS, "", "favorites", "indicators", stars))).toEqual([["Script name", ["SMA", "Volume Profile"]]]);
  expect(listed(ROWS, "", "favorites", "indicators", starred(starred(stars, "SMA"), "Volume Profile"))).toEqual([]);
});

test("the arrows move through the list and wrap; from none, Down is the first and Up the last", () => {
  expect([stepped(-1, 1, 4), stepped(-1, -1, 4), stepped(0, 1, 4), stepped(3, 1, 4), stepped(0, -1, 4)]).toEqual([0, 3, 1, 0, 3]);
});

test("Favorite indicators lists the starred scripts A–Z by title, the volume profile among them", () => {
  const rows = [...ROWS, row("blackcat", "[blackcat] L1 Trend", "Trend"), row("Aroon", "Aroon", "Momentum")];
  const stars = ["RSI", "Aroon", "blackcat", "Volume Profile", "EMA"];
  expect(favourites(rows, stars).map((one) => one.title)).toEqual(["[blackcat] L1 Trend", "Aroon", "Exponential moving average", "Relative strength index", "Volume Profile"]);
  expect(favourites(rows, [])).toEqual([]);
});

test("My scripts lists the Desk's customs A–Z, which Technicals leaves out; a search and a star reach them too", () => {
  const rows = [...ROWS, ...CUSTOMS];
  expect(names(listed(rows, "", "mine", "indicators", []))).toEqual([["Script name", ["breadth", "rsi_ts"]]]);
  expect(names(listed(rows, "", "technicals", "indicators", []))).toEqual([["Script name", ["EMA", "MACD", "SMA", "RSI"]]]);
  expect(listed(ROWS, "", "mine", "indicators", [])).toEqual([]);
  expect(names(listed(rows, "decliners", "technicals", "indicators", []))).toEqual([[MINE, ["breadth"]]]);
  expect(favourites(rows, ["rsi_ts"]).map((one) => one.indicator.name)).toEqual(["rsi_ts"]);
});

test("plugin rows by readiness: ready then a link's under Plugins, A–Z within each, the ones not for the class last, the rest as they were", () => {
  const LAYERS = [row("p.liq", "Liquidity", "Plugins"), row("p.prints", "Prints", "Plugins"), row("p.gex", "GEX levels", "Plugins"), row("p.book", "Book", "Plugins")];
  const state = { "p.liq": "link", "p.prints": "ready", "p.gex": "none", "p.book": "link" } as const;
  const stateOf = (one: CatalogRow) => state[one.id as keyof typeof state] ?? null;
  const ready = (query: string) => names(readied(listed([...ROWS, ...LAYERS], query, "technicals", "indicators", []), stateOf, "Not for options"));
  expect(ready("")).toEqual([
    ["Script name", ["EMA", "MACD", "SMA", "RSI"]],
    ["Plugins", ["p.prints", "p.book", "p.liq"]],
    ["Not for options", ["p.gex"]],
  ]);
  // A search's Plugins category moves to the end too.
  expect(ready("i")).toEqual([
    ["Momentum", ["MACD", "RSI"]],
    ["Trend", ["EMA", "SMA"]],
    ["Volume", ["Volume Profile"]],
    ["Plugins", ["p.prints", "p.liq"]],
  ]);
  // Rows the kernel judges none of (it serves no readiness) stay where they were.
  expect(readied(listed(LAYERS, "", "technicals", "indicators", []), () => null, "Not for options")).toEqual(listed(LAYERS, "", "technicals", "indicators", []));
});
