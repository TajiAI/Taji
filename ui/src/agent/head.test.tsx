// The Agent's typing dots and its floating card's resize corner, in a DOM.
import { registerDom, until } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Card } = await import("./Agent");
const { Dots } = await import("./Dots");
const { keep } = await import("@taji/plugin");
const { default: Agent } = await import("./Agent");
const { default: Chat } = await import("./Chat");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");

test("the dots start no animation while the page asks for reduced motion", async () => {
  const element = Element.prototype as unknown as { animate: (...args: unknown[]) => unknown };
  const animate = element.animate;
  let started = 0;
  element.animate = function (...args) {
    started++;
    return animate.apply(this, args);
  };
  const host = document.body.appendChild(document.createElement("div"));
  await act(async () => {
    createRoot(host).render(<Dots />);
    // Motion starts a tween on its first frame; ours is queued after it, so a tween that would start has by now.
    for (let frames = 0; frames < 2; frames++) await new Promise((frame) => requestAnimationFrame(frame));
  });
  expect(host.querySelectorAll("i")).toHaveLength(3);
  expect(started).toBe(0);
});

test("the floating card's resize corner is a named button that sizes on a key, not a one-axis separator", async () => {
  // The card floats over the frame's chart card.
  document.body.appendChild(document.createElement("div")).className = "fr-center";
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<Card shown onKeyDown={() => {}}>{null}</Card>));
  const corner = host.querySelector<HTMLElement>('[role="button"][aria-label="Resize AI Agent"]')!;
  expect(corner).not.toBeNull();
  expect(corner.dataset.eid).toBe("agent.size");
  expect(corner.getAttribute("aria-description")).toBe("Arrow keys resize, Enter resets");
  expect(corner.getAttribute("tabindex")).toBe("0");
  const press = new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true });
  await act(async () => corner.dispatchEvent(press));
  expect(press.defaultPrevented).toBe(true);
  await act(async () => root.unmount());
  host.remove();
});

test("the first float opens centred on the chart card, its foot a gap over the window's composer's top, Hiding on or off, by `--prompt-h`", async () => {
  keep("taji.agent.size", null); // the resize test above kept a size
  document.querySelectorAll(".fr-center").forEach((one) => one.remove());
  const chart = document.body.appendChild(document.createElement("div"));
  chart.className = "fr-center";
  chart.getBoundingClientRect = () => ({ left: 256, top: 54, width: 1016, height: 770, right: 1272, bottom: 824, x: 256, y: 54, toJSON() {} }) as DOMRect;
  // The DOM resolves a custom property only on the element that sets it, not by inheritance.
  const computed = window.getComputedStyle;
  let composer = "90px";
  window.getComputedStyle = ((element: Element, pseudo?: string) => {
    const style = computed(element, pseudo);
    const read = style.getPropertyValue.bind(style);
    style.getPropertyValue = (name: string) => (name === "--frame-gap" ? "6px" : name === "--prompt-h" ? composer : read(name));
    return style;
  }) as typeof window.getComputedStyle;
  window.innerWidth = 1280;
  window.innerHeight = 832;
  const first = async () => {
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    await act(async () => root.render(<Card shown onKeyDown={() => {}}>{null}</Card>));
    const card = host.querySelector<HTMLElement>('[data-eid="agent"]')!;
    const at = [card.style.left, card.style.top, card.style.width, card.style.height];
    await act(async () => root.unmount());
    host.remove();
    return at;
  };
  try {
    // 256 + (1016 - 420) / 2 across; down, a gap over the composer with Hiding on (the default), the composer on the foot
    // with Hiding off: 824 - 6 - 90 - 6 - 560, and 824 - 90 - 6 - 560.
    expect(await first()).toEqual(["554px", "162px", "420px", "560px"]);
    keep("taji.composer.hide", false);
    expect(await first()).toEqual(["554px", "168px", "420px", "560px"]);
    composer = "110px";
    expect(await first()).toEqual(["554px", "148px", "420px", "560px"]);
    keep("taji.composer.hide", true);
    expect(await first()).toEqual(["554px", "142px", "420px", "560px"]);
  } finally {
    keep("taji.composer.hide", null);
    window.getComputedStyle = computed;
    chart.remove();
  }
});

test("the panel head names the picked agent with its mark, and AI Agent over Connect and Other apps before one is picked", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [
    { id: "claude", name: "Claude Code", installed: true, why: null, last: false },
    { id: "codex", name: "Codex", installed: true, why: null, last: false },
  ]);
  client.setQueryData(["read", "desk/d1/layout"], { layout: { kind: "empty" }, panes: [], popup: null });
  client.setQueryData(["read", "agent/chats/d1"], []);
  client.setQueryData(["read", "desk/d1/playbooks"], []);
  client.setQueryData(["read", "link"], { accounts: [], venues: {} });
  const prevFetch = globalThis.fetch;
  const prevWinFetch = window.fetch;
  const mockFetch = (async () => new Response(JSON.stringify({}), { status: 200 })) as unknown as typeof fetch;
  globalThis.fetch = mockFetch;
  window.fetch = mockFetch;
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Chat deskId="d1">
            <Agent at="window" canDock={false} />
          </Chat>
        </QueryClientProvider>,
      ),
    );
    expect(host.querySelector(".cp-name")!.textContent).toBe("AI Agent");
    expect(host.querySelector(".cp-name .hand-mark")).toBeNull();
    expect(host.querySelector(".cp-welcome-t")!.textContent).toBe("Connect an AI app to ask about this chart.");
    expect(host.querySelector('[data-eid="agent.agent.claude"]')!.textContent).toBe("Connect Claude Code");
    expect(host.querySelector('[data-eid="agent.agent.codex"]')).toBeNull();
    await act(async () => host.querySelector<HTMLButtonElement>('[data-eid="agent.more"]')!.click());
    expect(host.querySelector('[data-eid="agent.agent.codex"]')!.textContent).toBe("Codex");
    await act(async () => host.querySelector<HTMLButtonElement>('[data-eid="agent.agent.claude"]')!.click());
    await until(() => host.querySelector(".cp-name")!.textContent === "Claude Code");
    expect(host.querySelector(".cp-name")!.textContent).toBe("Claude Code");
    expect(host.querySelector(".cp-name .hand-mark")).not.toBeNull();
    expect(host.querySelector(".cp-why")!.textContent).not.toContain("refused (200)");
  } finally {
    globalThis.fetch = prevFetch;
    window.fetch = prevWinFetch;
    await act(async () => root.unmount());
    host.remove();
  }
});

test("with no agent installed each says why under its own name, and one Taji does not carry where to get it", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
  client.setQueryData(["read", "agent/adapters"], [
    { id: "claude", name: "Claude Code", installed: false, why: "Agent needs the Bun Taji ships beside its kernel: reinstall Taji.", last: false },
    { id: "cursor", name: "Cursor", installed: false, why: "Cursor is not installed on this device.", last: false },
  ]);
  for (const [path, answer] of [["desk/d1/layout", { layout: { kind: "empty" }, panes: [], popup: null }], ["agent/chats/d1", []], ["desk/d1/playbooks", []], ["link", { accounts: [], venues: {} }]] as const) client.setQueryData(["read", path], answer);
  const [realFetch, realWindow] = [globalThis.fetch, window.fetch];
  globalThis.fetch = window.fetch = (async () => new Response("{}", { status: 200 })) as unknown as typeof fetch;
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  try {
    await act(async () => root.render(<QueryClientProvider client={client}><Chat deskId="d1"><Agent at="window" canDock={false} /></Chat></QueryClientProvider>));
    const offers = [...host.querySelectorAll(".cp-offer")];
    expect(offers.map((one) => [one.querySelector("button")!.textContent, one.querySelector(".cp-why")!.textContent!.trim(), one.querySelector("a")?.href ?? null])).toEqual([
      ["Claude Code", "Agent needs the Bun Taji ships beside its kernel: reinstall Taji.", null],
      ["Cursor", "Cursor is not installed on this device. Get Cursor", "https://cursor.com/cli"],
    ]);
  } finally {
    [globalThis.fetch, window.fetch] = [realFetch, realWindow];
    await act(async () => root.unmount());
    host.remove();
  }
});
