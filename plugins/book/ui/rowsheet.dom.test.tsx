// The phone's ⋯ sheet holds the row's own menu: the window's right-click items for the same row, and its acts are the
// pane's (Close position opens the pane's Confirm).
import { afterEach, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import { turn } from "@taji/kit/test/until";

registerDom();
let compact = false;
window.matchMedia = ((media: string) => ({ media, matches: compact && media.includes("max-width"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
// happy-dom has no visual viewport, which the open sheet follows.
Object.defineProperty(globalThis, "visualViewport", { value: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }), configurable: true });
// Every read the test does not seed stays pending.
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { live, sent, watchPositions } = await import("@taji/plugin/test");
const { setTab } = await import("./panel");
const { default: Trading } = await import("./Trading");

const ACCOUNT = "alpaca_paper_1";
const LINK = { vault: { state: "unlocked" }, accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, alias: "", tail: "1", state: "bound", bound: true, approved: true, kind: "paper", reason: null, classes: ["equity"] }], venues: {} };
const ROW = { account: ACCOUNT, symbol: "AAPL", item: "equity:AAPL", net: "100", basis: "182.10", mark: "185.22", unrealized: "312.00", day_pnl: "312.00", pct: "1.71", ticks: "312", pnl_per_point: "100", tick: "0.01", as_of: null, liveness: "live", unconfirmed: false };
// Drains the microtask that unsubscribes a stopped stream.

let cleanup: (() => Promise<void>)[] = [];
afterEach(async () => {
  for (const one of cleanup.splice(0).reverse()) await one();
  document.body.innerHTML = "";
});

/** The pane on Positions over AAPL long 100, as the window (`compact` false) or the phone draws it. */
async function pane(onPhone: boolean): Promise<HTMLElement> {
  compact = onPhone;
  setTab("d1/1", "positions");
  const stop = watchPositions(ACCOUNT);
  await until(() => sent.some((one) => one.product === "positions"));
  const ask = sent.find((one) => one.product === "positions")!;
  live().frame({ type: "rows", id: ask.id, view: "positions", rows: [{ id: `${ACCOUNT}/AAPL`, body: ROW }] });
  sent.length = 0;
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "link"], LINK);
  client.setQueryData(["read", "ui"], { stage: "paper" });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Trading chart={null} place="d1/1" />
      </QueryClientProvider>,
    ),
  );
  cleanup.push(async () => {
    await act(async () => root.unmount());
    stop();
    await turn();
    sent.length = 0;
  });
  return host;
}

const words = (items: Iterable<Element>) => [...items].map((item) => ({ word: item.textContent!.trim(), off: item.matches(":disabled, [data-disabled]") }));

test("the ⋯ sheet holds the window's right-click items for the same row, and Close position opens the pane's OrderConfirm", async () => {
  const wide = await pane(false);
  await act(async () => void wide.querySelector("tbody tr")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 10, clientY: 10 })));
  const menu = words(document.querySelectorAll('[data-eid="trading.rowmenu"] [role="menuitem"]'));
  expect(menu.map((item) => item.word)).toEqual(["Close position", "Reverse position", "Create new order…", "Trading settings…"]);
  await cleanup.pop()!();
  document.body.innerHTML = "";

  const phone = await pane(true);
  expect(phone.querySelector('[data-eid="trading.scope"]')).toBeNull();
  expect(phone.querySelector('[data-eid="trading.money"]')).toBeNull();
  const more = phone.querySelector<HTMLButtonElement>('[data-eid="trading.row.more"]')!;
  expect(more.getAttribute("aria-label")).toBe("AAPL actions");
  await act(async () => more.click());
  const items = document.querySelectorAll<HTMLButtonElement>('[data-eid="trading.rowsheet"] button');
  expect(words(items)).toEqual(menu);

  expect(document.querySelector('[data-eid="trading.confirm"]')).toBeNull();
  await act(async () => [...items].find((item) => item.textContent === "Close position")!.click());
  expect(document.querySelector('[data-eid="trading.confirm"]')?.textContent).toContain("Close position");
});
