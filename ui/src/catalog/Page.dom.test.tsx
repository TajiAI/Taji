// The Catalog page's reads and acts: a tab reads its kind, the search the kernel's `q`, a pane's Add posts `add_pane` and a
// product column's Add to watchlist posts `watchlist/set`'s `add`, a refusal said in the kernel's words; a `yours` row's From opens its versions.
import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
import { answered, mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import { SHORTCUTS } from "@taji/kit/shell/shortcuts";
import CATALOG from "../../../engine/crates/taji/tests/fixtures/wire/catalog.json";

registerDom();
const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/test");
const { default: CatalogPage } = await import("./Page");

const CHART = "desk/d/chart/1";
const posts: { path: string; body: unknown }[] = [];
const reads: string[] = [];
/** Verbs answered with this status and body; every other `{}`. */
const refusals = new Map<string, { status: number; body: unknown }>();
/** The desk's own rows, a custom `pulse` and a saved playbook `open`, served beside the fixture's. */
const yours = [
  { ...CATALOG.rows.find((row) => row.kind === "indicator")!, id: "pulse", title: "Pulse", origin: "yours" },
  { ...CATALOG.rows.find((row) => row.kind === "playbook")!, id: "open", title: "Open", origin: "yours" },
];
const real = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      const path = url.slice("/verb/".length);
      posts.push({ path, body: JSON.parse(String(init?.body)) });
      const refused = refusals.get(path);
      return refused ? Response.json(refused.body, { status: refused.status }) : Response.json({});
    }
    reads.push(url);
    const asked = new URL(url, "http://localhost");
    if (asked.pathname === "/read/desk/d/catalog") {
      const kinds = asked.searchParams.get("kind")!.split(",");
      return Response.json({ rows: [...CATALOG.rows, ...yours].filter((row) => kinds.includes(row.kind)) });
    }
    if (url === `/read/${CHART}/view`) return Response.json({ symbol: "equity:QRV" });
    return url === "/read/ui/settings" ? Response.json({}) : Response.json({ error: "not_found" }, { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});
beforeEach(() => {
  posts.length = 0;
  reads.length = 0;
  refusals.clear();
  queryClient.clear();
});

async function mount() {
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <CatalogPage deskId="d" chart={CHART} />
    </QueryClientProvider>,
  );
  await until(() => host.querySelector('[data-eid^="catalog.row."]') !== null);
  await answered(queryClient);
  return host;
}
const shown = (host: HTMLElement) => [...host.querySelectorAll<HTMLElement>('[data-eid^="catalog.row."]')].map((row) => row.dataset.eid!.slice("catalog.row.".length));
const eid = (host: ParentNode, id: string) => host.querySelector<HTMLElement>(`[data-eid="${id}"]`)!;

test("a tab reads its own kind, Indicators the indicators and layers, and lists the rows served", async () => {
  const host = await mount();
  expect(reads).toContain("/read/desk/d/catalog?kind=pane");
  expect(shown(host)).toEqual(CATALOG.rows.filter((row) => row.kind === "pane").map((row) => `pane.${row.id}`));
  await press(eid(host, "catalog.tab.indicators"));
  await until(() => shown(host)[0]?.startsWith("pane.") === false);
  expect(reads).toContain("/read/desk/d/catalog?kind=indicator,layer");
  expect(new Set(shown(host).map((row) => row.split(".")[0]))).toEqual(new Set(["indicator", "layer"]));
});

test("a search reads the kernel's q on the tab's kind", async () => {
  const host = await mount();
  const field = eid(host, "catalog.search") as HTMLInputElement;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, "order book");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await until(() => reads.includes("/read/desk/d/catalog?kind=pane&q=order%20book"));
});

test("a pane's Add posts add_pane of its kind", async () => {
  const host = await mount();
  await press(eid(host, "catalog.add.watchlist"));
  await until(() => posts.length === 1);
  expect(posts[0]).toEqual({ path: "desk/d/layout/add_pane", body: { kind: "watchlist" } });
});

test("a product column's Add to watchlist posts it as watchlist/set's add; a refusal is the kernel's sentence", async () => {
  const host = await mount();
  await press(eid(host, "catalog.tab.data"));
  await until(() => host.querySelector('[data-eid="catalog.watch.quotes"]') !== null);
  const pick = async (column: string) => {
    await press(eid(host, "catalog.watch.quotes"));
    await until(() => document.querySelector(`[data-eid="catalog.watch.quotes.${column}"]`) !== null);
    await press(eid(document, `catalog.watch.quotes.${column}`));
  };
  await pick("bid");
  await until(() => posts.length === 1);
  expect(posts[0]).toEqual({ path: "desk/d/watchlist/set", body: { add: [{ product: { name: "quotes", column: "bid" } }] } });
  refusals.set("desk/d/watchlist/set", { status: 400, body: { error: "too_many", reason: "a watchlist adds at most six columns" } });
  await pick("ask");
  await until(() => eid(host, "catalog.said").textContent === "A watchlist adds at most six columns");
});

test("a product row whose columns the kernel marks none to watch, a bars row, has no Add to watchlist act", async () => {
  const host = await mount();
  await press(eid(host, "catalog.tab.data"));
  await until(() => host.querySelector('[data-eid="catalog.watch.quotes"]') !== null);
  expect(host.querySelector('[data-eid="catalog.row.product.bars"]')).not.toBeNull();
  expect(host.querySelector('[data-eid="catalog.watch.bars"]')).toBeNull();
});

test("a yours row's From is its versions' trigger naming ⌘⌥V, a custom's and a saved playbook's; a pick posts its seat and says what runs", async () => {
  const host = await mount();
  await press(eid(host, "catalog.tab.indicators"));
  await until(() => host.querySelector('[data-eid="catalog.row.indicator.pulse"]') !== null);
  const trigger = eid(host, "catalog.versions.pulse");
  expect(trigger.tagName).toBe("BUTTON");
  expect(trigger.textContent).toBe("Written on this desk");
  expect(trigger.getAttribute("data-tip")).toBe("Versions of Pulse");
  expect(trigger.getAttribute("data-tip-keys")).toBe(SHORTCUTS.versions.keys);
  expect(host.querySelectorAll('[data-eid^="catalog.versions."]').length).toBe(1);
  queryClient.setQueryData(["read", "desk/d/indicators/pulse/versions"], {
    head: 2,
    seated: 2,
    versions: [
      { version: 1, note: "first cut", at_utc: 0 },
      { version: 2, note: "smooth it", at_utc: 0 },
    ],
  });
  await press(trigger);
  await until(() => document.querySelectorAll('[data-eid="version"]').length === 2);
  await press(document.querySelectorAll<HTMLElement>('[data-eid="version"]')[1]!);
  await until(() => posts.length === 1);
  expect(posts[0]).toEqual({ path: "desk/d/indicators/pulse/seat", body: { version: 1 } });
  await until(() => eid(host, "catalog.said").textContent === "Now runs @1.");

  await press(eid(host, "catalog.tab.playbooks"));
  await until(() => host.querySelector('[data-eid="catalog.row.playbook.open"]') !== null);
  expect(host.querySelectorAll('[data-eid^="catalog.versions."]').length).toBe(1);
  queryClient.setQueryData(["read", "desk/d/playbooks/open/versions"], { head: 3, seated: 3, versions: [{ version: 2, note: "", at_utc: 0 }, { version: 3, note: "", at_utc: 0 }] });
  await press(eid(host, "catalog.versions.open"));
  await until(() => document.querySelectorAll('[data-eid="version"]').length === 2);
  await press(document.querySelectorAll<HTMLElement>('[data-eid="version"]')[1]!);
  await until(() => posts.length === 2);
  expect(posts[1]).toEqual({ path: "desk/d/playbooks/open/seat", body: { version: 2 } });
  await until(() => eid(host, "catalog.said").textContent === "Now runs @2.");
});

test("a yours row takes the keyboard's focus and names its versions' base, for ⌘⌥R and ⌘⌥V; another row neither", async () => {
  const host = await mount();
  await press(eid(host, "catalog.tab.indicators"));
  await until(() => host.querySelector('[data-eid="catalog.row.indicator.pulse"]') !== null);
  const mine = eid(host, "catalog.row.indicator.pulse");
  expect([mine.dataset.versionsBase, mine.tabIndex]).toEqual(["desk/d/indicators/pulse", 0]);
  const theirs = [...host.querySelectorAll<HTMLElement>('[data-eid^="catalog.row."]')].filter((row) => row.dataset.origin !== "yours");
  expect(theirs.length).toBeGreaterThan(0);
  expect(theirs.some((row) => row.hasAttribute("data-versions-base") || row.hasAttribute("tabindex"))).toBe(false);
});
