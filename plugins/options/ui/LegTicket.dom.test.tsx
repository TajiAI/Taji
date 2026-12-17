// The chain's ticket asking as the ticket does: a Submit the kernel refuses for legs Taji would hold opens the held
// confirm on its reason, and the confirm's accept places the same revs with `held: true`.
import { expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";
import type { DraftNode, SpreadLeg } from "@taji/kit/trade/ticket";
import type { AccountRow } from "@taji/plugin";

registerDom();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: LegTicket } = await import("./LegTicket");

const ROW = { id: "acct", brokerage: "schwab", live: false, alias: "Roth", tail: "0000", state: "bound", bound: true, approved: true } as unknown as AccountRow;
const DRAFT = { rev: "r1", symbol: "AAPL", price: "2.50", spot: "180.00", qty: "1", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" } as unknown as DraftNode;
const LEGS: SpreadLeg[] = [{ instrument: "option:AAPL261218C00180000", side: "Buy", ratio: 1 }];
/** A staged lone call, as the kernel serves its ticket. */
const TICKET = {
  staged: true,
  rev: "r1",
  header: "AAPL · Buy limit",
  class: "Option",
  prices: { entry: "2.50", pairs: [], next_pair_qty: "1", defaults: null, funds_pct: null },
  order_type: "limit",
  trail: null,
  route: { account: "acct", alias: "acct", live: false, rule: "auto", why: "", fee: null },
  stats: [],
  disposition: { chip: "CLEAR", tone: "ok", note: "" },
  drops: null,
  notice: null,
  send: "Buy AAPL Call",
  can_send: true,
};

test("a desktop Submit refused for legs Taji would hold asks with the kernel's reason; its accept places the same revs with held: true", async () => {
  const reason = "2 legs would be held by Taji (TP1, SL1 · spread exits); they trip only while Taji runs with a live feed; place with held: true to accept";
  const realFetch = globalThis.fetch;
  queryClient.clear();
  queryClient.setQueryData(["read", "trading/acct/ticket"], TICKET);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const places: { rev: string; held?: boolean }[] = [];
  try {
    globalThis.fetch = (async (url: string, init?: RequestInit) => {
      if (String(url).startsWith("/read/")) return Response.json(String(url).endsWith("/ticket") ? TICKET : DRAFT);
      const body = JSON.parse(String(init?.body));
      places.push(body);
      return body.held ? Response.json({}, { status: 202 }) : Response.json({ error: "held_exits", reason, legs: ["TP1", "SL1"] }, { status: 409 });
    }) as typeof fetch;
    await act(async () =>
      root.render(
        <QueryClientProvider client={queryClient}>
          <LegTicket row={ROW} stage="paper" draft={DRAFT} legs={LEGS} rowOf={() => undefined} onDrop={() => {}} />
        </QueryClientProvider>,
      ),
    );
    await act(async () => host.querySelector<HTMLButtonElement>('[data-eid="options.ticket.submit"]')!.click());
    await until(() => document.querySelector('[data-eid="options.ticket.held.why"]') !== null);
    expect(places.map((one) => [one.rev, one.held])).toEqual([["r1", undefined]]);
    expect(document.querySelector('[data-eid="options.ticket.held.why"]')?.textContent).toBe(reason);
    expect(host.querySelector('[data-eid="options.ticket.said"]')).toBeNull();
    await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="options.ticket.held.send"]')!.click());
    await until(() => document.querySelector('[data-eid="options.ticket.held"]') === null);
    expect(places.map((one) => [one.rev, one.held])).toEqual([
      ["r1", undefined],
      ["r1", true],
    ]);
    expect(document.querySelector('[data-eid="options.ticket.held"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
    globalThis.fetch = realFetch;
    queryClient.clear();
  }
});

test("the limit steps on the kernel's ladder, its arrows held with none; typing survives a tracked price moving under it", async () => {
  const realFetch = globalThis.fetch;
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const edits: Record<string, unknown>[] = [];
  const ladder = { ...TICKET, ticks: [{ from: "0", increment: "0.05" }, { from: "3", increment: "0.10" }], track: { anchor: "mid", held: null } };
  const draw = (ticket: object, price: string) => {
    queryClient.setQueryData(["read", "trading/acct/ticket"], ticket);
    return act(async () =>
      root.render(
        <QueryClientProvider client={queryClient}>
          <LegTicket row={ROW} stage="paper" draft={{ ...DRAFT, price }} legs={LEGS} rowOf={() => undefined} onDrop={() => {}} />
        </QueryClientProvider>,
      ),
    );
  };
  const field = () => host.querySelector<HTMLInputElement>('[aria-label="Limit price"]')!;
  const arrow = (dir: "up" | "down") => host.querySelector<HTMLButtonElement>(`[aria-label="Limit price ${dir}"]`)!;
  try {
    queryClient.clear();
    globalThis.fetch = (async (url: string, init?: RequestInit) => {
      if (String(url).startsWith("/read/")) return Response.json(String(url).endsWith("/ticket") ? ladder : DRAFT);
      edits.push(JSON.parse(String(init?.body)));
      return Response.json({});
    }) as typeof fetch;
    await draw(ladder, "3.00");
    expect(host.querySelector('[data-eid="options.ticket.limit"]')?.getAttribute("data-track")).toBe("follows");
    await act(async () => arrow("down").click());
    await act(async () => arrow("up").click());
    await until(() => edits.length === 2);
    expect(edits.map((one) => one.price)).toEqual(["2.95", "3.10"]);

    const typing = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    await act(async () => {
      typing.call(field(), "2.9");
      field().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await draw(ladder, "3.05");
    expect(field().value).toBe("2.9");

    await draw({ ...TICKET, ticks: null }, "3.05");
    expect([arrow("up").disabled, arrow("down").disabled]).toEqual([true, true]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
    globalThis.fetch = realFetch;
    queryClient.clear();
  }
});
