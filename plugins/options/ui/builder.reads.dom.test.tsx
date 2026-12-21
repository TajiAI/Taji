// What the Strategy builder reads: the listing, then one expiry's strikes at a time, never the whole chain.
import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { press, registerDom, until } from "@taji/kit/test/dom";
import type { SpreadLeg } from "@taji/kit/trade/ticket";
import type { ChainBody, ChainRow } from "@taji/plugin";

registerDom();
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
const { install, sent } = await import("@taji/plugin/test");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: BuilderEditor } = await import("./BuilderEditor");
const { optionItem } = await import("./legs");

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  unmount = async () => {};
  document.body.innerHTML = "";
  sent.length = 0;
});

const ITEM = "equity:XYZ";
const [NEAR, FAR] = ["2026-11-20", "2026-12-18"];
const EXPIRIES = [NEAR, FAR].map((expiry, i) => ({ expiry, root: "XYZ", dte: 3 + 28 * i, atm_strike: "100" }));
const LISTED = `get/chains?symbols=${encodeURIComponent(ITEM)}&strikes=0`;
const strikesAt = (expiry: string) => `get/chains?symbols=${encodeURIComponent(ITEM)}&expiry=${expiry}&root=XYZ&strikes=all`;
const chain = (expiry: string, strikes: number[]): ChainBody => ({
  spot: 100,
  expiries: EXPIRIES,
  snapshot: 1,
  rows: strikes.flatMap((strike) => ["call", "put"].map((right) => ({ contract: `${expiry} ${right} ${strike}`, root: "XYZ", expiry, strike: String(strike), right, computed: [] }) as unknown as ChainRow)),
});
const leg = (expiry: string, strike: string): SpreadLeg => ({ instrument: optionItem({ root: "XYZ", expiry, strike, right: "Call" }), side: "Buy", ratio: 1 });

/** The builder over a long call at `NEAR`, its listing and that expiry read. */
async function opened() {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["data", LISTED], { spot: null, expiries: EXPIRIES, rows: [], snapshot: null } satisfies ChainBody);
  client.setQueryData(["data", strikesAt(NEAR)], chain(NEAR, [95, 100, 103]));
  const posted: [string, Record<string, unknown>][] = [];
  const post = async (verb: string, body: Record<string, unknown>) => (posted.push([verb, body]), null);
  const door = { stage: "paper", account: "a", why: null, post } as unknown as Parameters<typeof BuilderEditor>[0]["door"];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const draw = (strike: string) =>
    act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <BuilderEditor underlying={ITEM} legs={[leg(NEAR, strike)]} draft={null} door={door} name="Long call" description={null} onBack={() => {}} onCancelled={() => {}} />
        </QueryClientProvider>,
      ),
    );
  await draw("103");
  unmount = () => act(async () => root.unmount());
  const reads = () => client.getQueryCache().getAll().map((one) => String(one.queryKey[1])).filter((path) => path.startsWith("get/chains")).sort();
  const lands = (strikes: number[]) => act(async () => void client.setQueryData(["data", strikesAt(FAR)], chain(FAR, strikes)));
  return { draw, lands, posted, reads };
}

const said = () => document.querySelector('[data-eid="options.builder.said"]')?.textContent;
/** Picks `FAR` in the leg's Expiration. */
async function picksFar() {
  await press(document.querySelector<HTMLElement>('[aria-label="Expiration"]')!);
  const option = () => [...document.querySelectorAll<HTMLElement>('[role="option"]')].find((one) => one.textContent?.includes("Dec 18"));
  await until(() => option() !== undefined);
  await press(option()!);
}

test("the builder reads its legs' expiry alone, and Add position the one its strip picks", async () => {
  const { lands, reads } = await opened();
  expect(reads()).toEqual([strikesAt(NEAR), LISTED].sort());
  await press(document.querySelector<HTMLElement>('[data-eid="options.builder.add"]')!);
  const rows = () => [...document.querySelectorAll<HTMLElement>(".ob-add-row[data-strike]")].map((one) => one.dataset.strike);
  await until(() => rows().length > 0);
  expect(rows()).toEqual(["95", "100", "103"]);
  await press(document.querySelector<HTMLElement>(`[data-expiry="${FAR}"]`)!);
  expect(reads()).toEqual([strikesAt(NEAR), strikesAt(FAR), LISTED].sort());
  expect(rows()).toEqual([]);
  expect(document.querySelector('[data-eid="edit-option-positions-dialog.reading"]')?.textContent).toContain("Loading Dec 18");
  await lands([90, 110]);
  await until(() => rows().length > 0);
  expect(rows()).toEqual(["90", "110"]);
});

test("a picked expiration waits for its strikes, then moves the leg to the nearest", async () => {
  const { lands, posted } = await opened();
  await picksFar();
  expect(said()).toContain("Loading Dec 18");
  expect(posted).toEqual([]);
  await lands([90, 104, 110]);
  await until(() => posted.length > 0);
  expect(posted).toEqual([["edit", { rev: undefined, legs: [leg(FAR, "104")] }]]);
  expect(said()).toBeUndefined();
});

test("a draft that moved while its picked expiration was read is left as it is, saying so", async () => {
  const { draw, lands, posted } = await opened();
  await picksFar();
  await draw("95");
  await lands([90, 104]);
  await until(() => !said()?.startsWith("Loading"));
  expect(said()).toBe("Not sent: the draft changed while Expiration was open");
  expect(posted).toEqual([]);
});
