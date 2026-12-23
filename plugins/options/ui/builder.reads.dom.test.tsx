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
// The payoff's read, which no test here answers.
globalThis.fetch = (() => new Promise(() => {})) as unknown as typeof fetch;
const { install, sent } = await import("@taji/plugin/test");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { PaneSource, Refused } = await import("@taji/plugin");
const { default: BuilderEditor } = await import("./BuilderEditor");
const { BASE_WHAT_IFS, optionItem, payoffPath } = await import("./legs");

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

/** The builder over a long call at `NEAR`, or no leg, its listing, which states `spot`, and that expiry read. */
async function opened({ legless = false, spot = null }: { legless?: boolean; spot?: number | null } = {}) {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["data", LISTED], { spot, expiries: EXPIRIES, rows: [], snapshot: null } satisfies ChainBody);
  client.setQueryData(["data", strikesAt(NEAR)], chain(NEAR, [95, 100, 103]));
  const posted: [string, Record<string, unknown>][] = [];
  const post = async (verb: string, body: Record<string, unknown>) => (posted.push([verb, body]), null);
  const door = { stage: "paper", account: "a", why: null, post } as unknown as Parameters<typeof BuilderEditor>[0]["door"];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const draw = (strike: string) =>
    act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <BuilderEditor underlying={ITEM} legs={legless ? [] : [leg(NEAR, strike)]} draft={null} door={door} name="Long call" description={null} onBack={() => {}} onCancelled={() => {}} />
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

test("Add position opens with no leg, at an expiry read's spot before the listing's, which overnight may be an index's last close", async () => {
  await opened({ legless: true, spot: 96 });
  await press(document.querySelector<HTMLElement>('[data-eid="options.builder.add"]')!);
  const at = () => document.querySelector('[data-eid="edit-option-positions-dialog.spot"]')?.textContent;
  await until(() => at() !== undefined);
  expect(at()).toBe("100.00");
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

/** The builder over `legs`, each path of `refusals` refused with its body, in a pane on `provider`; what it says in all. */
async function refused(legs: SpreadLeg[], refusals: Record<string, { status: number; body: object }>, provider: string | null = null) {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  for (const [path, { status, body }] of Object.entries(refusals))
    client.getQueryCache().build(client, { queryKey: [path.startsWith("get/") ? "data" : "read", path] }).setState({ status: "error", error: new Refused(path, status, body), fetchStatus: "idle" });
  if (!(LISTED in refusals)) client.setQueryData(["data", LISTED], { spot: null, expiries: EXPIRIES, rows: [], snapshot: null } satisfies ChainBody);
  const door = { stage: "paper", account: "a", why: null, post: async () => null } as unknown as Parameters<typeof BuilderEditor>[0]["door"];
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  unmount = () => act(async () => root.unmount());
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <PaneSource value={{ deskId: "d", paneId: 1, product: "chains", provider }}>
          <BuilderEditor underlying={ITEM} legs={legs} draft={null} door={door} name="Long call" description={null} onBack={() => {}} onCancelled={() => {}} />
        </PaneSource>
      </QueryClientProvider>,
    ),
  );
  return [...document.querySelectorAll(".ox-said")].map((one) => one.textContent);
}
const NOT_SERVED = { status: 501, body: { error: "not_served", reason: "no provider serves XYZ's chain" } };
const NOT_SERVED_SAID = "501 · not_served: no provider serves XYZ's chain";

test("a refused chain read is said in the builder in the kernel's words: the listing's with no leg, else a leg's expiry's", async () => {
  expect(await refused([], { [LISTED]: NOT_SERVED })).toEqual([NOT_SERVED_SAID]);
  expect(said()).toBe(NOT_SERVED_SAID);
  await unmount();
  document.body.innerHTML = "";
  // The socket's refusal of a one-symbol read names it under `missing`.
  const missing = { status: 501, body: { missing: [{ symbol: ITEM, status: 501, error: NOT_SERVED.body }] } };
  expect(await refused([leg(NEAR, "103")], { [strikesAt(NEAR)]: missing })).toEqual([NOT_SERVED_SAID]);
});

test("the chain's refusal is said once where the payoff's line says it, and not where the pane says its pin is unlinked", async () => {
  const legs = [leg(NEAR, "103")];
  const payoff = payoffPath(legs, new Set(), null, null, BASE_WHAT_IFS, null)!;
  expect(await refused(legs, { [LISTED]: NOT_SERVED, [payoff]: NOT_SERVED })).toEqual([NOT_SERVED_SAID]);
  await unmount();
  document.body.innerHTML = "";
  const unlinked = { status: 422, body: { error: "not_linked", reason: "far is not linked; run taji-link" } };
  expect(await refused([], { [`${LISTED}&provider=far`]: unlinked }, "far")).toEqual([]);
  await unmount();
  document.body.innerHTML = "";
  expect(await refused([], { [`${LISTED}&provider=far`]: NOT_SERVED }, "far")).toEqual([NOT_SERVED_SAID]);
});
