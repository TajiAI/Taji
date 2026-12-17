import { afterEach, beforeEach, expect, test } from "bun:test";
import { press, registerDom } from "@taji/kit/test/dom";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import panels from "../../../engine/crates/taji/tests/fixtures/wire/data-panels.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";
import type { components } from "@taji/wire";

registerDom("http://localhost/app/");
const posts: { url: string; body: unknown }[] = [];
const STOPPED: components["schemas"]["StrategyStopped"] = {
  key: "seat:desk-1/trend/orb",
  state: "held",
  holder: "person",
  reason: "halted by you",
  positions: [],
  working: [],
  cancelled: [{ intent: "i-1", outcome: "canceled", reason: null }],
  left: [{ intent: "i-2", why: "an exit pair over its position" }],
};
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method !== "POST") return new Promise<Response>(() => {});
  posts.push({ url, body: JSON.parse(String(init.body)) });
  return Promise.resolve(new Response(JSON.stringify(STOPPED), { status: 200 }));
}) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const ProviderPage = (await import("./Provider")).default;
const { hold } = await import("@taji/plugin/state/settings");

type Strategy = components["schemas"]["Strategy"];
const row = (name: string, patch: Partial<Strategy> = {}): Strategy => ({
  key: `seat:desk-1/trend/${name}`,
  desk: "desk-1",
  plugin: "trend",
  name,
  account: "alpaca_paper_0000",
  side: "paper",
  runner: "process",
  state: "armed",
  holds: { person: null, agent: null, source: null, kernel: null },
  conditions: [],
  by_hand: false,
  caps: { notional_cap: "1000", max_contracts: "10", max_future_contracts: "0", max_intents_per_minute: 2, max_ref_price_age_ms: 5000, position_limits: {} },
  orders: { classes: ["equity"], kinds: ["market", "limit"], reprice: false },
  capital_usd: "2500",
  expires: null,
  program_digest: null,
  armed_at: "2026-12-15T14:00:00Z",
  plugin_live: null,
  ...patch,
});
const ARMED = row("orb");
const HELD = row("gap", { state: "held", holds: { person: null, agent: null, source: null, kernel: "its plugin crashed" }, conditions: ["crashed"] });
const PROPOSED = row("fade", { state: "proposed", armed_at: null });

let host: HTMLElement | null = null;
let mounted: ReturnType<typeof createRoot> | null = null;
beforeEach(() => void (posts.length = 0));
afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  host?.remove();
  mounted = host = null;
  location.hash = "";
});

async function page(strategies: Strategy[]) {
  const accounts = linked.accounts.map((one) => (one.brokerage === "alpaca" ? { ...one, strategies } : one));
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], root.plugins);
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <ProviderPage provider="alpaca" kind="venue" link={{ ...linked, accounts } as unknown as LinkNode} node={coverage as never} panels={panels as never} onBack={() => {}} onMatrix={() => {}} />
      </QueryClientProvider>,
    ),
  );
}
const auto = (name: string) => host!.querySelector<HTMLElement>(`[data-eid="prov.page.auto.desk-1/trend/${name}"]`)!;
const actsOf = (name: string) => [...auto(name).querySelectorAll<HTMLElement>("button")].map((el) => el.textContent);

test("an_account_row_draws_its_strategies", async () => {
  await page([ARMED, HELD, PROPOSED]);
  expect(host!.querySelector('[data-eid="prov.page.autos.alpaca_paper_0000"]')).not.toBeNull();
  expect(auto("orb").textContent).toContain("Armed · $2,500 capital · at most $1,000 an order, 2 orders a minute");
  expect(actsOf("orb")).toEqual(["Halt", "Disarm"]);
  expect(auto("gap").querySelector('[data-eid="prov.page.auto.held"]')!.textContent).toBe("Taji: its plugin crashed");
  expect(auto("gap").querySelector('[data-eid="prov.page.auto.conditions"]')!.textContent).toBe("Conditions: crashed");
  expect(actsOf("gap")).toEqual(["Resume", "Disarm"]);
  expect(actsOf("fade")).toEqual(["Arm"]);
});

test("halt_posts_halt", async () => {
  await page([ARMED]);
  await press(auto("orb").querySelector<HTMLElement>('[data-eid="prov.page.auto.halt"]')!);
  expect(posts).toEqual([{ url: "/verb/strategies/desk-1/trend/orb/halt", body: {} }]);
  expect(auto("orb").querySelector('[data-eid="prov.page.auto.said"]')!.textContent).toBe(
    "Halted. Cancelled i-1 canceled. Left working i-2 (an exit pair over its position).",
  );
});

test("the_phone_draws_arm_and_resume", async () => {
  const happy = (window as unknown as { happyDOM: { setURL(url: string): void } }).happyDOM;
  happy.setURL("https://taji.example.ts.net/app/");
  try {
    await page([ARMED, HELD, PROPOSED]);
    expect(actsOf("orb")).toEqual(["Halt", "Disarm"]);
    expect(actsOf("gap")).toEqual(["Resume", "Disarm"]);
    expect(actsOf("fade")).toEqual(["Arm"]);
  } finally {
    happy.setURL("http://localhost/app/");
  }
});

test("a_live_row_is_marked_live", async () => {
  await page([ARMED, row("live", { side: "live" })]);
  expect(auto("live").querySelector('[data-eid="prov.page.auto.live"]')!.textContent).toBe("LIVE");
  expect(auto("orb").querySelector('[data-eid="prov.page.auto.live"]')).toBeNull();
});

test("resume and arm open the sheet on the row's target, posting nothing", async () => {
  await page([HELD, PROPOSED]);
  await press(auto("gap").querySelector<HTMLElement>('[data-eid="prov.page.auto.resume"]')!);
  expect(Object.fromEntries(new URLSearchParams(location.hash.slice(1)))).toEqual({ form: "resume", target: "desk-1/trend/gap" });
  await press(auto("fade").querySelector<HTMLElement>('[data-eid="prov.page.auto.arm"]')!);
  expect(Object.fromEntries(new URLSearchParams(location.hash.slice(1)))).toEqual({ form: "arm", target: "desk-1/trend/fade" });
  expect(posts).toEqual([]);
});

test("an armed or held row's switch starts the agent on Taji's hold, keyed by its path, the other keys kept", async () => {
  const KEY = "taji.agent.wakes";
  await act(async () => hold(KEY, { plugins: ["levels"], strategies: ["desk-1/trend/zzz"] }));
  try {
    await page([ARMED, HELD, PROPOSED]);
    const wake = (name: string) => auto(name).querySelector<HTMLElement>('[data-eid="strategy.wake"]');
    // Pressed by its caption: Happy DOM re-dispatches a click on the track to the label's control, toggling it twice.
    const caption = (name: string) => wake(name)!.closest("label")!.lastElementChild as HTMLElement;
    expect(wake("fade")).toBeNull();
    expect(wake("gap")!.getAttribute("aria-checked")).toBe("false");
    await press(caption("orb"));
    expect(posts.at(-1)).toEqual({ url: "/verb/ui/settings/set", body: { key: KEY, value: { plugins: ["levels"], strategies: ["desk-1/trend/orb", "desk-1/trend/zzz"] } } });
    expect(wake("orb")!.getAttribute("aria-checked")).toBe("true");
    await press(caption("orb"));
    expect(posts.at(-1)).toEqual({ url: "/verb/ui/settings/set", body: { key: KEY, value: { plugins: ["levels"], strategies: ["desk-1/trend/zzz"] } } });
  } finally {
    await act(async () => hold(KEY, null));
  }
});
