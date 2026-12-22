// Who a chart's bars are from, as a person sets it: the rate-limit card's list, and a pin its provider cannot serve, kept
// with the ways out of it.
import { afterEach, beforeEach, expect, test } from "bun:test";
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import { setProviders } from "@taji/kit/link/forms";

registerDom("http://localhost/app/");
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;

const row = (provider: string, over: object = {}) => ({ provider, class: "equity", linked: true, reads: { history: ["bars"], live: [], realtime: [], more: [] }, unseated: null, with_option: {}, grant: null, serves: [], ...over });
const COVERAGE = { classes: ["equity"], data: [row("one"), row("two"), row("bare", { unseated: "bare is not running" }), row("far", { linked: false })], economic: null, execution: [], no_adapter: {}, unclassed: [] };
const reads: Record<string, unknown> = {
  "data/coverage": COVERAGE,
  link: { accounts: [], data: { one: null, two: null, bare: null }, prefer: { data: {}, orders: {}, routing: "auto" } },
  "link/forms": { forms: [{ plugin: "far", form: "far-key" }] },
};
const posts: { path: string; body: unknown }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  const path = String(url).replace(/^.*?\/(read|verb)\//, "");
  if (init?.method === "POST") {
    posts.push({ path, body: JSON.parse(String(init.body)) });
    return Promise.resolve(Response.json({}));
  }
  return reads[path] === undefined ? new Promise<Response>(() => {}) : Promise.resolve(Response.json(reads[path]));
}) as unknown as typeof fetch;

const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { barRows, bindShell, install, live, queryClient, sent } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");
const { default: Limits } = await import("./Limits");

const CHART = "desk/d/chart/4";
const VIEW = ["read", `${CHART}/view`];
const T0 = 1_791_878_400;
const opened: string[] = [];
let unbind = () => {};
beforeEach(() => {
  install();
  for (const list of [posts, opened, sent]) list.length = 0;
  setProviders(["one", "two", "bare", "far"].map((id) => ({ id, name: `${id[0]!.toUpperCase()}${id.slice(1)} Data` })));
  unbind = bindShell({ openLink: (form: string) => void opened.push(form), openView: (view: string) => void opened.push(view) } as never);
});
afterEach(() => {
  unbind();
  setProviders([]);
  queryClient.clear();
});

const $ = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const pin = () => queryClient.getQueryData<{ pin: string | null }>(VIEW)!.pin;
const asks = () => sent.filter((one) => one.type === "stream" && one.product === "bars") as unknown as { id: string; provider?: string }[];
const sets = () => posts.filter((one) => one.path.endsWith("/set_provider"));
const NOT_LINKED = { error: "not_linked", provider: "far", reason: "far is not linked; run taji-link" };

/** A chart pinned to `far`, once its stream is asked for. */
async function pinned() {
  queryClient.setQueryData(VIEW, { symbol: "equity:SPY", timeframe: "5m", session: "regular", pin: "far", settings: { auto_timeframe: false } });
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Pane deskId="d" paneId={4} active watched />
    </QueryClientProvider>,
  );
  await until(() => asks().length > 0);
}
const frame = (header: object, rows?: Uint8Array) => act(async () => void live().frame({ id: asks()[0]!.id, ...header } as never, rows));

test("a pinned chart whose provider is not linked keeps its pin and posts nothing, and its refusal offers Link and Use Auto", async () => {
  await pinned();
  await frame({ type: "error", status: 422, error: NOT_LINKED });
  await until(() => true);
  expect([sets(), pin()]).toEqual([[], "far"]);
  await until(() => $("pane.source.link")?.textContent === "Link Far Data");
  expect($("state.pane.dead")!.textContent).toBe("far is not linked; run taji-linkFar Data is not linkedLink Far DataUse Auto");
  expect([sets(), pin()]).toEqual([[], "far"]);
  // No other provider's bars were asked for.
  expect(asks().map((one) => one.provider)).toEqual(["far"]);
  await until(() => queryClient.getQueryData(["read", "link/forms"]) !== undefined);
  await press($("pane.source.link")!);
  expect(opened).toEqual(["far-key"]);
  expect(sets()).toEqual([]);
});

test("Use Auto on a refused chart posts null, and the pin leaves the chart at once", async () => {
  await pinned();
  await frame({ type: "status", provider: "failed", liveness: "disconnected", delay_s: null, last_tick_utc: null, session: null, adjusted: null, prev_close: null, error: "far: serves no bars", code: "not_served", pin: "far" });
  await until(() => $("pane.source.auto") !== null);
  expect($("pane.source.refused")!.textContent).toBe("Pinned to Far DataUse Auto");
  await press($("pane.source.auto")!);
  await until(() => sets().length > 0);
  expect(sets()).toEqual([{ path: `${CHART}/set_provider`, body: { pane_id: 4, provider: null } }]);
  expect(pin()).toBeNull();
  await until(() => asks().at(-1)!.provider === undefined);
  expect($("pane.source.refused")).toBeNull();
});

test("a pin unlinked under drawn bars says so over them; a feed that only lapsed does not", async () => {
  await pinned();
  const status = { type: "status", provider: "far", liveness: "live", delay_s: null, last_tick_utc: null, session: "regular", adjusted: true, prev_close: null, error: null, code: null, pin: "far" };
  await frame({ type: "rows", history: true, load: true }, barRows([{ symbol: "SPY", timeframe: "5m", t: T0, o: 1, h: 2, l: 1, c: 2, v: 1, closed: true }]));
  await frame({ ...status, liveness: "disconnected", error: "far: the socket closed", code: "vendor" });
  await until(() => document.querySelector<HTMLElement>("[data-bars]")?.dataset.bars === "1");
  expect($("pane.source.refused")).toBeNull();
  await frame({ ...status, provider: "failed", error: NOT_LINKED.reason, code: "not_linked" });
  await until(() => $("pane.source.auto") !== null);
  expect(document.querySelector<HTMLElement>("[data-bars]")!.dataset.bars).toBe("1");
});

test("the rate-limit card's source is the shared list: the linked, one that cannot serve with why, those to link; a pick pins this chart", async () => {
  queryClient.setQueryData(VIEW, { symbol: "equity:SPY", timeframe: "5m", pin: null });
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <Limits chart={CHART} item="equity:SPY" source="one" liveness="live" segments={[]} builtFrom="5m" gaps={[]} draws={[]} pin={null} zone="America/New_York" />
    </QueryClientProvider>,
  );
  await press($("pane.legend.limits.chip")!);
  await until(() => $("pane.legend.limits.source") !== null);
  expect($("pane.legend.limits.source")!.textContent).toBe("One Data");
  expect($("pane.legend.limits.provenance")!.textContent).toContain("Built from 5-minute bars");
  await press($("pane.legend.limits.source")!);
  await until(() => $("pane.legend.limits.source.link.far") !== null);
  const rows = [...document.querySelectorAll('[data-eid="pane.legend.limits.source.list"] :is([role="menuitemradio"],[role="menuitem"])')];
  expect(rows.map((one) => `${one.textContent}${one.hasAttribute("data-disabled") ? " (off)" : ""}${one.getAttribute("aria-checked") === "true" ? " (on)" : ""}`)).toEqual([
    "AutoOne Data (on)",
    "One Data",
    "Two Data",
    "Bare DataBare is not running (off)",
    "Far DataLink",
  ]);
  // The list opens over its card, which stays.
  expect($("pane.legend.limits.card")).not.toBeNull();
  await press($("pane.legend.limits.source.pick.two")!);
  await until(() => sets().length > 0);
  expect(sets()).toEqual([{ path: `${CHART}/set_provider`, body: { pane_id: 4, provider: "two" } }]);
  expect(pin()).toBe("two");
});
