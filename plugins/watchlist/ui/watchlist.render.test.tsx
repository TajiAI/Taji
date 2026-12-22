import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { Refused } from "@taji/plugin";
import { fixture as kernel } from "@taji/plugin/test";
import { holdWire, registerDom, until } from "@taji/kit/test/dom";
import Watchlist from "./Watchlist";

registerDom();
// Every read but the seeded list stays in flight: nothing wakes a mounted list outside `act`.
holdWire();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider: Provider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");

const fixture = kernel<{ name: string; rows: object[] }>("wire/desk-watchlist.json");
const PATH = "desk/d/watchlist";

/** A client whose read of `PATH` is `seed`: the node, a refusal, or nothing (pending). */
function client(seed?: { node: unknown } | { refused: Refused }): QueryClient {
  // A refusal as the mounted panel holds it once the read failed: a fresh mount would retry it, and so read pending.
  const held = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  if (seed && "node" in seed) held.setQueryData(["read", PATH], seed.node);
  if (seed && "refused" in seed)
    held.getQueryCache().build(held, { queryKey: ["read", PATH] }).setState({ status: "error", error: seed.refused, fetchStatus: "idle" });
  return held;
}

const render = (held: QueryClient, deskId: string | null = "d") =>
  renderToStaticMarkup(
    <QueryClientProvider client={held}>
      <Watchlist deskId={deskId} chart={null} />
    </QueryClientProvider>,
  );

test("a row's ribbon, flagged or grey, takes no Tab stop: the list keeps the focus and Space steps it", () => {
  const markup = render(client({ node: { ...fixture, flags: { AAPL: "red" } } }));
  const ribbons = markup.match(/<button[^>]*class="wl-flag[^>]*>/g) ?? [];
  expect(ribbons.length).toBe(fixture.rows.filter((row) => !("section" in row)).length);
  expect(ribbons.filter((one) => !one.includes('tabindex="-1"'))).toEqual([]);
});

test("a pending list draws its frame at once: the head blank, its acts held, the column heads over no rows, one loading line", () => {
  const markup = render(client());
  expect(markup).toContain('data-eid="watchlist"');
  expect(markup).toMatch(/data-eid="watchlist.head"/);
  expect(markup).toMatch(/<span class="wl-title select-v"><\/span>/);
  for (const eid of ["watchlist.lists", "watchlist.add", "watchlist.advanced", "watchlist.more"])
    expect(markup).toMatch(new RegExp(`<button[^>]*data-eid="${eid}"[^>]*disabled=""|<button[^>]*disabled=""[^>]*data-eid="${eid}"`));
  expect(markup).toContain('data-eid="watchlist.cols"');
  for (const head of [">Symbol<", ">Last<", ">Chg<", ">Chg%<"]) expect(markup).toContain(head);
  expect(markup).toContain('data-eid="watchlist.list"');
  expect(markup).not.toContain('data-eid="watchlist.row"');
  expect(markup).not.toContain('class="wl-empty"');
  // In a row's cell: a grid owns rows alone (axe's aria-required-children).
  expect(markup).toMatch(/<div role="row"><div role="gridcell"><p class="pending-line" role="status" data-eid="watchlist.loading">Loading the watchlist<\/p><\/div><\/div>/);
  expect(markup).not.toContain("No desk");
  expect(markup).not.toContain("could not be read");
});

test("No desk only where there is no desk, never while the list is pending", () => {
  expect(render(client(), null)).toContain("No desk");
  expect(render(client())).not.toContain("No desk");
});

test("a refused list keeps the frame and says the kernel's words, never a frame forever", () => {
  const markup = render(client({ refused: new Refused(PATH, 500, { error: "read_failed", reason: "the desk's watchlist could not be read" }) }));
  expect(markup).not.toContain("data-pending");
  expect(markup).not.toContain('data-eid="watchlist.loading"');
  expect(markup).toContain('data-eid="watchlist.cols"');
  expect(markup).toContain('data-eid="watchlist.refused"');
  expect(markup).toContain("This watchlist could not be read");
  expect(markup).toContain("The desk&#x27;s watchlist could not be read");
});

test("an answered list fills the frame: its name, its acts live, a row per symbol", () => {
  const markup = render(client({ node: fixture }));
  expect(markup).toContain(`<span class="wl-title select-v">${fixture.name}</span>`);
  expect(markup).not.toMatch(/data-eid="watchlist.add"[^>]*disabled=""/);
  expect(markup).not.toContain('data-eid="watchlist.refused"');
});

test("an empty list says how to fill it, with Add symbol, in a row's cell", () => {
  const markup = render(client({ node: { ...fixture, rows: [] } }));
  expect(markup).toMatch(/<div class="wl-empty" role="row" data-eid="watchlist.empty"><div role="gridcell"><p>Add a symbol to follow it.<\/p><button[^>]*>Add symbol<\/button>/);
  expect(render(client({ node: fixture }))).not.toContain("watchlist.empty");
});

test("the list menu's trigger is named Watchlists, then the list's name it shows (WCAG 2.5.3)", () => {
  const markup = render(client({ node: fixture }));
  expect(markup).toMatch(new RegExp(`data-eid="watchlist\\.lists" aria-label="Watchlists, ${fixture.name}"[^>]*><span class="wl-title select-v">${fixture.name}</span>`));
});

test("a refetch after hello keeps the filled list, in flight or refused with the list held", () => {
  for (const state of [{ fetchStatus: "fetching" as const }, { status: "error" as const, error: new Refused(PATH, 500, { error: "read_failed", reason: "gone" }), fetchStatus: "idle" as const }]) {
    const held = client({ node: fixture });
    held.getQueryCache().find({ queryKey: ["read", PATH] })!.setState(state);
    const markup = render(held);
    expect(markup).not.toContain("data-pending");
    expect(markup).not.toContain('data-eid="watchlist.refused"');
    expect(markup).toContain(`<span class="wl-title select-v">${fixture.name}</span>`);
    expect(markup.match(/data-eid="watchlist.row"/g)?.length).toBe(fixture.rows.filter((row) => !("section" in row)).length);
  }
});

test("the held head is the answered head's acts, in their order and names: a copy that cannot drift from it", () => {
  /** The head's buttons, each its data-eid and accessible name, in order. */
  const acts = (markup: string) =>
    [...(/data-eid="watchlist.head"(.*?)data-eid="watchlist.cols"/s.exec(markup)?.[1] ?? "").matchAll(/<button[^>]*>/g)].map(([tag]) => `${/data-eid="([^"]+)"/.exec(tag)?.[1]} ${/aria-label="([^"]+)"/.exec(tag)?.[1]}`);
  const answered = acts(render(client({ node: fixture })));
  expect(answered).toEqual([`watchlist.lists Watchlists, ${fixture.name}`, "watchlist.add Add symbol", "watchlist.advanced Advanced view", "watchlist.more Watchlist settings"]);
  // The held trigger shows no list's name, so its name is the word alone.
  const held = ["watchlist.lists Watchlists", ...answered.slice(1)];
  expect(acts(render(client()))).toEqual(held);
  expect(acts(render(client({ refused: new Refused(PATH, 500, { error: "io", reason: "x" }) })))).toEqual(held);
});

test("no column head claims a sort before one is picked, and a live row's dot is an image named by its source", () => {
  const markup = render(client({ node: fixture }));
  expect(markup).not.toContain("aria-sort");
  const dots = markup.match(/<i class="wl-live"[^>]*>/g) ?? [];
  expect(dots.length).toBeGreaterThan(0);
  for (const dot of dots) expect(dot).toMatch(/role="img" aria-label="Live from [^"]+"/);
});

/** The role of every element child of each `role="row"` in `markup`, an `aria-hidden` one left out (React's static markup
 *  closes every element). */
function rowChildRoles(markup: string): string[][] {
  const rows: string[][] = [];
  const open: (string[] | null)[] = [];
  for (const [, close, attrs = "", self] of markup.matchAll(/<(\/)?[a-zA-Z][\w-]*([^>]*?)(\/)?>/g)) {
    if (close) {
      open.pop();
      continue;
    }
    if (!/aria-hidden="true"/.test(attrs)) open.at(-1)?.push(attrs.match(/role="([^"]+)"/)?.[1] ?? "none");
    const row = /role="row"/.test(attrs) ? [] : null;
    if (row) rows.push(row);
    if (!self) open.push(row);
  }
  return rows;
}

test("every child of a list's row, a section's included, is a cell: a button sits inside one", () => {
  const rows = rowChildRoles(render(client({ node: fixture })));
  expect(rows.length).toBe(fixture.rows.length + 1);
  for (const roles of rows) expect(roles.filter((role) => !["gridcell", "columnheader"].includes(role))).toEqual([]);
});

test("a row at night shows the regular session's close beside its Chg and Chg%, and its overnight move under Ext; a row with no extended move leaves Ext blank", () => {
  const [night] = fixture.rows as Record<string, unknown>[];
  const still = { ...night, symbol: "equity:MSFT", instrument: { ...(night!.instrument as object), item: "equity:MSFT" }, ext_change: null, ext_change_pct: null };
  const markup = render(client({ node: { ...fixture, columns: ["last", "change", "change_pct", "ext"], rows: [night, still] } }));
  const cells = (symbol: string) =>
    Object.fromEntries([...(markup.split(`data-symbol="${symbol}"`)[1]!.split('data-eid="watchlist.row"')[0]!.matchAll(/data-col="(\w+)"[^>]*><span class="wl-v[^"]*">(?:<span class="tick">)?([^<]*)</g))].map(([, col, text]) => [col, text]));
  expect(cells("equity:AAPL")).toEqual({ last: "230.75", change: "2.50", change_pct: "1.10%", ext: "0.33%" });
  expect(cells("equity:MSFT")).toEqual({ last: "230.75", change: "2.50", change_pct: "1.10%", ext: "—" });
});

const realRect = Element.prototype.getBoundingClientRect;
const realObserver = globalThis.ResizeObserver;
let root: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
  queryClient.clear();
  Element.prototype.getBoundingClientRect = realRect;
  globalThis.ResizeObserver = realObserver;
});

/** The `data-col` of every cell of the head and of each row, mounted with the grid `width` px wide (0: unmeasured). */
async function columnsAt(width: number): Promise<{ head: string[]; rows: string[][] }> {
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity } });
  queryClient.setQueryData(["read", PATH], { ...fixture, columns: ["last", "change", "change_pct", "ext"] });
  if (width > 0) {
    Element.prototype.getBoundingClientRect = function (this: Element) {
      return this.matches(".wl-grid") ? ({ x: 0, y: 0, left: 0, top: 0, width, height: 400, right: width, bottom: 400 } as DOMRect) : realRect.call(this);
    };
    globalThis.ResizeObserver = class {
      observe() {}
      disconnect() {}
      unobserve() {}
    } as unknown as typeof ResizeObserver;
  }
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () =>
    root!.render(
      <Provider client={queryClient}>
        <Watchlist deskId="d" chart={null} />
      </Provider>,
    ),
  );
  await until(() => host.querySelector('[data-eid="watchlist.row"]') !== null);
  const cols = (parent: Element) => [...parent.querySelectorAll("[data-col]")].map((cell) => cell.getAttribute("data-col")!);
  return {
    head: cols(host.querySelector('[data-eid="watchlist.cols"]')!),
    rows: [...host.querySelectorAll('[data-eid="watchlist.row"]')].map(cols),
  };
}

test("a pane 245px wide draws Symbol, Last and Chg% in the head and in every row, the rest leaving whole; unmeasured it draws all four", async () => {
  const narrow = await columnsAt(245);
  expect(narrow.head).toEqual(["symbol", "last", "change_pct"]);
  expect(narrow.rows.length).toBeGreaterThan(0);
  for (const row of narrow.rows) expect(row).toEqual(narrow.head);
});

test("a pane not yet measured draws all the list's columns", async () => {
  const whole = await columnsAt(0);
  expect(whole.head).toEqual(["symbol", "last", "change", "change_pct", "ext"]);
  for (const row of whole.rows) expect(row).toEqual(whole.head);
});
