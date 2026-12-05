import { registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";

registerDom("http://localhost/app/");

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Trading, bookTabs } = await import("../../plugins/book/ui/Trading");
const { setScope, setTab } = await import("../../plugins/book/ui/panel");
const { Month } = await import("../../plugins/chart/ui/BottomBar");
const { default: Options } = await import("../../plugins/options/ui/Options");
const { default: Article } = await import("@taji/kit/ui/Article");

const realFetch = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});

const roots: ReturnType<typeof createRoot>[] = [];
const boxes: HTMLElement[] = [];
afterEach(async () => {
  for (const r of roots.splice(0)) await act(async () => r.unmount());
  for (const b of boxes.splice(0)) b.remove();
  setTab("d1/1", "positions");
});

const LINK = { vault: { state: "unlocked" }, accounts: [], venues: {} } as never;

test("the book tabs fold by the panel's width where each stops fitting: Analytics under 755, Trade history under 708, Activity log under 585, and on to one tab under 250 so the bar never runs past the panel", () => {
  const count = (w: number) => bookTabs(w, "positions").shown.length;
  expect([755, 754, 708, 707, 585, 584, 490, 489, 370, 369, 250, 249].map(count)).toEqual([7, 6, 6, 5, 5, 4, 4, 3, 3, 2, 2, 1]);
});

test("Trading in a 700px panel renders only shown tabs and keeps a visible tab at tabIndex=0 when Analytics is picked", async () => {
  setScope("d1/1", "everything");
  setTab("d1/1", "analytics");
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link"], LINK);
  client.setQueryData(["read", "ui"], { stage: "paper" });
  const win = document.createElement("div");
  win.className = "win";
  document.body.appendChild(win);
  boxes.push(win);
  const root = createRoot(win);
  roots.push(root);
  // happy-dom lays nothing out: the panel (`.tp`) measures 700 for the first render's width read.
  Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get(this: HTMLElement) { return this.classList.contains("tp") ? 700 : 0; } });
  try {
    await act(async () => {
      root.render(createElement(QueryClientProvider, { client }, createElement(Trading, { chart: null, place: "d1/1" })));
    });
  } finally {
    delete (HTMLElement.prototype as { clientWidth?: number }).clientWidth;
  }
  await act(async () => void (await new Promise((done) => setTimeout(done, 50))));

  const tabs = [...win.querySelectorAll<HTMLElement>('[role="tab"]')];
  expect(tabs.length).toBe(5);
  expect(tabs.some((t) => t.dataset.tab === "analytics")).toBe(true);
  const stops = tabs.filter((t) => t.getAttribute("tabindex") === "0");
  expect(stops.length).toBe(1);
  expect(stops[0]?.dataset.tab).toBe("analytics");
});

test("BottomBar Month in range mode marks days with aria-pressed=true and emits no aria-current", async () => {
  const host = document.createElement("div");
  document.body.appendChild(host);
  boxes.push(host);
  const root = createRoot(host);
  roots.push(root);
  await act(async () => {
    root.render(
      createElement(Month, {
        month: "2026-11",
        setMonth: () => {},
        today: "2026-11-17",
        from: "2026-11-10",
        to: "2026-11-12",
        pick: () => {},
      }),
    );
  });

  expect(host.querySelectorAll("[aria-current]").length).toBe(0);
  expect(host.querySelectorAll('.gd-day[aria-pressed="true"]').length).toBe(3);
});

test("The Option chain pane is a named region", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const host = document.createElement("div");
  document.body.appendChild(host);
  boxes.push(host);
  const root = createRoot(host);
  roots.push(root);
  await act(async () => root.render(createElement(QueryClientProvider, { client }, createElement(Options, { deskId: null, chart: null, place: "", paneId: 1, active: true, maximized: false, onMaximize: null, linked: false }))));
  expect(host.querySelector('[role="region"][aria-label="Options"]')).not.toBeNull();
});

test("The Option chain pane's modes are Tabs picked manually: the arrows move focus, picking one shows its mode", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const host = document.createElement("div");
  document.body.appendChild(host);
  boxes.push(host);
  const root = createRoot(host);
  roots.push(root);
  await act(async () => {
    root.render(createElement(QueryClientProvider, { client }, createElement(Options, { deskId: null, chart: null, place: "", paneId: 1, active: true, maximized: false, onMaximize: null, linked: false })));
  });
  expect(host.querySelector('[role="tablist"]')?.getAttribute("aria-label")).toBe("Options mode");
  const tabs = () => [...host.querySelectorAll<HTMLElement>('[role="tab"]')];
  const selected = () => tabs().filter((one) => one.getAttribute("aria-selected") === "true").map((one) => one.dataset.eid);
  expect(tabs().length).toBe(5);
  expect(selected()).toEqual(["options.mode.chain"]);
  await act(async () => tabs()[0]!.focus());
  await act(async () => void document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true })));
  expect(document.activeElement).toBe(tabs()[1]!);
  expect(selected()).toEqual(["options.mode.chain"]);
  // A button's Enter and Space are its click; happy-dom does not synthesize one.
  await act(async () => (document.activeElement as HTMLElement).click());
  expect(selected()).toEqual(["options.mode.builder"]);
});

test("Article renders its breadcrumb separator as aria-hidden", async () => {
  const host = document.createElement("div");
  document.body.appendChild(host);
  boxes.push(host);
  const root = createRoot(host);
  roots.push(root);
  await act(async () => {
    root.render(
      createElement(Article, {
        rows: [{ id: "1", headline: "Headline", provider: "Reuters", at: 1_700_000_000_000, symbols: [], author: null, body: ["Para"] }],
        at: 0,
        onAt: () => {},
      }),
    );
  });
  const sep = [...document.querySelectorAll(".nw-crumb > span")].find((el) => el.textContent === "/");
  expect(sep?.getAttribute("aria-hidden")).toBe("true");
});
