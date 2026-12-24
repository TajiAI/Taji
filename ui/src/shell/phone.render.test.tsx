// The phone's frame (`Phone.tsx`): the strip's front pane is the phone's own, the orb's chip says the first that holds,
// the screen stays on while Desk shows a chart in front, and theatre is entered by Expand and left by Back or Exit.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { DeskRow, LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { install } = await import("@taji/plugin/test");
install();
window.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

const { act, useState } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { useNode } = await import("@taji/plugin");
const { onRefused, register } = await import("@taji/plugin/host");

register([
  {
    id: "phone-stub",
    panes: [
      { kind: "chart", label: "Chart", Icon: () => <i />, bare: true, keep: true, Body: ({ paneId }) => <i data-eid="chart.body" data-pane={paneId} /> },
      { kind: "watchlist", label: "Watchlist", Icon: () => <i />, Body: ({ paneId }) => <i data-eid="list.body" data-pane={paneId} /> },
    ],
  },
]);

const { default: Canvas } = await import("./Canvas");
const { attention, Chats, Chip, frontOf, Header, holdsScreen, Strip, Theatre, useTheatre } = await import("./Phone");
const { askApprovals } = await import("./Approvals");
const { useWakeLock } = await import("./wakeLock");

const PATH = "desk/d/layout";
const LAYOUT: LayoutNode = {
  layout: { kind: "tree", value: { root: { split: { id: 9, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, focused: 1 } },
  popup: null,
  chart_pane_id: 1,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: [
    { paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m" },
    { paneId: 2, kind: "watchlist" },
  ],
} as LayoutNode;

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let posted: string[];
beforeEach(() => {
  posted = [];
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method === "POST") posted.push(String(input));
    return new Promise<Response>(() => {});
  }) as typeof fetch;
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

function Desk() {
  const node = useNode<LayoutNode>(PATH).data;
  const [picked, setPicked] = useState<number | null>(null);
  const front = frontOf(node, picked);
  return (
    <>
      {node && <Strip deskId="d" node={node} front={front} onFront={setPicked} />}
      <Canvas deskId="d" maximized={false} onMaximize={null} front={front} />
    </>
  );
}

test("a strip tap brings its pane in front, alone, and writes no focus_pane", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", PATH], LAYOUT);
  await act(async () => root.render(<QueryClientProvider client={client}><Desk /></QueryClientProvider>));
  const shown = () => [...host.querySelectorAll('[data-eid="pane"]:not([inert])')].map((pane) => pane.getAttribute("data-pane-id"));
  const current = () => host.querySelector('[data-eid="ph.strip"] [aria-current="true"]')?.getAttribute("data-eid");
  expect(shown()).toEqual(["1"]);
  expect(current()).toBe("ph.strip.1");
  await act(async () => host.querySelector<HTMLElement>('[data-eid="ph.strip.2"]')!.click());
  expect(shown()).toEqual(["2"]);
  expect(current()).toBe("ph.strip.2");
  // A press on the pane in front is the pane's own, not a focus act.
  await act(async () => host.querySelector('[data-pane-id="2"]')!.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })));
  expect(posted.filter((path) => path.includes("focus_pane"))).toEqual([]);
});

test("the chip says the first that holds: unreachable, then needs you, then working; at rest nothing", async () => {
  const working = { session: "s", agent: "claude", name: "Claude Code", state: "working" as const, why: null, last: { text: "Reading AAPL bars", at_utc: 0 }, flow: null };
  const cases: [Parameters<typeof attention>[0], string | null][] = [
    [{ down: "Can't reach your device", needs: 2, working, busy: true }, "Can't reach your device"],
    [{ down: null, needs: 2, working, busy: true }, "Needs you · 2"],
    [{ down: null, needs: 0, working, busy: false }, "Working: Reading AAPL bars"],
    [{ down: null, needs: 0, working: undefined, busy: true }, "Working"],
    [{ down: null, needs: 0, working: undefined, busy: false }, null],
  ];
  for (const [state, words] of cases) {
    await act(async () => root.render(<Chip said={attention(state)} onConversation={() => {}} />));
    expect(host.querySelector('[data-eid="ph.chip"]')?.textContent ?? null).toBe(words);
  }
});

test("a tap on Needs you opens the approvals in the chip's place; once they go it is back", async () => {
  const said = attention({ down: null, needs: 1, working: undefined, busy: false });
  await act(async () => root.render(<Chip said={said} onConversation={() => {}} />));
  const chip = () => host.querySelector<HTMLElement>('[data-eid="ph.chip"]');
  await act(async () => chip()!.click());
  expect(chip()).toBeNull();
  await act(async () => askApprovals(false));
  expect(chip()?.textContent).toBe("Needs you · 1");
});

test("a chart in front on Desk holds the screen on; Positions or a hidden page lets it go; seen again it holds it again", async () => {
  const asked: string[] = [];
  const held: { released: boolean }[] = [];
  Object.defineProperty(navigator, "wakeLock", {
    configurable: true,
    value: {
      request: async (kind: string) => {
        asked.push(kind);
        const one = { released: false, release: async () => void (one.released = true) };
        held.push(one);
        return one;
      },
    },
  });
  let visibility = "visible";
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });
  const Holder = ({ tab, front }: { tab: "desk" | "positions"; front: number }) => {
    useWakeLock(holdsScreen(tab === "desk", LAYOUT, front));
    return null;
  };
  await act(async () => root.render(<Holder tab="desk" front={2} />));
  expect(asked).toEqual([]);
  await act(async () => root.render(<Holder tab="desk" front={1} />));
  await until(() => asked.length === 1);
  expect(asked).toEqual(["screen"]);
  await act(async () => root.render(<Holder tab="positions" front={1} />));
  expect(held.map((one) => one.released)).toEqual([true]);
  await act(async () => root.render(<Holder tab="desk" front={1} />));
  await until(() => asked.length === 2);
  visibility = "hidden";
  await act(async () => document.dispatchEvent(new Event("visibilitychange")));
  expect(held.map((one) => one.released)).toEqual([true, true]);
  visibility = "visible";
  await act(async () => document.dispatchEvent(new Event("visibilitychange")));
  await until(() => asked.length === 3);
  expect(asked).toEqual(["screen", "screen", "screen"]);
  expect(held.at(-1)!.released).toBe(false);
});

/** The phone upright, and `reduced` its reduced-motion preference. */
const phone = (reduced: boolean) =>
  (window.matchMedia = ((media: string) => ({
    media,
    matches: media.includes("pointer: coarse") ? media.includes("max-width") : media.includes("reduced-motion") && reduced,
    addEventListener() {},
    removeEventListener() {},
  })) as unknown as typeof window.matchMedia);

function Theatred() {
  const { theatre, expand, exit } = useTheatre(true);
  return (
    <>
      {theatre && <Theatre chart={null} over={false} onExit={exit} />}
      <Canvas deskId="d" maximized={false} onMaximize={expand} front={2} />
    </>
  );
}

test("Expand enters theatre with one history entry; Back and Exit leave it; under reduced motion no view transition starts", async () => {
  const transitions: unknown[] = [];
  Object.assign(document, { startViewTransition: (go: () => void) => (transitions.push(go), go(), { finished: Promise.resolve() }) });
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", PATH], LAYOUT);
  const on = () => document.documentElement.hasAttribute("data-theatre");
  const expand = () => act(async () => host.querySelector<HTMLElement>('[data-eid="pane.expand"]')!.click());
  phone(false);
  await act(async () => root.render(<QueryClientProvider client={client}><Theatred /></QueryClientProvider>));
  expect(host.querySelector('[data-eid="pane.expand"]')?.getAttribute("aria-label")).toBe("Expand Watchlist");
  const entries = history.length;
  await expand();
  expect([on(), history.length, history.state?.theatre, transitions.length]).toEqual([true, entries + 1, true, 1]);
  await act(async () => history.back());
  await until(() => !on());
  expect(on()).toBe(false);
  expect(host.querySelector('[data-eid="ph.theatre"]')).toBeNull();
  await expand();
  await act(async () => host.querySelector<HTMLElement>('[data-eid="ph.theatre.exit"]')!.click());
  await until(() => !on());
  expect([on(), history.state?.theatre ?? null]).toEqual([false, null]);
  phone(true);
  transitions.length = 0;
  await expand();
  await act(async () => host.querySelector<HTMLElement>('[data-eid="ph.theatre.exit"]')!.click());
  await until(() => !on());
  expect([on(), transitions.length]).toEqual([false, 0]);
  Reflect.deleteProperty(document, "startViewTransition");
});

const DESKS = [
  { id: "d", name: "Main", active: true, notes: 0 },
  { id: "e", name: "Swing", active: false, notes: 0 },
] as DeskRow[];

/** A switch of `e` the kernel refuses with a 409, and the refusals the page said while `go` ran. */
async function refusedSwitch(go: (client: InstanceType<typeof QueryClient>) => Promise<void>) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/chats/d"], []);
  client.setQueryData(["read", "agent/chats/e"], [{ session: "s1", agent: "claude", title: "SPY levels", at: null, pinned: false }]);
  client.setQueryData(["read", "agent"], { hands: [] });
  client.setQueryData(["read", "agent/adapters"], []);
  client.setQueryData(["read", "desk/d/layouts"], []);
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    posted.push(String(input));
    return Response.json({ error: "desk_busy", reason: "a replay holds it" }, { status: 409 });
  }) as typeof fetch;
  const said: string[] = [];
  const off = onRefused(({ words }) => void said.push(words));
  try {
    await go(client);
    await until(() => said.length > 0);
  } finally {
    off();
  }
  return said;
}

test("a refused desk switch from Chats is said, and opens no chat", async () => {
  const opened: unknown[] = [];
  const said = await refusedSwitch(async (client) => {
    await act(async () => root.render(<QueryClientProvider client={client}><Chats desks={DESKS} onChat={(ask) => void opened.push(ask)} /></QueryClientProvider>));
    await act(async () => host.querySelector<HTMLElement>('[data-eid="ph.chats.s1"]')!.click());
  });
  expect(posted).toEqual(["/verb/desk/e/switch"]);
  expect(said).toEqual(["A replay holds it"]);
  expect(opened).toEqual([]);
});

test("a refused desk switch from the picker is said", async () => {
  const said = await refusedSwitch(async (client) => {
    await act(async () => root.render(<QueryClientProvider client={client}><Header deskId="d" desks={DESKS} layouts={[]} chart={null} props={{} as never} /></QueryClientProvider>));
    await act(async () => host.querySelector<HTMLElement>('[data-eid="ph.header.picker"]')!.click());
    await act(async () => document.querySelector<HTMLElement>('[data-eid="ph.desk.e"]')!.click());
  });
  expect(said).toEqual(["A replay holds it"]);
});

test("the header names who serves its quote and, delayed, how late; one whose feed lapsed the time it was last seen", async () => {
  const { dayQuotesArrow, live, sent } = await import("@taji/plugin/test");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "future:ESZ26" });
  await act(async () => root.render(<QueryClientProvider client={client}><Header deskId="d" desks={DESKS} layouts={[]} chart="desk/d/chart/1" props={{} as never} /></QueryClientProvider>));
  await until(() => sent.some((one) => one.type === "stream" && one.product === "quotes"));
  const id = sent.findLast((one) => one.type === "stream" && one.product === "quotes")!.id;
  const day = { symbol: "ESZ26", last: "6699.75", prev_close: "6687.25", change: "12.50", change_pct: "0.1869", session: "regular", session_change: null, session_change_pct: null, next: null };
  const mark = () => host.querySelector<HTMLElement>('[data-eid="ph.header.source"]');
  await act(async () => live().frame({ type: "rows", id, history: false }, dayQuotesArrow([day])));
  expect(host.querySelector(".cf-px")?.textContent).toContain("6699.75");
  expect(mark()?.textContent).toBe("alpaca");
  await act(async () => live().frame({ type: "status", id, symbol: "future:ESZ26", provider: "alpaca", liveness: "delayed", delay_s: 600 }));
  expect(mark()?.textContent).toBe("alpacaD· Delayed 10m");
  expect(mark()?.querySelector(".chip")?.getAttribute("data-tip")).toMatch(/^Delayed data: .+ is 10 min delayed$/);
  await act(async () => live().frame({ type: "status", id, symbol: "future:ESZ26", provider: "alpaca", liveness: "live", delay_s: null }));
  expect(mark()?.textContent).toBe("alpaca");

  await act(async () => live().frame({ type: "status", id, symbol: "future:ESZ26", provider: "alpaca", liveness: "disconnected", error: "the feed closed" }));
  expect(host.querySelector(".cf-px")?.textContent).toMatch(/^6699\.75as of /);
});

test("the header's price is the one its change is of: past the close the session's, not the overnight last", async () => {
  const { dayQuotesArrow, live, sent } = await import("@taji/plugin/test");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "equity:QQQ" });
  await act(async () => root.render(<QueryClientProvider client={client}><Header deskId="d" desks={DESKS} layouts={[]} chart="desk/d/chart/1" props={{} as never} /></QueryClientProvider>));
  const stream = () => sent.findLast((one) => one.type === "stream" && one.product === "quotes" && JSON.stringify(one).includes("QQQ"));
  await until(() => stream() !== undefined);
  const night = { symbol: "QQQ", last: "672.27", prev_close: "677.90", change: "0.07", change_pct: "0.0103", session_close: "677.97", session: "overnight", session_change: "-5.70", session_change_pct: "-0.8407", next: null };
  await act(async () => live().frame({ type: "rows", id: stream()!.id, history: false }, dayQuotesArrow([night])));
  expect(host.querySelector(".cf-px")?.textContent).toBe("677.970.01%alpaca");
});
