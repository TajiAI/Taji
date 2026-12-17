// An alert on a product's column or a stored table's value opens as a fixed row and Save posts the operand as it came.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import type { Watch } from "@taji/kit/chart/alerts";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { loadSettings } = await import("@taji/plugin/test");
const { default: AlertDialog, openAlert } = await import("./AlertDialog");

const posts: { path: string; body: Record<string, unknown> }[] = [];
const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      posts.push({ path: url.slice("/verb/".length), body: JSON.parse(String(init?.body)) });
      return Response.json({});
    }
    return url === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 });
  }) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

const product = { name: "fake.levels", column: "call_wall", label: "Call wall" };
const tool = { table: "t1", column: "rank", label: "Momentum · Rank" };
const watch = (more: Partial<Watch>): Watch => ({
  id: "w1", symbol: "equity:AAPL", when: "crosses", price: null, upper: null, trigger: "every", expires_utc: null, message: "", name: null,
  notify: { toast: true, sound: false, sound_secs: 0, schedule: "24/7" }, state: "active", added_utc: 0, fires: [], fired: null, spot: 5000,
  source: null, refused: null, interval: "5m", ...more,
});

async function saved(row: Watch) {
  posts.length = 0;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(AlertDialog))));
  await act(async () => openAlert({ deskId: "d", symbol: row.symbol, price: 5000, digits: 2, step: 0.01, watch: row }));
  const shown = { source: at("alert.source")?.textContent, kind: at("alert.kind")?.textContent, kindInput: at("alert.price") !== null, session: at("alert.session") !== null };
  await act(async () => at("alert.ok")!.click());
  await until(() => posts.length > 0);
  await act(async () => root.unmount());
  return { shown, post: posts[0]! };
}

test("a product bound is a fixed row, and Save posts it unchanged", async () => {
  const { shown, post } = await saved(watch({ of: "price", price: { product } }));
  expect(shown).toEqual({ source: "Price", kind: "Call wall", kindInput: false, session: true });
  expect(post.path).toBe("desk/d/watches/edit");
  expect(post.body.price).toEqual({ product });
  expect(post.body.interval).toBe("5m");
});

test("a tool source is a fixed row beside its number, and Save posts it unchanged", async () => {
  const { shown, post } = await saved(watch({ of: { tool }, when: "below", price: 3 }));
  expect(shown).toEqual({ source: "Momentum · Rank", kind: "Value", kindInput: true, session: false });
  expect(post.body.of).toEqual({ tool });
  expect(post.body.price).toBe(3);
  expect("interval" in post.body).toBe(false);
});
