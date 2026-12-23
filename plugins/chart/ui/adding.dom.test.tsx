// An indicator's add from each surface: said at the press, posted once however often it is pressed, then said as added or refused.
import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import type { CatalogRow } from "./Catalog";

registerDom();
const { act, createElement: h } = await import("react");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { bindShell, loadSettings } = await import("@taji/plugin/test");
const { sayNote, useUndoNote } = await import("@taji/plugin/window");
// As `Shell` binds it.
bindShell({ say: sayNote });
const { default: Catalog } = await import("./Catalog");
const { default: IndicatorMenus } = await import("./IndicatorMenus");
const { pickAt, startPick } = await import("./pick");

const CHART = "desk/d/chart/1";
const row = (id: string, title: string): CatalogRow => ({ id, kind: "indicator", title, about: "", origin: "taji", schema: null, indicator: { name: id, short: title, category: "Trend", defaults: {} } });
const SMA = row("sma@1", "Moving Average");

/** Each add posted, unanswered until the test answers it. */
const posts: { path: string; answer: (status: number, body: object) => void }[] = [];
const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url === "/read/ui/settings") return Response.json({ "taji.indicators.favorites": ["sma@1"] });
    if (!url.endsWith("/add_indicator")) return new Response("{}", { status: 404 });
    return new Promise<Response>((done) => posts.push({ path: url, answer: (status, body) => done(Response.json(body, { status })) }));
  }) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});
afterEach(() => void (posts.length = 0));

const Note = () => {
  const note = useUndoNote();
  return h("output", null, note?.text);
};
const note = () => document.querySelector("output")!.textContent;

function mounted(surface: ReturnType<typeof h>) {
  const client = new QueryClient();
  client.setQueryData(["read", "desk/d/catalog?kind=indicator,layer"], { rows: [SMA] });
  client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:AAPL" });
  client.setQueryData(["read", `${CHART}/indicators`], []);
  client.setQueryData(["read", "link"], {});
  client.setQueryData(["read", "link/forms"], { forms: [] });
  return mountIn(h(QueryClientProvider, { client }, h(Note), surface));
}
const answer = async (status: number, body: object) => {
  await act(async () => posts.at(-1)!.answer(status, body));
  await until(() => !note()!.startsWith("Adding"));
};

test("a catalog row says Adding… at the press, posts once however often it is pressed, then says Added; a refusal says the kernel's words", async () => {
  await mounted(h(Catalog, { chart: CHART, trigger: h("button", { "data-eid": "open" }, "Indicators") }));
  await press(document.querySelector('[data-eid="open"]')!);
  const cell = () => document.querySelector('[data-name="sma@1"]')!;
  const said = () => cell().querySelector('[data-eid="indicators.add"]')?.textContent ?? null;
  expect(said()).toBeNull();
  await press(cell());
  expect([said(), cell().getAttribute("aria-busy")]).toEqual(["Adding…", "true"]);
  await press(cell());
  await press(cell());
  expect(posts.map((one) => one.path)).toEqual([`/verb/${CHART}/add_indicator`]);
  await answer(200, { id: "a" });
  expect([said(), cell().getAttribute("aria-busy")]).toEqual(["Added", null]);
  await press(cell());
  expect([said(), posts.length]).toEqual(["Adding…", 2]);
  await answer(409, { error: "too_many", reason: "This chart holds 40 indicators" });
  expect([said(), note()]).toEqual([null, "This chart holds 40 indicators"]);
});

test("a favourite says Adding on the pane from the press and posts once; a refusal says the kernel's words", async () => {
  await mounted(h(Toolbar.Root, null, h(IndicatorMenus, { eid: "fav", chart: CHART, symbol: "AAPL", timeframe: "5m", onRefusal: () => {} })));
  const pick = async () => {
    await press(document.querySelector('[data-eid="fav"]')!);
    await until(() => document.querySelector(".fi-item") !== null);
    await press(document.querySelector(".fi-item")!);
  };
  await pick();
  expect(note()).toBe("Adding Moving Average…");
  await pick();
  expect(posts.length).toBe(1);
  await answer(409, { error: "too_many", reason: "This chart holds 40 indicators" });
  expect(note()).toBe("This chart holds 40 indicators");
});

test("an indicator picked on the chart says Adding at its last click, then Added, or the kernel's refusal", async () => {
  await mounted(h("i"));
  const anchored = { ...row("av@1", "Anchored VWAP"), schema: { properties: { start: { type: "integer", format: "timestamp", "x-confirm": true } }, "x-order": ["start"] } } as unknown as CatalogRow;
  for (const [status, body, said] of [
    [200, { id: "a" }, "Added Anchored VWAP"],
    [409, { error: "too_many", reason: "This chart holds 40 indicators" }, "This chart holds 40 indicators"],
  ] as const) {
    expect(startPick(CHART, anchored)).toBe(true);
    await act(async () => pickAt(1_705_680_000, 480.5));
    expect(note()).toBe("Adding Anchored VWAP…");
    await answer(status, body);
    expect(note()).toBe(said);
  }
});
