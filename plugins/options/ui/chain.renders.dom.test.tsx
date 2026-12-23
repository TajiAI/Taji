// What a frame costs the chain: a render of only the rows whose contracts it moved, and nothing for a closed expiry.
import { afterEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom, until } from "@taji/kit/test/dom";
import { mockModule } from "@taji/kit/test/mockModule";
import type { ChainBody, ChainRow } from "@taji/plugin";

registerDom();
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

/** Rows and expiries drawn: a row's render writes its strike once, an expiry's its weekday. */
const seen = { rows: [] as number[], expiries: [] as string[] };
await mockModule<typeof import("./model")>(Bun.resolveSync("./model", import.meta.dir), (real) => ({
  strikeText: (n: number) => (seen.rows.push(n), real.strikeText(n)),
  weekday: (d: string) => (seen.expiries.push(d), real.weekday(d)),
}));
const { chainsArrow, dayQuotesArrow, install, live, sent } = await import("@taji/plugin/test");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: ChainMode } = await import("./ChainMode");

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  unmount = async () => {};
  document.body.innerHTML = "";
  sent.length = 0;
});

const ITEM = "equity:SPY";
const [OPEN, SHUT] = ["2026-11-20", "2026-11-27"];
const EXPIRIES = [OPEN, SHUT].map((expiry, i) => ({ expiry, root: "SPY", dte: 3 + 7 * i, atm_strike: "600" }));
const row = (expiry: string, strike: number, right: "call" | "put") =>
  ({ contract: `${expiry} ${right} ${strike}`, root: "SPY", expiry, strike: String(strike), right, listed: true, bid: "1.10", ask: "1.20", std_dev: "0.02", computed: [] }) as unknown as ChainRow;

/** The pane on SPY, its first expiry open and its second read but closed. */
async function mounted() {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  const symbols = encodeURIComponent(ITEM);
  client.setQueryData(["data", `get/chains?symbols=${symbols}&strikes=0`], { spot: 600.2, expiries: EXPIRIES, rows: [], snapshot: null } satisfies ChainBody);
  for (const expiry of [OPEN, SHUT]) {
    const rows = [598, 599, 600, 601, 602].flatMap((strike) => [row(expiry, strike, "call"), row(expiry, strike, "put")]);
    client.setQueryData(["data", `get/chains?symbols=${symbols}&expiry=${expiry}&root=SPY`], { spot: 600.2, expiries: EXPIRIES, rows, provider: "alpaca", snapshot: 1 } satisfies ChainBody);
  }
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <ChainMode underlying={ITEM} onUnderlying={() => {}} />
      </QueryClientProvider>,
    ),
  );
  await until(() => document.querySelectorAll(".ox-row").length === 5);
  unmount = () => act(async () => root.unmount());
  seen.rows.length = seen.expiries.length = 0;
}

const stream = (product: string) => sent.findLast((one) => one.type === "stream" && one.product === product)!.id;
const tick = (strike: number, bid: string) =>
  act(async () => {
    const moved = { contract: `${OPEN} call ${strike}`, root: "SPY", expiry: OPEN, strike: String(strike), right: "Call", bid };
    live().frame({ type: "rows", id: stream("chains"), history: false }, chainsArrow({ parts: [{ symbol: ITEM, rows: { rows: [moved] } }] }));
  });
const spot = (last: string) =>
  act(async () =>
    live().frame(
      { type: "rows", id: stream("quotes"), history: false },
      dayQuotesArrow([{ symbol: "SPY", last, last_ts: 1, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null }]),
    ),
  );

test("one contract's frame renders its one row, and no closed expiry", async () => {
  await mounted();
  await tick(601, "1.25");
  expect(document.querySelector(`[data-occ="${OPEN} call 601"]`)?.textContent).toBe("$1.25");
  expect([seen.rows, seen.expiries]).toEqual([[601], [OPEN]]);
  // A second contract's frame leaves the first's row, whose streamed figures stand.
  await tick(599, "3.00");
  expect([seen.rows, seen.expiries]).toEqual([[601, 599], [OPEN, OPEN]]);
});

test("a quote of the underlying renders only the rows whose shading it turns", async () => {
  await mounted();
  await spot("600.60");
  expect([seen.rows, seen.expiries]).toEqual([[], [OPEN]]);
  await spot("601.50");
  expect(seen.rows).toEqual([601]);
});

test("the long tables lay out and paint only the rows in view", () => {
  const css = (file: string) => readFileSync(join(import.meta.dir, file), "utf8");
  expect(css("chain.css")).toMatch(/\.ox-row\{[^}]*height:40px;content-visibility:auto/);
  expect(css("strategy.css")).toContain(".ob-add-row:not(.head){content-visibility:auto}");
});
