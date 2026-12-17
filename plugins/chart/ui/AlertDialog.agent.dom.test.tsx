// Notifications' Start my agent: off on an alert read without it, and checked it posts `notify.agent: true`.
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

const at = <T extends HTMLElement = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);

/** The dialog opened on `row` (a new alert when absent), Start my agent checked, applied and saved: whether it read
 *  on first, the main view's words after, and the post. */
async function startingTheAgent(row?: Watch) {
  posts.length = 0;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(AlertDialog))));
  await act(async () => openAlert({ deskId: "d", symbol: "equity:AAPL", price: 5000, digits: 2, step: 0.01, ...(row ? { watch: row } : {}) }));
  await act(async () => at("alert.notify")!.click());
  const box = at<HTMLInputElement>("alert.notify.agent")!;
  const wasOn = box.checked;
  await act(async () => box.click());
  await act(async () => at("alert.apply")!.click());
  const words = at("alert.notify")!.textContent;
  await act(async () => at("alert.ok")!.click());
  await until(() => posts.length > 0);
  await act(async () => root.unmount());
  return { wasOn, words, post: posts[0]! };
}

test("a new alert's Start my agent is off, and checked it adds the alert with notify.agent", async () => {
  const { wasOn, words, post } = await startingTheAgent();
  expect(wasOn).toBe(false);
  expect(words).toBe("App, Toasts, Sound, Agent");
  expect(post.path).toBe("desk/d/watches/add");
  expect(post.body.notify).toMatchObject({ agent: true });
});

test("an alert read without agent shows it off, and checked the edit posts notify.agent", async () => {
  const row: Watch = {
    id: "w1", symbol: "equity:AAPL", when: "crosses", price: 5000, upper: null, trigger: "every", expires_utc: null, message: "", name: null,
    notify: { toast: true, sound: false, sound_secs: 0, schedule: "24/7" }, state: "active", added_utc: 0, fires: [], fired: null, spot: 5000,
    source: null, refused: null, interval: null,
  };
  const { wasOn, post } = await startingTheAgent(row);
  expect(wasOn).toBe(false);
  expect(post.path).toBe("desk/d/watches/edit");
  expect(post.body.notify).toMatchObject({ agent: true });
});
