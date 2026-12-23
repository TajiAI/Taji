import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { setProviders } from "@taji/kit/link/forms";
import { answered, registerDom, until } from "@taji/kit/test/dom";
import { chainsArrow, dayQuotesArrow, install, live, sent } from "@taji/plugin/test";
import { Refused, type ChainBody, type ChainRow } from "@taji/plugin";
import ChainMode from "./ChainMode";

registerDom();
const watchers: (() => void)[] = [];
globalThis.ResizeObserver = class {
  constructor(cb: ResizeObserverCallback) {
    watchers.push(() => cb([], this as unknown as ResizeObserver));
  }
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const roots: ReturnType<typeof createRoot>[] = [];
afterEach(async () => {
  await act(async () => roots.splice(0).forEach((root) => root.unmount()));
  watchers.length = 0;
  sent.length = 0;
  document.body.innerHTML = "";
});

const ITEM = "equity:SPY";
const occ = (strike: number, right: "call" | "put") => `SPY261120${right === "call" ? "C" : "P"}${strike}`;
const row = (strike: number, right: "call" | "put") =>
  ({ contract: occ(strike, right), root: "SPY", expiry: "2026-11-20", strike: String(strike), right, listed: true, bid: "1.10", ask: "1.20", last: "1.15", delta: "0.5", iv: "0.2", volume: 10, open_interest: 100, computed: [] }) as unknown as ChainRow;
const EXPIRY = { expiry: "2026-11-20", root: "SPY", dte: 3, atm_strike: "602" };
const SNAPSHOT = Date.parse("2026-11-17T19:45:00Z");

async function shown(held: ChainRow[] = [], { listed = 600, ...fed }: Partial<Pick<ChainBody, "feed" | "provider" | "delay_s" | "spot">> & { listed?: number } = {}) {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  const symbols = encodeURIComponent(ITEM);
  client.setQueryData(["data", `get/chains?symbols=${symbols}&strikes=0`], { spot: listed, expiries: [EXPIRY], rows: [], snapshot: null } satisfies ChainBody);
  const rows = [...[599, 600, 601].flatMap((strike) => [row(strike, "call"), row(strike, "put")]), ...held];
  client.setQueryData(["data", `get/chains?symbols=${symbols}&expiry=2026-11-20&root=SPY`], { spot: 600, expiries: [EXPIRY], rows, snapshot: SNAPSHOT, ...fed } satisfies ChainBody);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <ChainMode underlying={ITEM} onUnderlying={() => {}} />
      </QueryClientProvider>,
    ),
  );
  await until(() => host.querySelector('.ox-row') !== null);
  return host;
}

test("a listing no source serves is the pane's empty state: the kernel's reason and the providers to link", async () => {
  install();
  // As the page's client: a read refused is answered, not retried.
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, retry: false } } });
  const refused = new Refused("get/chains", 501, { error: "not_served", product: "chains", reason: "yahoo is not running: no Python" });
  client.getQueryCache().build(client, { queryKey: ["data", `get/chains?symbols=${encodeURIComponent(ITEM)}&strikes=0`] }).setState({ status: "error", error: refused, fetchStatus: "idle" });
  client.setQueryData(["read", "data/coverage/option"], { rows: [{ product: "chains", extend: [{ link: "alpaca" }, { link: "schwab" }] }] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <ChainMode underlying={ITEM} onUnderlying={() => {}} />
      </QueryClientProvider>,
    ),
  );
  // The pane's reads have no wire here: their refusals land after the render, inside `answered`'s acts.
  await answered(client);
  const said = host.querySelector('[data-eid="options.unserved"]')?.textContent;
  expect(said).toContain("The option chain is not served by your linked providers");
  expect(said).toContain("Yahoo is not running: no Python");
  expect(said).toMatch(/Served by: alpaca, schwab/i);
});

test("overflowing, only the chain header's two sides are keyboard stops; a row's sides stay plain however many rows", async () => {
  const host = await shown();
  const sides = [...host.querySelectorAll<HTMLElement>(".ox-sx")];
  expect(sides).toHaveLength(2 + 6);
  for (const side of sides) for (const [key, value] of Object.entries({ clientWidth: 200, scrollWidth: 300, clientHeight: 40, scrollHeight: 40 })) Object.defineProperty(side, key, { configurable: true, value });
  await act(async () => watchers.forEach((fire) => fire()));
  const stops = (within: string) => [...host.querySelectorAll<HTMLElement>(`${within} .ox-sx`)].map((side) => side.getAttribute("aria-label"));
  expect(stops(".ox-h2")).toEqual(["Calls", "Puts"]);
  for (const side of host.querySelectorAll<HTMLElement>(".ox-row .ox-sx")) {
    expect(side.hasAttribute("tabindex")).toBe(false);
    expect(side.hasAttribute("role")).toBe(false);
  }
});

test("a horizontal wheel over a row scrolls the header's side, a vertical one does not", async () => {
  const host = await shown();
  const head = host.querySelector<HTMLElement>(".ox-h2 .ox-sx")!;
  const row = host.querySelector<HTMLElement>(".ox-row")!;
  row.dispatchEvent(new WheelEvent("wheel", { deltaX: 5, deltaY: 40, bubbles: true }));
  expect(head.scrollLeft).toBe(0);
  row.dispatchEvent(new WheelEvent("wheel", { deltaX: 40, deltaY: 5, bubbles: true }));
  expect(head.scrollLeft).toBe(40);
});

test("the chain states when its read expiries stood and offers a refresh", async () => {
  const host = await shown();
  expect(host.querySelector('[data-eid="options.asof"]')?.textContent).toBe("As of Tue, Nov 17 · 2:45 PM");
  expect(host.querySelector('[data-eid="options.refresh"]')?.getAttribute("aria-label")).toBe("Refresh chain");
});

const source = (host: HTMLElement) => host.querySelector<HTMLElement>('[data-eid="options.source"]');
const again = async () => {
  await act(async () => roots.splice(0).forEach((root) => root.unmount()));
  document.body.innerHTML = "";
};

test("the head names a live chain's provider once and no lateness; a delayed one adds the kernel's minutes, before the time it stood", async () => {
  setProviders([{ id: "one", name: "One Data" }]);
  try {
    const live = await shown([], { provider: "one" });
    expect(source(live)?.textContent).toBe("One Data");
    expect(live.querySelectorAll('[data-eid="options.source"]')).toHaveLength(1);
    await again();
    const late = await shown([], { feed: "delayed", provider: "one", delay_s: 900 });
    expect(source(late)?.textContent).toBe("One DataD· Delayed 15m");
    expect(source(late)?.nextElementSibling?.getAttribute("data-eid")).toBe("options.asof");
    await again();
    expect(source(await shown())).toBeNull();
  } finally {
    await again();
    setProviders([]);
  }
});

test("a computed greek's cell says Taji worked it out and the head names Taji; a stated one and an undrawn figure do not", async () => {
  const theo = { ...row(602, "call"), computed: ["theo", "breakeven"] } as ChainRow;
  const stated = await shown([theo], { provider: "one" });
  expect(source(stated)?.textContent).toBe("one");
  await again();
  const host = await shown([{ ...row(602, "call"), computed: ["delta"] } as ChainRow], { provider: "one" });
  const tip = (id: string) => host.querySelector<HTMLElement>(`[data-strike="602"] [data-eid="options.cell.call.${id}"]`)!.dataset.tip;
  expect([tip("delta"), tip("iv")]).toEqual(["Worked out by Taji", undefined]);
  expect(source(host)?.textContent).toBe("one and Taji");
});

test("an expiry's implied move Taji worked out says so in its tip; a stated one does not", async () => {
  const tip = async (computed: string[]) => {
    const host = await shown([{ ...row(602, "call"), std_dev: "0.02", computed } as ChainRow]);
    return host.querySelector<HTMLElement>(".ox-exp [data-tip]")!.dataset.tip;
  };
  expect(await tip([])).toBe("The move implied by expiry, one standard deviation");
  await again();
  expect(await tip(["std_dev"])).toBe("The move implied by expiry, one standard deviation\nWorked out by Taji");
});

test("a streamed greek is its provider's; one the stream leaves out stays Taji's", async () => {
  const host = await shown([{ ...row(602, "call"), computed: ["delta", "iv"] } as ChainRow], { provider: "one" });
  const tip = (id: string) => host.querySelector<HTMLElement>(`[data-strike="602"] [data-eid="options.cell.call.${id}"]`)!.dataset.tip;
  await frame({ type: "rows", history: false }, [{ contract: occ(602, "call"), root: "SPY", expiry: "2026-11-20", strike: "602", right: "Call", delta: "0.41" }]);
  expect([tip("delta"), tip("iv")]).toEqual([undefined, "Worked out by Taji"]);
});

/** Every row's cells by strike and column, as shown. */
const cells = (host: HTMLElement) =>
  Object.fromEntries([...host.querySelectorAll<HTMLElement>(".ox-row [data-eid^='options.cell.']")].map((cell) => [`${cell.closest<HTMLElement>(".ox-row")!.dataset.strike} ${cell.dataset.eid}`, cell.textContent]));
/** The expiry's `chains` stream, as the pane asked it. */
const stream = () => sent.find((one) => one.type === "stream" && one.product === "chains")!;
/** `rows` as one frame of the chain stream, taken at `at` (UTC ms), the frames' wake run. */
const frame = (header: object, rows?: Record<string, unknown>[], at?: number) =>
  act(async () => {
    live().frame({ id: stream().id, ...header }, rows && chainsArrow({ parts: [{ symbol: ITEM, fetched_at_utc: at && at / 1000, rows: { rows } }] }));
  });

/** SPY's own quote stream (alpaca's) framing `last`, traded `after` seconds past the chain's read. */
const quoted = (last: string, after = 5) =>
  act(async () => {
    const id = sent.findLast((one) => one.type === "stream" && one.product === "quotes")?.id as string;
    live().frame({ type: "rows", id, history: false }, dayQuotesArrow([{ symbol: "SPY", last, last_ts: SNAPSHOT / 1000 + after, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null }]));
  });
/** The spot in the head and on the pill, the strike the pill stands before, and each strike's shaded side. */
const money = (host: HTMLElement) => {
  const pill = host.querySelector('[data-eid="options.spot"]')!;
  return [host.querySelector(".ox-quote")?.textContent, pill.textContent, (pill.nextElementSibling as HTMLElement | null)?.dataset.strike ?? null, ...[...host.querySelectorAll<HTMLElement>(".ox-row")].map((row) => row.dataset.itm ?? null)];
};

test("the spot, its pill and the in-the-money shading follow a newer trade of the chain's own provider across a strike", async () => {
  const host = await shown([], { provider: "alpaca" });
  expect(money(host)).toEqual(["600.00", "600.00", "600", "call", null, "put"]);
  await quoted("600.75");
  expect(money(host)).toEqual(["600.75", "600.75", "601", "call", "call", "put"]);
});

test("a chain read overnight stands at the level its options imply, over its listing's and its quote's last close, until its provider trades again", async () => {
  const host = await shown([], { provider: "alpaca", spot: 599.4, listed: 600.75 });
  expect(money(host)[0]).toBe("599.40");
  await quoted("600.75", -11 * 3600);
  expect(money(host)).toEqual(["599.40", "599.40", "600", "call", "put", "put"]);
  await quoted("600.80", 6 * 3600);
  expect(money(host)[0]).toBe("600.80");
});

test("another provider's quote never moves the spot, however new", async () => {
  const host = await shown([], { feed: "delayed", provider: "yahoo", delay_s: 900 });
  await quoted("598.50", 3600);
  expect(money(host)).toEqual(["600.00", "600.00", "600", "call", null, "put"]);
});

test("a quote whose feed lapsed leaves the chain at its own spot", async () => {
  const host = await shown([], { provider: "alpaca" });
  await quoted("598.50");
  expect(money(host)[0]).toBe("598.50");
  const id = sent.findLast((one) => one.type === "stream" && one.product === "quotes")!.id as string;
  await act(async () => live().frame({ type: "status", id, symbol: "SPY", provider: "alpaca", liveness: "disconnected", error: "the feed closed" }));
  expect(money(host)[0]).toBe("600.00");
});

test("a held leg's row outside the asked strikes does not widen the stream", async () => {
  await shown([{ ...row(550, "put"), listed: false } as ChainRow]);
  expect([stream().strike_min, stream().strike_max]).toEqual(["599", "601"]);
});

test("a streamed frame moves its contract's cells in place and no other row's", async () => {
  const host = await shown();
  expect([stream().symbols, stream().expiry, stream().strike_min, stream().strike_max]).toEqual([[ITEM], "2026-11-20", "599", "601"]);
  const before = cells(host);
  await frame({ type: "rows", history: false }, [{ contract: occ(600, "call"), root: "SPY", expiry: "2026-11-20", strike: "600", right: "Call", bid: "1.25", delta: "0.55" }]);
  const after = cells(host);
  const moved = Object.keys(before).filter((key) => before[key] !== after[key]);
  expect(moved.sort()).toEqual(["600 options.cell.call.bid", "600 options.cell.call.delta"]);
  expect([after["600 options.cell.call.bid"], after["600 options.cell.call.delta"]]).toEqual(["$1.25", "0.5500"]);
});

test("the head's time advances to the newest streamed frame's", async () => {
  const host = await shown();
  const asof = () => host.querySelector('[data-eid="options.asof"]')?.textContent;
  expect(asof()).toBe("As of Tue, Nov 17 · 2:45 PM");
  await frame({ type: "rows", history: false }, [{ contract: occ(600, "call"), root: "SPY", expiry: "2026-11-20", strike: "600", right: "Call", bid: "1.25" }], SNAPSHOT + 90_000);
  expect(asof()).toBe("As of Tue, Nov 17 · 2:46 PM");
});

test("a lapsed stream leaves the snapshot showing and says so beside its time", async () => {
  const host = await shown();
  const before = cells(host);
  await frame({ type: "rows", history: false }, [{ contract: occ(600, "call"), root: "SPY", expiry: "2026-11-20", strike: "600", right: "Call", bid: "1.25" }]);
  await frame({ type: "status", symbol: "SPY", provider: "tradestation", liveness: "disconnected", error: "upstream closed" });
  expect(cells(host)).toEqual(before);
  expect(host.querySelector('[data-eid="options.asof"]')?.textContent).toBe("As of Tue, Nov 17 · 2:45 PM · Live prices lapsed (upstream closed)");
});
