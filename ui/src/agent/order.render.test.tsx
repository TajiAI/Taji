// An order card's stage line: a row whose `live` the kernel could not read says so rather than reading as non-live. A
// waiting call with the kernel's stakes draws the approval card in place of the generic prompt, answered by its own
// options and the panel's keys, neither as it opens; a settled one, a shell call, and a call the kernel answered itself
// draw no such card.
import { mountIn, press, registerDom } from "@taji/kit/test/dom";
import { expect, mock, spyOn, test } from "bun:test";
import type { KeyboardEvent } from "react";
import type { Acts, CardOrder } from "./transcript";

registerDom("http://localhost/app/");
// The card's clock, moved by hand.
let clock = 0;
spyOn(performance, "now").mockImplementation(() => clock);
const real = await import("@assistant-ui/react");
mock.module("@assistant-ui/react", () => ({
  ...real,
  useAuiState: (pick: (s: unknown) => unknown) => pick({ thread: { capabilities: { answerToolCall: true }, voice: undefined } }),
}));
// The kit's tool card reads the thread's runtime; here it states what the call handed it.
const fallback = await import("@/components/assistant-ui/elements/tool-fallback.aui");
mock.module("@/components/assistant-ui/elements/tool-fallback.aui", () => ({
  ...fallback,
  ToolFallback: ({ approval }: { approval?: { options?: { label: string }[]; approved?: boolean } }) => (
    <div data-slot="tool-fallback-root" data-approved={String(approval?.approved)}>
      {approval?.approved === undefined && approval && (
        <div data-slot="tool-fallback-approval" />
      )}
    </div>
  ),
}));
const { act } = await import("react");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { OrderCard, ToolCall } = await import("./Agent");
const { keyed, panelKeys } = await import("./composer");
const { mac } = await import("@taji/kit/shell/keymap");

const ORDER: CardOrder = {
  act: "place",
  account: "schwab_live_0000",
  live: null,
  routed: false,
  legs: [{ side: "buy", qty: "100", symbol: "MSFT", effect: null, type: "limit", limit: "410", stop: null, trail: null, offset: null, notional: null }],
  net: null,
  exits: [],
  filled: false,
  tif: "day",
  session: null,
  constraints: [],
  chase: null,
  to: null,
  replaces: [],
  withdraws: null,
  item: null,
  said: null,
};
const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
client.setQueryData(["read", "link"], { accounts: [{ id: "schwab_live_0000", brokerage: "schwab", alias: "Schwab", tail: "0000" }] });
const stage = async (live: boolean | null) => {
  const mount = await mountIn(
    <QueryClientProvider client={client}>
      <OrderCard order={{ ...ORDER, live }} />
    </QueryClientProvider>,
  );
  return mount.querySelector(".cp-order-to")?.textContent ?? "";
};

test("the order card names the stage, and says when it is unknown", async () => {
  expect(await stage(null)).toContain("Stage unknown");
  expect(await stage(true)).toContain("Live, real money");
  expect(await stage(false)).toContain("Paper, no real money");
});

const STAKES = {
  verb: "Place order",
  sentence: "Buy 100 MSFT at 410.00 limit · $41,000.00 · 20.5% of buying power · no stop",
  side: "live" as const,
  standing: false,
  notional: "41000.00",
  buying_power_pct: "20.50",
  stops: [],
  risk: null,
  fee: null,
  rationale: null,
  details: [{ label: "Stop", value: "None", warn: true }],
};
const OPTIONS = [
  { id: "once", kind: "allow-once", label: "Allow" },
  { id: "always", kind: "allow-always", label: "Always allow" },
  { id: "no", kind: "reject-once", label: "Reject" },
];
const INPUT = { route: "verb/trading/orders/equity/place", body: { account: "schwab_live_0000", symbol: "MSFT", side: "buy", qty: "100" } };
const call = async ({ acts, approval, toolName = "order" }: { acts?: Acts; approval?: object; toolName?: string }) => {
  const answered: unknown[] = [];
  const mount = await mountIn(
    <QueryClientProvider client={client}>
      <ToolCall
        {...({
          type: "tool-call",
          toolCallId: "t1",
          toolName,
          args: INPUT,
          argsText: JSON.stringify(INPUT, null, 2),
          ...(acts && { artifact: { acts } }),
          ...(approval && { approval }),
          status: approval && !("approved" in approval) ? { type: "requires-action", reason: "interrupt" } : { type: "complete" },
          respondToApproval: async (answer: unknown) => void answered.push(answer),
          deskId: "d1",
          agent: "claude",
          name: "Claude Code",
        } as unknown as Parameters<typeof ToolCall>[0])}
      />
    </QueryClientProvider>,
  );
  return { mount, answered };
};
const ACTS: Acts = { account: "schwab_live_0000", on: [], order: { ...ORDER, live: true }, stakes: STAKES, waits: null };

test("a waiting order call with stakes draws the approval card and not the generic prompt", async () => {
  const { mount } = await call({ acts: ACTS, approval: { id: "r1", options: OPTIONS } });
  const card = mount.querySelector('[data-eid="agent.card.ask"]')!;
  expect(card.getAttribute("data-level")).toBe("live");
  expect(card.querySelector(".ask-verb")?.textContent).toBe("Place order");
  expect(card.querySelector(".ask-sentence")?.textContent).toBe(STAKES.sentence);
  expect(card.textContent).toContain("Schwab");
  expect(mount.textContent).not.toContain("Waiting on tool");
  expect(mount.querySelector('[data-slot="tool-fallback-root"]')).toBeNull();
  expect(mount.querySelector('[data-eid="agent.card.order"]')).toBeNull();
  expect([...card.querySelectorAll(".ask-foot button")].map((one) => one.textContent)).toEqual(["Decline", "Place order"]);
  expect(mount.textContent).not.toMatch(/\b(Allow|Reject|Deny)\b/);
});

test("its primary sends the request's allow_once option, Decline its reject_once", async () => {
  const approve = await call({ acts: ACTS, approval: { id: "r1", options: OPTIONS } });
  clock += 500;
  await press(approve.mount.querySelector('[data-eid="approvals.approve"]')!);
  expect(approve.answered).toEqual([{ optionId: "once" }]);
  const decline = await call({ acts: ACTS, approval: { id: "r1", options: OPTIONS } });
  clock += 500;
  await press(decline.mount.querySelector('[data-eid="approvals.decline"]')!);
  expect(decline.answered).toEqual([{ optionId: "no" }]);
});

test("the panel's answer keys reach the card's own buttons, and answer nothing in its first 500 ms", async () => {
  const { mount, answered } = await call({ acts: ACTS, approval: { id: "r1", options: OPTIONS } });
  const cmd = mac() ? { metaKey: true } : { ctrlKey: true };
  const event = { nativeEvent: { metaKey: false, altKey: false, shiftKey: false, ctrlKey: false, code: "KeyY", key: "y", repeat: false, target: mount, ...cmd }, currentTarget: mount, target: mount, preventDefault() {} };
  expect(keyed(event.nativeEvent as never)).toBe("allow_once");
  const key = () => act(async () => void panelKeys({} as never)(event as unknown as KeyboardEvent<HTMLElement>));
  clock += 150;
  await key();
  expect(answered).toEqual([]);
  clock += 350;
  await key();
  expect(answered).toEqual([{ optionId: "once" }]);
  const approve = mount.querySelector('[data-eid="approvals.approve"]')!;
  expect(approve.getAttribute("data-tip-keys")).not.toBeNull();
});

test("a waits line says Taji asks again", async () => {
  const { mount } = await call({ acts: { ...ACTS, waits: "This order names no account: Taji asks you again before it sends." }, approval: { id: "r1", options: OPTIONS } });
  expect(mount.querySelector(".ask-waits")?.textContent).toBe("This order names no account: Taji asks you again before it sends.");
});

test("a call the kernel answered itself, which no permission reached, draws no prompt row", async () => {
  const { mount } = await call({});
  expect(mount.querySelector('[data-eid="agent.card.ask"]')).toBeNull();
  expect(mount.querySelector('[data-slot="tool-fallback-approval"]')).toBeNull();
});

test("a settled call draws today's row: the order card over the tool, its receipt", async () => {
  const { mount } = await call({ acts: ACTS, approval: { id: "r1", options: OPTIONS, approved: true, optionId: "once" } });
  expect(mount.querySelector('[data-eid="agent.card.ask"]')).toBeNull();
  expect(mount.querySelector('[data-eid="agent.card.order"]')).not.toBeNull();
  expect(mount.querySelector('[data-slot="tool-fallback-root"]')?.getAttribute("data-approved")).toBe("true");
});

test("a shell call, with no acts, still waits on the kit's own prompt (its Allow and Deny: cardkeys.render.test.tsx)", async () => {
  const { mount } = await call({ toolName: "Bash", approval: { id: "r2", prompt: "Run it?" } });
  expect(mount.querySelector('[data-eid="agent.card.ask"]')).toBeNull();
  expect(mount.querySelector('[data-slot="tool-fallback-approval"]')).not.toBeNull();
});
