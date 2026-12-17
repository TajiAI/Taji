// A bare-name Desk custom's legend chevron opens Versions over `desk/<desk>/indicators/<name>` and seats a pick; pinned and built-in rows get none.
// Its fault card states the condition and offers Fix, Show as table and Revert to the newest version below the seated one that runs.
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom("http://localhost/app/");
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { EQUITY } = await import("@taji/kit/chart/instrument");
const { signal } = await import("./frames");
const { default: Legend } = await import("./Legend");
const { bindShell } = await import("@taji/plugin/test");
const { useUndoNote } = await import("@taji/plugin/window");
const { defaultKeys } = await import("@taji/kit/shell/keymap");

/** The pane's note as a chart draws it: a refusal in red, else its words. */
let note: ReturnType<typeof useUndoNote> = null;
function Note() {
  note = useUndoNote();
  return null;
}

const CHART = "desk/d/chart/1";
const SHOWN = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const row = (id: string, name: string, definition: string, yours = false) =>
  ({ id, name, meta: { name, definition, legend: [], levels: [], fills: [], show: SHOWN, ...(yours ? { yours: true } : {}) }, v: [50] }) as never;

let client: InstanceType<typeof QueryClient>;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let reads: string[] = [];
let posts: { path: string; body: unknown }[] = [];
let answer: { status: number; body: unknown } = { status: 200, body: {} };
let said: string[] = [];
let mentioned: [string, string, string][] = [];
let unbind = () => {};
const realFetch = globalThis.fetch;

beforeAll(() => {
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    const path = String(url).replace(/^.*\/(read|verb)\//, "");
    if (init?.method !== "POST") {
      reads.push(path);
      return new Promise<Response>(() => {});
    }
    posts.push({ path, body: JSON.parse(String(init.body)) });
    return Promise.resolve(new Response(JSON.stringify(answer.body), { status: answer.status }));
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  reads = [];
  posts = [];
  answer = { status: 200, body: {} };
  said = [];
  mentioned = [];
  unbind = bindShell({ say: (line: string) => void said.push(line), mention: (...chip: [string, string, string]) => void mentioned.push(chip) });
  client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  client.setQueryData(["read", `${CHART}/view`], { settings: {} });
  client.setQueryData(["read", `${CHART}/indicators`], [
    { id: "a", definition: { id: "pulse", source: "pulse" } },
    { id: "b", definition: { id: "pulse@1", source: "pulse" } },
    { id: "c", definition: { id: "rsi", source: "RSI" } },
  ]);
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  unbind();
  await act(async () => root.unmount());
  host.remove();
});

const legendProps = (indicators: unknown[]) =>
  ({
    chart: CHART, item: "equity:AAPL", symbol: "AAPL", timeframe: "5m", listing: { description: null, exchange: null }, liveness: "live", delay: null, source: "alpaca", lastTick: 1_790_710_200,
    error: null, code: null, segments: [], gaps: [], draws: [], providers: [], pin: null, rows: [{ t: 1_790_709_900, o: 1, h: 1, l: 1, c: 1, v: 1 }], ha: null, style: "candles", boxSize: null, boxMethod: "ATR(14)",
    onBox: () => {}, hover: () => null, cursor: signal(), indicators, colours: ["#2962ff"], digits: 2, spec: { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } }, strips: indicators.map(() => -1), bands: [],
    compares: [], legs: [], zeroAt: 0, onUncompare: () => {}, hidden: new Set(), onHide: () => {}, moves: () => [], quoted: null, onTitle: () => {},
  }) as never;

async function draw(fault?: { message: string; kind?: string; line?: number; column?: number }) {
  const pulse = row("a", "Pulse", "pulse@2", true) as { meta: object };
  const indicators = [fault ? { ...pulse, meta: { ...pulse.meta, fault } } : pulse, row("b", "Pulse pinned", "pulse@1", true), row("c", "RSI", "rsi@1")];
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Note), h(Legend, legendProps(indicators)))));
}

const at = Math.floor(Date.now() / 1000) - 3600;
const PULSE = { head: 2, seated: 2, versions: [{ version: 1, note: "first cut", at_utc: at }, { version: 2, note: "smooth it", at_utc: at }] };

async function pick(n: number) {
  await act(async () => host.querySelector<HTMLElement>('[data-eid="pane.legend.versions"]')!.click());
  await until(() => document.querySelectorAll('[data-eid="version"]').length === PULSE.versions.length);
  await act(async () => document.querySelectorAll<HTMLElement>('[data-eid="version"]')[PULSE.versions.length - n]!.click());
}

test("the bare-name custom's chevron reads desk/<desk>/indicators/<name>/versions on open and seats a pick, saying what runs; pinned and built-in rows have none", async () => {
  await draw();
  const triggers = [...host.querySelectorAll<HTMLButtonElement>('[data-eid="pane.legend.versions"]')];
  expect(triggers).toHaveLength(1);
  const trigger = triggers[0]!;
  expect(trigger.closest<HTMLElement>(".r")?.dataset.name).toBe("Pulse");
  expect(trigger.previousElementSibling?.className).toBe("nm");
  expect(trigger.getAttribute("data-tip")).toBe("Versions of Pulse");
  expect(trigger.dataset.tipKeys).toBe(defaultKeys("versions"));
  expect(trigger.querySelector(".glass-ui-select__icon")).not.toBeNull();
  expect(reads.filter((path) => path.endsWith("/versions"))).toEqual([]);

  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], PULSE);
  await act(async () => trigger.click());
  await until(() => document.querySelector('[data-eid="versions"]') !== null);
  const items = [...document.querySelectorAll<HTMLElement>('[data-eid="version"]')];
  expect(items.map((one) => one.querySelector(".pv-n")?.textContent)).toEqual(["@2", "@1"]);
  await act(async () => items[1]!.click());
  expect(posts).toEqual([{ path: "desk/d/indicators/pulse/seat", body: { version: 1 } }]);
  await until(() => note?.text === "Now runs @1.");
  expect([note?.refused, said]).toEqual([null, []]);
});

test("a refused pick says the kernel's sentence: a version held uncompiled is 422", async () => {
  await draw();
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], PULSE);
  answer = { status: 422, body: { error: "compile", reason: "@1 did not compile; write it again" } };
  await pick(1);
  await until(() => said.length > 0);
  expect(said).toEqual(["422 · compile: @1 did not compile; write it again"]);
});

async function faultCard() {
  await act(async () => host.querySelector<HTMLButtonElement>(".lg-fault")!.click());
  await until(() => document.querySelector('[data-eid="pane.legend.fault"]') !== null);
  return document.querySelector<HTMLElement>('[data-eid="pane.legend.fault"]')!;
}

test("a faulted custom's card offers Revert to the newest version below the seated one that runs, and its press seats it and says so", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], {
    head: 3,
    seated: 3,
    versions: [
      { version: 1, note: "", at_utc: at, runs: true },
      { version: 2, note: "", at_utc: at, runs: false },
      { version: 3, note: "", at_utc: at, runs: true },
    ],
  });
  await draw({ message: "threw" });
  const card = await faultCard();
  await until(() => card.querySelector('[data-eid="pane.legend.revert"]') !== null);
  const revert = card.querySelector<HTMLButtonElement>('[data-eid="pane.legend.revert"]')!;
  expect(revert.textContent).toBe("Revert to @1");
  expect(revert.dataset.tipKeys).toBe(defaultKeys("revert"));
  await act(async () => revert.click());
  expect(posts).toEqual([{ path: "desk/d/indicators/pulse/seat", body: { version: 1 } }]);
  await until(() => note?.text === "Now runs @1.");
  expect([note?.refused, said]).toEqual([null, []]);
});

test("a faulted custom with no version below the seated one that runs offers no Revert", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], {
    head: 2,
    seated: 2,
    versions: [
      { version: 1, note: "", at_utc: at, runs: false },
      { version: 2, note: "", at_utc: at, runs: true },
    ],
  });
  await draw({ message: "threw" });
  const card = await faultCard();
  expect(card.textContent).toContain("threw");
  expect(card.querySelector('[data-eid="pane.legend.revert"]')).toBeNull();
});

test("a custom whose seated version never compiled (its batch `yours`, whatever its catalog row holds) has its chevron and Revert", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], {
    head: 3,
    seated: 3,
    versions: [
      { version: 1, note: "", at_utc: at, runs: false },
      { version: 2, note: "", at_utc: at, runs: true },
      { version: 3, note: "", at_utc: at, runs: false },
    ],
  });
  await draw({ message: "did not compile" });
  expect(host.querySelectorAll('[data-eid="pane.legend.versions"]')).toHaveLength(1);
  const card = await faultCard();
  await until(() => card.querySelector('[data-eid="pane.legend.revert"]') !== null);
  expect(card.querySelector('[data-eid="pane.legend.revert"]')!.textContent).toBe("Revert to @2");
});

test("a faulted custom's card is headed by its condition; Fix puts the fault on the agent's draft as a chip of the indicator", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], PULSE);
  const fault = { kind: "compile", message: "error[E0425]: cannot find value `x`", line: 9, column: 11 };
  await draw(fault);
  const card = await faultCard();
  expect(card.querySelector(".lg-fault-kind")?.textContent).toBe("Fault · did not compile");
  await act(async () => card.querySelector<HTMLButtonElement>('[data-eid="pane.legend.fix"]')!.click());
  expect(mentioned).toEqual([["desk/d/indicators/pulse", "Pulse · fault", JSON.stringify({ indicator: "pulse", chart: CHART, binding: "a", fault })]]);
  // The card closes, so it never covers the chip Fix put on the composer.
  await until(() => document.querySelector('[data-eid="pane.legend.fault"]') === null);
});

test("a faulted custom's Show as table opens a provisional table of its input bars beside the chart", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], PULSE);
  await draw({ message: "threw" });
  const card = await faultCard();
  await act(async () => card.querySelector<HTMLButtonElement>('[data-eid="pane.legend.table"]')!.click());
  expect(posts).toHaveLength(1);
  const { path, body } = posts[0]! as { path: string; body: { kind: string; provisional: boolean; props: { source: unknown; title: string } } };
  expect([path, body.kind, body.provisional, body.props.title]).toEqual(["desk/d/layout/add_pane", "taji.table", true, "Pulse · input bars"]);
  expect(body.props.source).toEqual({ product: "bars", words: { symbols: "equity:AAPL", timeframe: "5m", store_only: "1", limit: "200" } });
  await until(() => document.querySelector('[data-eid="pane.legend.fault"]') === null);
  answer = { status: 422, body: { error: "bad_props", reason: "no such column" } };
  const again = await faultCard();
  await act(async () => again.querySelector<HTMLButtonElement>('[data-eid="pane.legend.table"]')!.click());
  await until(() => said.length > 0);
  expect(said).toEqual(["422 · bad_props: no such column"]);
});

test("a faulted custom's card names any other kind as the kernel does", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], PULSE);
  await draw({ kind: "threw", message: "index out of range" });
  const card = await faultCard();
  expect(card.querySelector(".lg-fault-kind")?.textContent).toBe("Fault · threw");
});

test("a built-in's fault card has neither Fix nor Show as table, and no condition heading", async () => {
  client.setQueryData(["read", "desk/d/indicators/pulse/versions"], PULSE);
  const rsi = row("c", "RSI", "rsi@1") as { meta: object };
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Legend, legendProps([{ ...rsi, meta: { ...rsi.meta, fault: { message: "no plot" } } }])))));
  const card = await faultCard();
  expect(card.querySelector('[data-eid="pane.legend.fix"]')).toBeNull();
  expect(card.querySelector('[data-eid="pane.legend.table"]')).toBeNull();
  expect(card.querySelector(".lg-fault-kind")).toBeNull();
});
