// A left-bar ask while the conversation lives in its own OS window crosses the bridge (`agent.ask` -> `agent.asked`)
// and starts on the Agent's page once that ask's desk is active.
import { registerDom, until } from "@taji/kit/test/dom";
import { expect, mock, test } from "bun:test";
import { mockModule } from "@taji/kit/test/mockModule";
import type { ChatAsk } from "./chats";
import type { AgentWindow } from "./popout";

registerDom("http://localhost/app/");
window.matchMedia = ((media: string) => ({ media, matches: media.includes("reduced-motion"), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;

const host = await import("@taji/plugin/host");
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: () => {} }));
const at = (spec: string) => Bun.resolveSync(spec, import.meta.dir);
let onChat: (ask: ChatAsk | null) => void = () => {};
await mockModule(at("../shell/LeftBar"), () => ({
  default: (props: { onChat: typeof onChat }) => {
    onChat = props.onChat;
    return null;
  },
  useBar: () => ({ drawer: false, shown: false, toggle() {}, close() {} }),
}));
await mockModule(at("../shell/Toolbar"), () => ({ default: () => null }));
await mockModule(at("../shell/Dock"), () => ({ default: () => null }));
await mockModule(at("../trade/Ticket"), () => ({ default: () => null }));
await mockModule(at("../shell/Prompt"), () => ({ default: () => null }));

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { keep } = await import("@taji/plugin");
host.register([{ id: "window-stub", commands: { "chart.wantSelected@1": () => {} } }]);
const { default: AgentPage } = await import("./Window");
const { default: Frame } = await import("../shell/Frame");

/** `n` timer turns inside `act`: the page's reads are held, so no fetch count says "done"; what the absence checks wait out is the mount's own turns. */
const turns = (n: number) => {
  let seen = 0;
  return until(() => ++seen >= n);
};

const DESK_A = { id: "day", name: "Day", active: true };
const DESK_B = { id: "swing", name: "Swing", active: false };

function bridgeStub() {
  const opens: number[] = [];
  const sent: ChatAsk[] = [];
  let listener: ((ask: ChatAsk) => void) | null = null;
  let pending: ChatAsk | null = null;
  let unsubscribed = 0;
  const bridge: AgentWindow = {
    open: async () => void opens.push(1),
    close: async () => {},
    on: () => () => {},
    out: () => () => {},
    docks: async () => {},
    canDock: () => () => {},
    ask: async (ask: ChatAsk) => void sent.push(ask),
    asked: (heard: (ask: ChatAsk) => void) => {
      listener = heard;
      if (pending) {
        const next = pending;
        pending = null;
        heard(next);
      }
      return () => {
        unsubscribed++;
        if (listener === heard) listener = null;
      };
    },
  };
  return {
    bridge,
    opens,
    sent,
    deliver: (ask: ChatAsk) => {
      if (listener) listener(ask);
      else pending = ask;
    },
    get unsubscribed() {
      return unsubscribed;
    },
  };
}

test("the Agent's page starts the ask the bridge hands it", async () => {
  const starts: Record<string, unknown>[] = [];
  const fake = (async (url: string, init?: RequestInit) => {
    if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
    const path = String(url).split("/verb/")[1]!;
    const body = JSON.parse(String(init?.body ?? "{}"));
    if (path === "agent/start") {
      starts.push(body);
      return new Response(JSON.stringify({ session: body.session ?? "s-fresh", agent: body.agent, config: [] }), { status: 200 });
    }
    return new Response("{}", { status: 200 });
  }) as unknown as typeof fetch;
  const prevFetch = [globalThis.fetch, window.fetch] as const;
  const tajiGlobal = globalThis as unknown as { taji?: unknown };
  const prevTaji = tajiGlobal.taji;
  const stub = bridgeStub();
  tajiGlobal.taji = { agent: stub.bridge };
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  client.setQueryData(["read", "desks"], [DESK_A, DESK_B]);
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  try {
    // An ask already waiting when the Agent window mounts for another desk: held until that desk becomes active.
    stub.deliver({ desk: "swing", agent: "claude", session: "s-old" });
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <AgentPage />
        </QueryClientProvider>,
      ),
    );
    await turns(3);
    expect(starts.some((body) => body.session === "s-old")).toBe(false);

    // Switching desks delivers the held ask for that desk.
    await act(async () => client.setQueryData(["read", "desks"], [{ ...DESK_A, active: false }, { ...DESK_B, active: true }]));
    await until(() => starts.at(-1)?.session === "s-old");
    expect(starts.at(-1)).toMatchObject({ desk: "swing", agent: "claude", session: "s-old" });

    // A later ask on the already-active desk starts right away.
    await act(async () => stub.deliver({ desk: "swing", agent: "claude", fresh: true }));
    await until(() => starts.at(-1)?.new === true);
    expect(starts.at(-1)).toMatchObject({ desk: "swing", agent: "claude", new: true });
  } finally {
    await act(async () => root.unmount());
    mount.remove();
    [globalThis.fetch, window.fetch] = prevFetch;
    tajiGlobal.taji = prevTaji;
  }
  expect(stub.unsubscribed).toBe(1);
});

test("an ask naming the chat already open shows it without a second start; another session reopens", async () => {
  const starts: Record<string, unknown>[] = [];
  const fake = (async (url: string, init?: RequestInit) => {
    if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
    const body = JSON.parse(String(init?.body ?? "{}"));
    if (String(url).endsWith("/verb/agent/start")) {
      starts.push(body);
      return new Response(JSON.stringify({ session: body.session ?? "s-fresh", agent: body.agent, config: [] }), { status: 200 });
    }
    return new Response("{}", { status: 200 });
  }) as unknown as typeof fetch;
  const prevFetch = [globalThis.fetch, window.fetch] as const;
  const tajiGlobal = globalThis as unknown as { taji?: unknown };
  const prevTaji = tajiGlobal.taji;
  const stub = bridgeStub();
  tajiGlobal.taji = { agent: stub.bridge };
  globalThis.fetch = fake;
  window.fetch = fake;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  client.setQueryData(["read", "desks"], [{ ...DESK_A, active: false }, { ...DESK_B, active: true }]);
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <AgentPage />
        </QueryClientProvider>,
      ),
    );
    await act(async () => stub.deliver({ desk: "swing", agent: "claude", session: "s-old" }));
    await until(() => starts.at(-1)?.session === "s-old");
    const before = starts.length;

    await act(async () => stub.deliver({ desk: "swing", agent: "claude", session: "s-old" }));
    await turns(3);
    expect(starts.length).toBe(before);

    await act(async () => stub.deliver({ desk: "swing", agent: "claude", session: "s-new" }));
    await until(() => starts.at(-1)?.session === "s-new");
    expect(starts.length).toBe(before + 1);
    expect(starts.at(-1)).toMatchObject({ desk: "swing", agent: "claude", session: "s-new" });
  } finally {
    await act(async () => root.unmount());
    mount.remove();
    [globalThis.fetch, window.fetch] = prevFetch;
    tajiGlobal.taji = prevTaji;
  }
});

test("a left-bar ask while the conversation is in its own window goes over the bridge to agent.ask", async () => {
  const fake = (async (url: string) =>
    String(url).includes("/verb/") ? new Response("{}", { status: 200 }) : new Promise<Response>(() => {})) as unknown as typeof fetch;
  const prevFetch = [globalThis.fetch, window.fetch] as const;
  const tajiGlobal = globalThis as unknown as { taji?: unknown };
  const prevTaji = tajiGlobal.taji;
  const stub = bridgeStub();
  tajiGlobal.taji = { agent: stub.bridge };
  globalThis.fetch = fake;
  window.fetch = fake;
  keep("taji.agent", "window");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }]);
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Frame desks={[DESK_A as never, DESK_B as never]} link={undefined} linkRefused={null} view="desk" onView={() => {}} undecided={false} refused={null} />
        </QueryClientProvider>,
      ),
    );
    await turns(3);
    const opensBefore = stub.opens.length;

    const ask: ChatAsk = { desk: "swing", agent: "claude", session: "s-old" };
    await act(async () => onChat(ask));
    expect(stub.sent).toEqual([ask]);
    expect(stub.opens.length).toBe(opensBefore);

    // Showing the conversation with no ask still fronts the window via open().
    await act(async () => onChat(null));
    expect(stub.sent).toEqual([ask]);
    expect(stub.opens.length).toBe(opensBefore + 1);
  } finally {
    await act(async () => {
      keep("taji.agent", "");
      root.unmount();
    });
    mount.remove();
    [globalThis.fetch, window.fetch] = prevFetch;
    tajiGlobal.taji = prevTaji;
  }
});

test("⌘W closes the conversation's own window once, however long it is held; ⇧⌘W is the menu's", async () => {
  const prevFetch = [globalThis.fetch, window.fetch] as const;
  const tajiGlobal = globalThis as unknown as { taji?: unknown };
  const prevTaji = tajiGlobal.taji;
  const stub = bridgeStub();
  const closed: boolean[] = [];
  stub.bridge.close = async (dock: boolean) => void closed.push(dock);
  tajiGlobal.taji = { agent: stub.bridge };
  globalThis.fetch = window.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], []);
  client.setQueryData(["read", "desks"], [DESK_A]);
  const mount = document.body.appendChild(document.createElement("div"));
  const root = createRoot(mount);
  const cmd = /Mac/i.test(navigator.platform) ? { metaKey: true } : { ctrlKey: true };
  const press = (init: KeyboardEventInit) => act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "w", code: "KeyW", ...cmd, ...init })));
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <AgentPage />
        </QueryClientProvider>,
      ),
    );
    await press({ shiftKey: true });
    expect(closed).toEqual([]);
    await press({});
    await press({ repeat: true });
    expect(closed).toEqual([false]);
  } finally {
    await act(async () => root.unmount());
    mount.remove();
    [globalThis.fetch, window.fetch] = prevFetch;
    tajiGlobal.taji = prevTaji;
  }
});
