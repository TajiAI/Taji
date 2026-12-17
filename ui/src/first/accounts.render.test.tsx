// The first run's Accounts step over the wire fixtures: the vendors with a card, brokerages then data, in the step's order,
// each its card's words and chips and one Link; a link made in the step turns Skip for now into Continue.
import { afterEach, expect, test } from "bun:test";
import { press, registerDom } from "@taji/kit/test/dom";
import coverage from "../../../engine/crates/taji/tests/fixtures/wire/data-coverage.json";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";
import cards from "../../../engine/crates/taji/tests/fixtures/wire/plugin-rows.json";
import root from "../../../engine/crates/taji/tests/fixtures/wire/root.json";
import type { LinkNode } from "@taji/plugin";

registerDom();
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { default: Accounts } = await import("./Accounts");

let mounted: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  document.body.innerHTML = "";
  mounted = null;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const rows = (panel: string) => [...document.querySelectorAll<HTMLElement>(`[data-eid="${panel}"] .cx-row`)].map((row) => row.dataset.eid!.replace("first.account.", ""));
/** The offer with only `linked` linked among the vendors a form links; the keyless sources as served. */
const keyed = new Set(forms.forms.map((form) => form.plugin));
const offer = (linked: string[]) =>
  JSON.parse(JSON.stringify(coverage), function (this: { venue?: string; provider?: string }, name, value) {
    const key = this.venue ?? this.provider ?? "";
    return name === "linked" && keyed.has(key) ? linked.includes(key) : value;
  });
const withCards = (extra: Record<string, unknown> = {}) =>
  root.plugins.map((row) => ({ ...row, card: (cards as Record<string, { card: unknown }>)[row.id]?.card ?? extra[row.id] ?? null }));
const none = { ...(root.link as unknown as LinkNode), accounts: [], venues: {} } as LinkNode;

async function draw(client: InstanceType<typeof QueryClient>, onContinue = () => {}) {
  mounted = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    mounted!.render(
      <QueryClientProvider client={client}>
        <Accounts link={none} onContinue={onContinue} />
      </QueryClientProvider>,
    ),
  );
}

function reads(over: { plugins?: unknown; apps?: unknown } = {}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, gcTime: Infinity, staleTime: Infinity } } });
  client.setQueryData(["read", "link/forms"], forms);
  client.setQueryData(["read", "plugins"], over.plugins ?? withCards());
  client.setQueryData(["read", "data/coverage"], offer([]));
  if (over.apps) client.setQueryData(["read", "agent"], over.apps);
  return client;
}

test("two panels of the carded vendors in the step's order, each row its card's value and chips and a Link to its paper form", async () => {
  await draw(reads());
  expect(find("first.accounts.title")!.textContent).toBe("Link your accounts");
  expect(find("first.accounts.lede")!.textContent).toBe("Each one is optional. Taji walks you through it.");
  expect(rows("first.brokerages")).toEqual(["alpaca", "ibkr", "schwab", "robinhood-agentic", "tradestation", "tradovate"]);
  expect(rows("first.data")).toEqual(["databento", "unusual-whales", "massive", "fred"]);
  const alpaca = find("first.account.alpaca")!;
  expect(alpaca.querySelector(".cx-sub")!.textContent).toBe("Free paper trading, stocks to crypto");
  expect([...alpaca.querySelectorAll(".acc-chip")].map((chip) => chip.textContent)).toEqual(["Free", "Email signup", "Paper", "Live", "Real-time IEX"]);
  expect([...find("first.account.databento")!.querySelectorAll(".acc-chip")].map((chip) => chip.textContent)).toEqual(["$125 credit, then per use", "API key", "Live on a paid plan"]);
  const link = find("first.account.alpaca.link")!;
  expect(link.getAttribute("aria-label")).toBe("Link Alpaca");
  expect(alpaca.querySelector(".cx-name")!.textContent).toBe("Alpaca");
  expect(link.dataset.form).toBe("alpaca-paper");
  expect(find("first.keyless")!.textContent).toMatch(/^Already on, no key: [^,]+, [^,]+, [^,]+, [^,]+ and \d+ more$/);
  expect(find("first.sim")!.textContent).toBe("Taji simulator: paper orders, no account");
  expect(find("first.terms")!.textContent).toBe("Terms & disclosures");
});

test("a carded vendor the step does not name follows the named ones; one with no card is not listed", async () => {
  await draw(reads({ plugins: withCards({ "robinhood-web": { value: "Your Robinhood positions", cost: null, needs: null, feed: null } }) }));
  expect(rows("first.data")).toEqual(["databento", "unusual-whales", "massive", "fred", "robinhood-web"]);
  await act(async () => mounted!.unmount());
  mounted = null;
  await draw(reads({ plugins: withCards() }));
  expect(rows("first.data")).not.toContain("robinhood-web");
});

const app = (id: string, name: string, current: boolean) => ({ id, name, config: "~", registered: current, command: null, current });

test("the agent app connected offers to do the setup", async () => {
  await draw(reads({ apps: { platforms: [app("codex", "Codex", false), app("cursor", "Cursor", true)] } }));
  expect(find("first.accounts.lede")!.textContent).toBe("Each one is optional. Cursor can do the setup with you.");
});

test("an agent app found but not connected offers nothing", async () => {
  await draw(reads({ apps: { platforms: [app("codex", "Codex", false)] } }));
  expect(find("first.accounts.lede")!.textContent).toBe("Each one is optional. Taji walks you through it.");
});

test("a link made in the step reads Linked on its row and turns Skip for now into Continue", async () => {
  let continued = 0;
  const client = reads();
  await draw(client, () => continued++);
  expect(find("first.continue")!.textContent).toBe("Skip for now");
  // The cache tells its observers a turn later.
  await act(async () => {
    client.setQueryData(["read", "data/coverage"], offer(["alpaca"]));
    await new Promise((done) => setTimeout(done, 0));
  });
  expect(find("first.account.alpaca.linked")!.textContent).toBe("Linked");
  expect(find("first.account.alpaca.link")).toBeNull();
  expect(find("first.continue")!.textContent).toBe("Continue");
  await press(find("first.continue")!);
  expect(continued).toBe(1);
});
