// The mark's list: who could answer the pane's product, and what picking each posts.
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { ReactNode } from "react";
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import { setProviders } from "@taji/kit/link/forms";
import { install, live, sent } from "../state/market.fake";

registerDom("http://localhost/app/");
Object.assign(globalThis, { ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });

const row = (provider: string, over: object = {}) => ({ provider, class: "option", linked: true, reads: { history: ["chains"], live: [], realtime: [], more: [] }, unseated: null, with_option: {}, grant: null, serves: [], ...over });
const COVERAGE = {
  classes: ["equity", "option"],
  data: [
    row("one"),
    row("two"),
    row("bare", { unseated: "bare is not running" }),
    row("opted", { with_option: { chains: "with greeks on" } }),
    row("opened", { with_option: { chains: "with greeks on" } }),
    row("planned", { grant: { access: "granted", products: { chains: "refused" } } }),
    row("shut", { linked: false }),
    row("far", { linked: false }),
    row("formless", { linked: false }),
    row("elsewhere", { class: "equity" }),
    row("exchange", { class: "future_option" }),
    row("other", { reads: { history: ["news"], live: [], realtime: [], more: [] } }),
  ],
  economic: {
    provider: "values",
    linked: true,
    serves: [
      { provider: "one", linked: true, calendar: true, values: false },
      { provider: "bare", linked: true, calendar: true, values: false },
      { provider: "shut", linked: false, calendar: true, values: false },
      { provider: "far", linked: false, calendar: true, values: false },
      { provider: "values", linked: true, calendar: false, values: true },
      { provider: "worth", linked: false, calendar: false, values: true },
    ],
  },
  execution: [],
  no_adapter: {},
  unclassed: [],
};
const option = (on: boolean) => ({ enabled: true, options: [{ label: "greeks", on }] });
const link = (chains?: string[]) => ({ accounts: [], data: { one: null, two: null, opted: option(false), opened: option(true), shut: { enabled: false } }, prefer: { data: {}, orders: {}, routing: "auto", products: chains && { chains } } });
const reads: Record<string, unknown> = {};
const fetched: string[] = [];
const posts: { path: string; body: unknown }[] = [];
let answer = { status: 200, body: {} as unknown };
/** What each post's answer waits on. */
let held: Promise<void> | null = null;
globalThis.fetch = ((url: string, init?: RequestInit) => {
  const path = String(url).replace(/^.*?\/(read|verb)\//, "");
  if (init?.method === "POST") {
    posts.push({ path, body: JSON.parse(String(init.body)) });
    return Promise.resolve(held).then(() => Response.json(answer.body, { status: answer.status }));
  }
  fetched.push(path);
  return reads[path] === undefined ? new Promise<Response>(() => {}) : Promise.resolve(Response.json(reads[path]));
}) as unknown as typeof fetch;

const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("../state/store");
const { PaneSource, useProduct } = await import("../state/data");
const { bindShell } = await import("./shell");
const { default: SourceMark } = await import("./SourceMark");

const said: string[] = [];
const opened: string[] = [];
let unbind = () => {};
beforeEach(() => {
  install();
  Object.assign(reads, { "data/coverage": COVERAGE, link: link(), "link/forms": { forms: [{ plugin: "far", form: "far-key" }] } });
  for (const list of [fetched, posts, said, opened, sent]) list.length = 0;
  answer = { status: 200, body: {} };
  held = null;
  setProviders(["one", "two", "bare", "opted", "opened", "planned", "shut", "far", "formless"].map((id) => ({ id, name: `${id[0]!.toUpperCase()}${id.slice(1)} Data` })));
  unbind = bindShell({ say: (note: string) => void said.push(note), openLink: (form: string) => void opened.push(form), openView: (view: string) => void opened.push(view) } as never);
});
afterEach(() => {
  unbind();
  setProviders([]);
  queryClient.clear();
});

const $ = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const rows = () => [...document.querySelectorAll('[data-eid="x.list"] :is([role="menuitemradio"],[role="menuitem"])')];
const pane = (provider: string | null) => ({ deskId: "d", paneId: 4, product: "chains", provider });
const mark = <SourceMark eid="x" product="chains" item="equity:SPY" by={["one"]} />;
const inPane = (provider: string | null, body: ReactNode = mark) => <PaneSource value={pane(provider)}>{body}</PaneSource>;

async function open(body: ReactNode) {
  await mountIn(<QueryClientProvider client={queryClient}>{body}</QueryClientProvider>);
  await press($("x")!);
  await until(() => $("x.pick.one") !== null && $("x.link.far") !== null);
}

test("at rest the mark is its words and asks for nothing; pressed it lists Auto with who answers, each that serves the class, why a linked one cannot, and those to link", async () => {
  await mountIn(<QueryClientProvider client={queryClient}>{inPane(null)}</QueryClientProvider>);
  expect($("x")!.textContent).toBe("One Data");
  expect([$("x")!.getAttribute("role"), $("x")!.getAttribute("aria-label"), $("x")!.querySelector("svg")]).toEqual(["button", "One Data, source", null]);
  expect(fetched).toEqual([]);
  await press($("x")!);
  await until(() => $("x.pick.one") !== null && $("x.link.far") !== null);
  expect(rows().map((one) => `${one.textContent}${one.hasAttribute("data-disabled") ? " (off)" : ""}${one.getAttribute("aria-checked") === "true" ? " (on)" : ""}`)).toEqual([
    "AutoOne Data (on)",
    "One Data",
    "Two Data",
    "Bare DataBare is not running (off)",
    "Opted DataOnly with greeks on (off)",
    "Opened Data",
    "Planned DataNot on your plan (off)",
    "Shut DataOff in Connections (off)",
    "Far DataLink",
    "Formless DataLink",
  ]);
});

test("a future's chain lists who serves options on futures", async () => {
  await mountIn(<QueryClientProvider client={queryClient}>{inPane(null, <SourceMark eid="x" product="chains" item="future:ESZ26" by={["exchange"]} />)}</QueryClientProvider>);
  await press($("x")!);
  await until(() => $("x.pick.exchange") !== null);
  expect(rows().map((one) => one.getAttribute("data-eid"))).toEqual(["x.auto", "x.pick.exchange"]);
});

test("the calendar lists each provider of its dates or its values in the kernel's order, one with values alone saying so, and a pick pins the pane", async () => {
  setProviders(["one", "bare", "shut", "far", "values", "worth"].map((id) => ({ id, name: `${id[0]!.toUpperCase()}${id.slice(1)} Data` })));
  await mountIn(
    <QueryClientProvider client={queryClient}>
      <PaneSource value={{ ...pane(null), product: "economic" }}>
        <SourceMark eid="x" product="economic" by={["one"]} />
      </PaneSource>
    </QueryClientProvider>,
  );
  await press($("x")!);
  await until(() => $("x.pick.values") !== null);
  expect(rows().map((one) => `${one.textContent}${one.hasAttribute("data-disabled") ? " (off)" : ""}`)).toEqual([
    "AutoOne Data",
    "One Data",
    "Bare DataBare is not running (off)",
    "Shut DataOff in Connections (off)",
    "Values DataHeadline values, no calendar",
    "Far DataLink",
    "Worth DataHeadline values, no calendar · Link",
  ]);
  await press($("x.pick.values")!);
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: "desk/d/chart/4/set_provider", body: { pane_id: 4, provider: "values" } }]);
});

test("Link opens the provider's own form, or Connections where it has none", async () => {
  await open(inPane(null));
  await press($("x.link.far")!);
  expect(opened).toEqual(["far-key"]);
  await press($("x")!);
  await until(() => $("x.link.formless") !== null);
  await press($("x.link.formless")!);
  expect(opened).toEqual(["far-key", "connections"]);
  expect(posts).toEqual([]);
});

test("in its pane a pick pins the pane, painted before the kernel answers and taken back with its words when refused", async () => {
  queryClient.setQueryData(["read", "desk/d/layout"], { panes: [{ paneId: 3, kind: "chain" }, { paneId: 4, kind: "chain" }] });
  answer = { status: 422, body: { error: "not_linked", reason: "two is not linked" } };
  let land = () => {};
  held = new Promise((done) => (land = done));
  await open(inPane(null));
  await press($("x.pick.two")!);
  const pins = () => queryClient.getQueryData<{ panes: { provider?: string }[] }>(["read", "desk/d/layout"])!.panes.map((one) => one.provider ?? null);
  await until(() => posts.length === 1);
  expect([pins(), said]).toEqual([[null, "two"], []]);
  land();
  await until(() => said.length > 0);
  expect(said).toEqual(["Two is not linked"]);
  expect(posts).toEqual([{ path: "desk/d/chart/4/set_provider", body: { pane_id: 4, provider: "two" } }]);
  expect(pins()).toEqual([null, null]);
  answer = { status: 200, body: {} };
  await press($("x")!);
  await until(() => $("x.pick.two") !== null);
  await press($("x.pick.two")!);
  await until(() => posts.length === 2);
  expect(pins()).toEqual([null, "two"]);
});

test("a pinned mark names its pin though nothing was served, shows the pin, and Auto unpins", async () => {
  await open(inPane("two", <SourceMark eid="x" product="chains" item="equity:SPY" by={[]} />));
  expect($("x")!.textContent).toBe("Two Data");
  expect([$("x")!.getAttribute("aria-label"), $("x")!.querySelector("svg.source-pin") !== null]).toEqual(["Two Data, source, pinned", true]);
  expect(rows().filter((one) => one.getAttribute("aria-checked") === "true").map((one) => one.textContent)).toEqual(["Two Data"]);
  await press($("x.auto")!);
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: "desk/d/chart/4/set_provider", body: { pane_id: 4, provider: null } }]);
});

test("the pin is drawn only where nobody but the pinned provider answered, Taji and the unsaid aside", async () => {
  const drawn = async (by: (string | null)[], delay?: { provider: string | null; delay_s: number | null }) => {
    const host = await mountIn(<QueryClientProvider client={queryClient}>{inPane("two", <SourceMark eid="x" product="chains" item="equity:SPY" by={by} delay={delay} />)}</QueryClientProvider>);
    const at = host.querySelector('[data-eid="x"]')!;
    return [at.getAttribute("aria-label"), at.querySelector("svg.source-pin") !== null];
  };
  expect(await drawn(["one"])).toEqual(["One Data, source", false]);
  expect(await drawn(["two", "one"])).toEqual(["Two Data and One Data, source", false]);
  expect((await drawn(["two"], { provider: "one", delay_s: 900 }))[1]).toBe(false);
  expect(await drawn(["two", null, "taji"])).toEqual(["Two Data and Taji, source, pinned", true]);
  expect((await drawn(["two"], { provider: null, delay_s: null }))[1]).toBe(true);
});

test("Use for all puts the pinned provider first and keeps the rest of the ranking", async () => {
  reads.link = link(["one", "opened", "two"]);
  await open(inPane("two"));
  expect($("x.scope")).toBeNull();
  expect($("x.all")!.textContent).toBe("Use Two Data for chains everywhere");
  await press($("x.all")!);
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: "link/prefer", body: { kind: "data", product: "chains", value: ["two", "one", "opened"] } }]);
});

test("outside a pane about it the list is the ranking: a pick posts it at once and its unpinned reads are asked again, Auto clears it", async () => {
  const Reads = () => (useProduct("news", "symbols=equity:A"), useProduct("filings", "symbols=equity:A"), null);
  reads.link = { ...link(), prefer: { products: { news: ["opened", "two"] } } };
  reads["data/coverage"] = { ...COVERAGE, data: ["one", "two", "opened"].map((id) => row(id, { reads: { history: ["news"], live: [], realtime: [], more: [] } })) };
  // The pane is about another product, so its pin is not this mark's.
  const placed = (
    <PaneSource value={{ ...pane("one"), product: "filings" }}>
      <SourceMark eid="x" product="news" by={["one"]} />
      <Reads />
    </PaneSource>
  );
  await mountIn(<QueryClientProvider client={queryClient}>{placed}</QueryClientProvider>);
  await until(() => sent.length >= 2);
  await until(() => {
    for (const { id } of sent.splice(0)) live().frame({ type: "json", id, body: { rows: [] } });
    return queryClient.isFetching() === 0;
  });
  await press($("x")!);
  await until(() => $("x.pick.two") !== null);
  expect($("x.scope")!.textContent).toBe("For news in every pane on Auto");
  expect(rows().filter((one) => one.getAttribute("aria-checked") === "true").map((one) => one.textContent)).toEqual(["Opened Data"]);
  expect($("x.all")).toBeNull();
  await press($("x.pick.two")!);
  await until(() => sent.length > 0);
  expect(posts).toEqual([{ path: "link/prefer", body: { kind: "data", product: "news", value: ["two", "opened"] } }]);
  expect(sent.map((one) => one.product)).toEqual(["news"]);
  await press($("x")!);
  await until(() => $("x.auto") !== null);
  await press($("x.auto")!);
  await until(() => posts.length === 2);
  expect(posts[1]!.body).toEqual({ kind: "data", product: "news", value: [] });
});
