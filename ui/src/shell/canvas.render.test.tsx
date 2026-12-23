import { registerDom, until } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type { Dir, LayoutNode, Node } from "@taji/kit/shell/layout";
import forms from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";

registerDom("http://localhost/app/");
const { act, useEffect } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { Refused, usePaneShown } = await import("@taji/plugin");
const { register } = await import("@taji/plugin/host");

const mounts: Record<number, number> = {};
const unmounts: Record<number, number> = {};
const track = (paneId: number) => {
  useEffect(() => {
    mounts[paneId] = (mounts[paneId] ?? 0) + 1;
    return () => {
      unmounts[paneId] = (unmounts[paneId] ?? 0) + 1;
    };
  }, [paneId]);
};

register([
  {
    id: "canvas-stub",
    panes: [
      {
        kind: "chart",
        label: "Chart",
        Icon: () => <i />,
        bare: true,
        keep: true,
        Body: ({ paneId }) => {
          const shown = usePaneShown();
          track(paneId);
          return <i data-eid="bare.body" data-pane={paneId} data-shown={String(shown)} />;
        },
      },
      {
        kind: "outsider.frame",
        label: "Frame",
        Icon: () => <i />,
        Body: ({ paneId }) => {
          track(paneId);
          return <iframe data-eid="frame.body" data-pane={paneId} />;
        },
      },
      {
        kind: "watchlist",
        label: "Watchlist",
        Icon: () => <i />,
        Body: ({ paneId }) => {
          track(paneId);
          return <i data-eid="plain.body" data-pane={paneId} />;
        },
        Tools: ({ paneId, active }) => <i data-eid="plain.tools" data-pane={paneId} data-active={String(active)} />,
      },
      { kind: "taji.table", label: "Table", Icon: () => <i />, Body: ({ props }) => <i data-eid="table.body" data-props={JSON.stringify(props)} /> },
      { kind: "taji.view", label: "View", Icon: () => <i />, Body: () => <i data-eid="plain.body" /> },
    ],
  },
]);

const { default: Canvas } = await import("./Canvas");
const { popupBox } = await import("./layout");
const { useLinkOpen } = await import("../link/Sheet");
const Sheet = () => (useLinkOpen() ? <i data-eid="probe.sheet" /> : null);

const PATH = "desk/d/layout";
const stack = (panes: number[], active = panes[0]!): Node => ({ stack: { panes, active } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });
const base = { popup: null, chart_pane_id: 1, sync: { symbol: false, interval: false, crosshair: false } };

let client: InstanceType<typeof QueryClient>;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const realFetch = globalThis.fetch;

beforeAll(() => {
  globalThis.fetch = ((_: RequestInfo | URL) => new Promise<Response>(() => {})) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});

beforeEach(() => {
  for (const k of Object.keys(mounts)) delete mounts[Number(k)];
  for (const k of Object.keys(unmounts)) delete unmounts[Number(k)];
  client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function renderCanvas(node?: LayoutNode | Error, maximized = false) {
  if (node instanceof Error) {
    client.getQueryCache().build(client, { queryKey: ["read", PATH] }).setState({ status: "error", error: node });
  } else if (node) {
    client.setQueryData(["read", PATH], node);
  }
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <Canvas deskId="d" maximized={maximized} onMaximize={null} />
        <Sheet />
      </QueryClientProvider>,
    );
  });
}

function observeGrid() {
  const grid = host.querySelector('[data-eid="grid"]')!;
  const records: MutationRecord[] = [];
  // A split's id changing replaces its sash, and a placed popup leaves its glass; what a move may never touch is a pane.
  const panes = (list: MutationRecord[]) => list.filter((r) => [...r.addedNodes, ...r.removedNodes].some((n) => !(n as Element).matches?.('[role="separator"], .popup-glass')));
  const observer = new MutationObserver((list) => records.push(...panes(list)));
  observer.observe(grid, { childList: true });
  return {
    grid,
    drain: async () => {
      await act(async () => {
        await Promise.resolve();
      });
      records.push(...panes(observer.takeRecords()));
      return records.splice(0);
    },
    disconnect: () => observer.disconnect(),
  };
}

test("while the layout loads the canvas draws its pending frame and never the gallery", async () => {
  await renderCanvas();
  const grid = host.querySelector('.grid[data-eid="grid"][data-pending="true"]');
  expect(grid).not.toBeNull();
  expect(grid!.querySelector(":scope > .pane")).not.toBeNull();
  expect(host.querySelector('[data-eid="canvas.empty"]')).toBeNull();
});

test("a not_built pane, and one of a kind no plugin registers, draw the kernel's sentence, else Not built, as one line", async () => {
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 8, stack([1]), split(11, "row", 12, stack([2]), stack([3]))) } },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 2, kind: "gone.kind", state: "not_built", sentence: "Not built: no pane gone.kind" },
      { paneId: 3, kind: "watchlist", state: "not_built", sentence: "Not built: no watchlist here" },
    ],
  });
  const missing = (id: number) => host.querySelector(`[data-pane-id="${id}"] [data-eid="pane.missing"]`);
  const said = (id: number) => missing(id)?.textContent;
  expect(missing(1)).toBeNull();
  expect(said(2)).toBe("Not built: no pane gone.kind");
  expect(said(3)).toBe("Not built: no watchlist here");
  expect(host.querySelector('[data-pane-id="3"] [data-eid="plain.body"]')).toBeNull();
  await renderCanvas({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 8, stack([1]), stack([2])) } }, panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "ghost.kind" }] });
  expect(said(2)).toBe("Not built");
});

test("a no_data pane keeps its body and shows the sentence under its head; ready and null show no status", async () => {
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 8, stack([1]), split(11, "row", 12, stack([2]), stack([3]))) } },
    panes: [
      { paneId: 1, kind: "chart", state: "no_data", sentence: "Needs order book on equities: link Schwab" },
      { paneId: 2, kind: "watchlist", state: "ready", sentence: null },
      { paneId: 3, kind: "watchlist", state: null, sentence: null },
    ],
  });
  const status = (id: number) => host.querySelector(`[data-pane-id="${id}"] [data-eid="pane.state"]`);
  expect(status(1)?.textContent).toBe("Needs order book on equities: link Schwab");
  expect(status(1)?.getAttribute("role")).toBe("status");
  expect(host.querySelector('[data-pane-id="1"] [data-eid="bare.body"]')).not.toBeNull();
  expect(host.querySelector('[data-pane-id="1"] [data-eid="pane.missing"]')).toBeNull();
  for (const id of [2, 3]) {
    expect(status(id)).toBeNull();
    expect(host.querySelector(`[data-pane-id="${id}"] [data-eid="plain.body"]`)).not.toBeNull();
  }
});

test("a pane this Taji cannot read draws its sentence, then why, in place of its body, a kind nobody holds too", async () => {
  const [sentence, unread] = ["This Taji cannot read this pane as it was saved", "root: unknown variant `gauge`"];
  const kinds = ["watchlist", "taji.table", "acme.flow", "taji.view"];
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 8, stack([1]), split(11, "row", 12, stack([2]), split(12, "row", 14, stack([3]), stack([4])))) } },
    panes: kinds.map((kind, i) => ({ paneId: i + 1, kind, props: null, title: null, state: "unread" as const, sentence, unread })),
  });
  for (const id of [1, 2, 3, 4]) {
    expect(host.querySelector<HTMLElement>(`[data-eid="pane"][data-pane-id="${id}"]`)?.dataset.state).toBe("unread");
    const state = host.querySelector(`[data-pane-id="${id}"] [data-eid="pane.state"]`);
    expect([state?.getAttribute("role"), ...[...(state?.children ?? [])].map((line) => line.textContent)]).toEqual(["status", sentence, unread]);
  }
  for (const eid of ["plain.body", "table.body", "pane.missing"]) expect(host.querySelector(`[data-eid="${eid}"]`)).toBeNull();
});

test("a written pane states one condition: checking, waiting and stale say their sentence over the body, fault draws its sentence and three acts in place of the body, live draws none", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  client.setQueryData(["read", "plugins/levels/versions"], { follow: true, head: 3, seated: 3, versions: [1, 2, 3].map((version) => ({ version, at_utc: 0, from: null, hosts: [], note: `v${version}`, sha256: "" })) });
  const written = (paneId: number, state: string, sentence: string | null) => ({ paneId, kind: "watchlist" as const, props: { source: { product: "levels.levels" } }, origin, state: state as never, sentence });
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 6, split(11, "row", 6, stack([1]), stack([2])), split(12, "row", 18, split(13, "row", 15, stack([3]), stack([4])), stack([5]))) } },
    panes: [
      written(1, "checking", "levels@4: checking"),
      written(2, "waiting", "levels@3: waiting for you to link a.example.com"),
      written(3, "stale", "levels@3 no longer loads: its manifest names no product"),
      written(4, "fault", "levels@3 threw at main.py:12: ZeroDivisionError: division by zero"),
      written(5, "live", null),
    ],
  });
  const status = (id: number) => host.querySelector(`[data-pane-id="${id}"] [data-eid="pane.state"]`);
  const body = (id: number) => host.querySelector(`[data-pane-id="${id}"] [data-eid="plain.body"]`);
  const fault = (id: number) => host.querySelector(`[data-pane-id="${id}"] [data-eid="pane.fault"]`);
  expect(status(1)?.textContent).toBe("levels@4: checking");
  expect(status(2)?.querySelector("span")?.textContent).toBe("levels@3: waiting for you to link a.example.com");
  expect(status(2)?.querySelector('[data-eid="pane.state.provider.levels"]')).not.toBeNull();
  expect(status(3)?.textContent).toBe("levels@3 no longer loads: its manifest names no product");
  for (const id of [1, 2]) expect([body(id) !== null, fault(id)]).toEqual([true, null]);
  // Its version no longer loads: its body would only say again, as a refusal, what its line says.
  expect([body(3), fault(3)]).toEqual([null, null]);
  expect(status(4)).toBeNull();
  expect(body(4)).toBeNull();
  expect(fault(4)?.querySelector('[data-eid="pane.fault.sentence"]')?.textContent).toBe("levels@3 threw at main.py:12: ZeroDivisionError: division by zero");
  expect([...fault(4)!.querySelectorAll("button")].map((button) => button.dataset.eid)).toEqual(["pane.fault.fix", "pane.fault.table", "pane.fault.revert"]);
  // Not the focused pane: its keys act on pane 1, so it names none.
  expect(fault(4)!.querySelectorAll("kbd").length).toBe(0);
  expect([status(5), fault(5), body(5) !== null]).toEqual([null, null, true]);
});

test("Show as table turns a faulted pane to its stored rows under its sentence, and back to the fault view", async () => {
  const origin = { origin: "yours" as const, name: "levels@3", badge: null, lead: null, said: null, reach: null };
  const SENTENCE = "levels@3 threw at main.py:12: ZeroDivisionError: division by zero";
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 4, root: stack([4]) } },
    panes: [{ paneId: 4, kind: "watchlist", props: { source: { product: "levels.levels", words: { symbols: "equity:AAPL" } } }, origin, state: "fault", sentence: SENTENCE }],
  });
  const q = (eid: string) => host.querySelector<HTMLElement>(`[data-pane-id="4"] [data-eid="${eid}"]`);
  await act(async () => q("pane.fault.table")!.click());
  expect(q("pane.fault")).toBeNull();
  expect(q("pane.state")?.querySelector("span")?.textContent).toBe(SENTENCE);
  expect(JSON.parse(q("table.body")!.dataset.props!)).toEqual({ source: { product: "levels.levels", words: { symbols: "equity:AAPL", store_only: "1" } } });
  await act(async () => q("pane.fault.table")!.click());
  expect(q("table.body")).toBeNull();
  expect(q("pane.fault.sentence")?.textContent).toBe(SENTENCE);
});

test("a no_data pane that is not a chart fills with its needs: the sentence and each provider that would serve it, a press opening its link sheet", async () => {
  const fred = forms.forms.find((one) => one.plugin === "fred")!;
  client.setQueryData(["read", "link/forms"], { forms: [{ ...fred, plugin: "unusual-whales", form: "unusual-whales", title: "Unusual Whales" }] });
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 8, stack([1]), stack([2])) } },
    panes: [
      { paneId: 1, kind: "watchlist", state: "no_data", sentence: "Needs option flow: link Unusual Whales", would: ["unusual-whales"] },
      { paneId: 2, kind: "watchlist", state: "no_data", sentence: "Needs order book on equities" },
    ],
  });
  const state = (id: number) => host.querySelector<HTMLElement>(`[data-pane-id="${id}"] [data-eid="pane.state"]`);
  expect(state(1)?.hasAttribute("data-fill")).toBe(true);
  expect(host.querySelector('[data-pane-id="1"] [data-eid="plain.body"]')).toBeNull();
  expect(host.querySelector('[data-pane-id="1"] [data-eid="pane.needs.link"]')).toBeNull();
  expect(state(1)?.textContent).toContain("Needs option flow: link Unusual Whales");
  const row = host.querySelector<HTMLElement>('[data-pane-id="1"] [data-eid="pane.state.provider.unusual-whales"]');
  expect(row?.textContent).toBe("Unusual WhalesNeeds a key");
  expect(state(2)?.hasAttribute("data-fill")).toBe(true);
  expect(state(2)?.textContent).toBe("Needs order book on equities");
  expect(host.querySelector('[data-pane-id="2"] [data-eid="plain.body"]')).toBeNull();
  await act(async () => row!.click());
  await until(() => host.querySelector('[data-eid="probe.sheet"]') !== null);
});

test("a view is drawn whatever its parts lack, each of which says its own: no line, no Not built, its body where a ready one's lies", async () => {
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 8, stack([1]), stack([2])) } },
    panes: [
      { paneId: 1, kind: "taji.view", state: "not_built", sentence: "Not built: no product acme.flow" },
      { paneId: 2, kind: "taji.view", state: "no_data", sentence: "Needs economic releases: link FRED", would: ["fred"] },
    ],
  });
  for (const id of [1, 2]) {
    const pane = host.querySelector<HTMLElement>(`[data-eid="pane"][data-pane-id="${id}"]`)!;
    const drawn = ["plain.body", "pane.state", "pane.missing"].map((eid) => pane.querySelector(`[data-eid="${eid}"]`) !== null);
    expect([...drawn, pane.dataset.state]).toEqual([true, false, false, undefined]);
  }
});

test("a no_data chart keeps its body and its one line, with the Link provider menu when providers would serve it", async () => {
  const fred = forms.forms.find((one) => one.plugin === "fred")!;
  client.setQueryData(["read", "link/forms"], { forms: [{ ...fred, plugin: "unusual-whales", form: "unusual-whales", title: "Unusual Whales" }] });
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: stack([1]) } },
    panes: [{ paneId: 1, kind: "chart", state: "no_data", sentence: "Needs option flow", would: ["unusual-whales"] }],
  });
  expect(host.querySelector('[data-eid="pane.state"]')?.hasAttribute("data-fill")).toBe(false);
  expect(host.querySelector('[data-eid="bare.body"]')).not.toBeNull();
  const link = host.querySelector<HTMLElement>('[data-eid="pane.needs.link"]');
  expect(link?.textContent).toBe("Link provider");
  await act(async () => link!.click());
  await until(() => document.querySelector('[data-eid="pane.needs.provider.unusual-whales"]') !== null);
  expect(document.querySelector('[data-eid="pane.needs.provider.unusual-whales"]')?.textContent).toBe("Unusual WhalesNeeds a key");
});

test("each pane is a named region: a chart by its item and interval, any other by its kind's word", async () => {
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 8, stack([1]), stack([2])) } },
    panes: [
      { paneId: 1, kind: "chart", symbol: "equity:AAPL", timeframe: "D" },
      { paneId: 2, kind: "watchlist" },
    ],
  });
  const name = (id: number) => host.querySelector(`section[data-pane-id="${id}"]`)?.getAttribute("aria-label");
  expect(name(1)).toBe("AAPL · D");
  expect(name(2)).toBe("Watchlist");
});

test("a refused layout says so, never empty and never pending", async () => {
  await renderCanvas(new Refused(PATH, 500, { error: "io", reason: "the layout file is unreadable" }));
  expect(host.querySelector('[data-eid="grid.refused"]')).not.toBeNull();
  expect(host.textContent).toContain("Taji could not read this desk's layout.");
  expect(host.querySelector('[data-eid="canvas.empty"]')).toBeNull();
  expect(host.querySelector('[data-pending="true"]')).toBeNull();
});

test("an empty layout draws the gallery in place under Add a pane", async () => {
  await renderCanvas({ ...base, layout: { kind: "empty" }, panes: [] });
  const empty = host.querySelector('[data-eid="canvas.empty"]');
  expect(empty?.querySelector("h2")?.textContent).toBe("Add a pane");
  expect([...empty!.querySelectorAll(".gal-card")].map((card) => card.getAttribute("data-eid"))).toEqual(["gallery.card.chart", "gallery.card.watchlist", "gallery.card.outsider.frame", "gallery.card.taji.table", "gallery.card.taji.view"]);
  expect(host.querySelectorAll('[data-eid="pane"]').length).toBe(0);
  expect(host.querySelector(".drop")?.hasAttribute("hidden")).toBe(true);
});

test("a card's add in an empty layout hands focus to the new pane's head, never to <body>", async () => {
  await renderCanvas({ ...base, layout: { kind: "empty" }, panes: [] });
  host.querySelector<HTMLElement>('[data-eid="gallery.card.chart"]')!.focus();
  // The kernel's answer: the card's pane in the tree, which unmounts the gallery holding focus.
  await act(async () => void client.setQueryData(["read", PATH], { ...base, layout: { kind: "tree", value: { root: stack([1]), focused: 1 } }, panes: [{ paneId: 1, kind: "chart" }] }));
  await until(() => document.activeElement?.closest('[data-pane-id="1"] .pane-head') != null);
  expect(document.activeElement?.closest('[data-pane-id="1"] .pane-head')).not.toBeNull();
});

test("the popup's rectangle: the kind's size within 70% of the canvas at its right edge, then the kept one held to the canvas", () => {
  const size = { w: 480, h: 420 };
  expect(popupBox(null, size, { w: 1000, h: 800 })).toEqual({ w: 480, h: 420, x: 504, y: 190 });
  expect(popupBox(null, size, { w: 500, h: 400 })).toEqual({ w: 350, h: 280, x: 134, y: 60 });
  expect(popupBox({ x: 900, y: -20, w: 300, h: 900 }, size, { w: 1000, h: 800 })).toEqual({ w: 300, h: 800, x: 700, y: 0 });
  expect(popupBox({ x: 1 }, size, { w: 1000, h: 800 })).toEqual(popupBox(null, size, { w: 1000, h: 800 }));
  // An agent's `rect` may be any size: a kept one is held to the least too.
  expect(popupBox({ x: 10, y: 10, w: 0, h: 0 }, size, { w: 1000, h: 800 }, { w: 280, h: 160 })).toEqual({ w: 280, h: 160, x: 10, y: 10 });
});

test("the popup lies at the layout's kept rectangle, held to the canvas; a corner's reset keeps the first one there", async () => {
  const sent: { path: string; body: unknown }[] = [];
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    sent.push({ path: String(input), body: JSON.parse(String(init.body)) });
    return Promise.resolve(new Response(JSON.stringify({ node: PATH }), { status: 200 }));
  }) as typeof fetch;
  const real = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function () {
    return this.matches(".grid") ? ({ x: 0, y: 0, left: 0, top: 0, width: 1000, height: 800, right: 1000, bottom: 800 } as DOMRect) : real.call(this);
  };
  await renderCanvas({
    ...base,
    popup: 7,
    popup_rect: { x: 900, y: 40, w: 300, h: 200 },
    layout: { kind: "tree", value: { focused: 1, root: stack([1]) } },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 7, kind: "watchlist" },
    ],
  });
  const popup = host.querySelector<HTMLElement>('[data-eid="pane"][data-popup]')!;
  expect([popup.style.left, popup.style.top, popup.style.width, popup.style.height]).toEqual(["700px", "40px", "300px", "200px"]);
  await act(async () => void popup.querySelector('[data-eid="popup.resize"]')!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  await until(() => sent.length > 0);
  expect(sent).toEqual([{ path: "/verb/desk/d/layout/popup", body: { kind: "watchlist", rect: { w: 480, h: 420, x: 504, y: 190 } } }]);
  Element.prototype.getBoundingClientRect = real;
  globalThis.fetch = ((_: RequestInfo | URL) => new Promise<Response>(() => {})) as typeof fetch;
});

test("a popup on a fractional canvas keeps whole px: the first rectangle posted rounded", async () => {
  const sent: { path: string; body: unknown }[] = [];
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    sent.push({ path: String(input), body: JSON.parse(String(init.body)) });
    return Promise.resolve(new Response(JSON.stringify({ node: PATH }), { status: 200 }));
  }) as typeof fetch;
  const real = Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect = function () {
    return this.matches(".grid") ? ({ x: 0, y: 0, left: 0, top: 0, width: 1000.5, height: 800, right: 1000.5, bottom: 800 } as DOMRect) : real.call(this);
  };
  await renderCanvas({
    ...base,
    popup: 7,
    popup_rect: null,
    layout: { kind: "tree", value: { focused: 1, root: stack([1]) } },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 7, kind: "watchlist" },
    ],
  });
  const popup = host.querySelector<HTMLElement>('[data-eid="pane"][data-popup]')!;
  expect(popup.style.left).toBe("504.5px");
  await act(async () => void popup.querySelector('[data-eid="popup.resize"]')!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
  await until(() => sent.length > 0);
  expect(sent).toEqual([{ path: "/verb/desk/d/layout/popup", body: { kind: "watchlist", rect: { x: 505, y: 190, w: 480, h: 420 } } }]);
  Element.prototype.getBoundingClientRect = real;
  globalThis.fetch = ((_: RequestInfo | URL) => new Promise<Response>(() => {})) as typeof fetch;
});

test("the popup lies on Taji glass at its rectangle with Place, ✕ and a corner; Escape closes it", async () => {
  const sent: string[] = [];
  globalThis.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
    sent.push(`${String(input)} ${String(init?.body ?? "")}`);
    return new Promise<Response>(() => {});
  }) as typeof fetch;
  await renderCanvas({
    ...base,
    popup: 7,
    layout: { kind: "tree", value: { focused: 1, root: stack([1]) } },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 7, kind: "watchlist" },
    ],
  });
  const popup = host.querySelector<HTMLElement>('[data-eid="pane"][data-popup]')!;
  const glass = host.querySelector<HTMLElement>(".popup-glass")!;
  expect(popup.dataset.paneId).toBe("7");
  expect(glass.getAttribute("aria-hidden")).toBe("true");
  expect([glass.style.left, glass.style.top, glass.style.width, glass.style.height]).toEqual([popup.style.left, popup.style.top, popup.style.width, popup.style.height]);
  for (const eid of ["popup.place", "pane.close", "popup.resize"]) expect(popup.querySelector(`[data-eid="${eid}"]`)).not.toBeNull();
  await act(async () => void popup.querySelector('[data-eid="pane.tools"]')!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  expect(sent.filter((one) => one.includes("layout/close_pane") && one.includes('"pane_id":7')).length).toBe(1);
  globalThis.fetch = ((_: RequestInfo | URL) => new Promise<Response>(() => {})) as typeof fetch;
});

test("a kind's Tools draw in its pane's head, after the title, with the pane's props", async () => {
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 2, root: split(10, "col", 12, stack([5]), stack([2])) } },
    panes: [
      { paneId: 2, kind: "watchlist" },
      { paneId: 5, kind: "chart" },
    ],
  });
  const tools = [...host.querySelectorAll('[data-eid="pane.tools"]')];
  expect(tools.map((one) => one.closest('[data-eid="pane"]')!.getAttribute("data-pane-id"))).toEqual(["2", "5"]);
  expect(tools[0]!.querySelector('[data-eid="plain.tools"]')?.getAttribute("data-active")).toBe("true");
  expect(tools[1]!.childElementCount).toBe(0);
});

test("flat layer places panes from rects() in ascending pane id order, every pane with a head, bare without a .pane-body", async () => {
  await renderCanvas({
    ...base,
    layout: { kind: "tree", value: { focused: 5, root: split(10, "col", 12, stack([5]), stack([2])) } },
    panes: [
      { paneId: 2, kind: "watchlist" },
      { paneId: 5, kind: "chart" },
    ],
  });
  const grid = host.querySelector('[data-eid="grid"]')!;
  const children = [...grid.children];
  expect(children.map((el) => `${el.tagName}:${el.className}`)).toEqual(["SECTION:pane", "SECTION:pane", "DIV:sash", "DIV:drop"]);
  expect(children.slice(0, 2).map((el) => el.getAttribute("data-pane-id"))).toEqual(["2", "5"]);

  const pane2 = children[0] as HTMLElement;
  const pane5 = children[1] as HTMLElement;
  expect(pane5.style.top).toBe("calc(0% + var(--frame-gap) / 2)");
  expect(pane5.style.height).toBe("calc(50% - var(--frame-gap))");
  expect(pane2.style.top).toBe("calc(50% + var(--frame-gap) / 2)");
  expect(pane2.style.height).toBe("calc(50% - var(--frame-gap))");

  expect(pane5.querySelector('[data-eid="bare.body"]')?.parentElement).toBe(pane5);
  expect(pane5.querySelector('[data-eid="pane.head"]')).not.toBeNull();
  expect(pane5.querySelector(".pane-body")).toBeNull();
  expect(pane2.querySelector('[data-eid="pane.head"]')).not.toBeNull();
  expect(pane2.querySelector(".pane-body > [data-eid=\"plain.body\"]")).not.toBeNull();
});

test("the grid carries data-several with two panes beside each other, never with one, one beside an inert tab-mate or one under the popup", async () => {
  const several = () => host.querySelector('[data-eid="grid"]')!.hasAttribute("data-several");
  const panes = [
    { paneId: 1, kind: "chart" },
    { paneId: 2, kind: "watchlist" },
    { paneId: 3, kind: "chart" },
    { paneId: 9, kind: "outsider.frame" },
  ];
  await renderCanvas({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } }, panes });
  expect(several()).toBe(true);
  await renderCanvas({ ...base, layout: { kind: "tree", value: { focused: 1, root: stack([1]) } }, panes });
  expect(several()).toBe(false);
  await renderCanvas({ ...base, popup: 9, layout: { kind: "tree", value: { focused: 1, root: stack([1, 3], 1) } }, panes });
  expect(host.querySelector('section.pane[data-pane-id="3"]')!.hasAttribute("inert")).toBe(true);
  expect(host.querySelector('section.pane[data-pane-id="9"]')!.getAttribute("data-popup")).toBe("true");
  expect(several()).toBe(false);
  await renderCanvas({ ...base, layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1]), stack([2])) } }, panes }, true);
  expect(several()).toBe(false);
});

test("MutationObserver sees no childList record on move_pane, tab switch, or popup placed, and only additions on add_pane", async () => {
  await renderCanvas({
    ...base,
    popup: 9,
    layout: {
      kind: "tree",
      value: {
        focused: 1,
        root: split(10, "row", 12, stack([1, 3], 1), stack([2])),
      },
    },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 2, kind: "watchlist" },
      { paneId: 3, kind: "chart" },
      { paneId: 9, kind: "outsider.frame" },
    ],
  });

  const obs = observeGrid();
  const chart1El = host.querySelector('[data-eid="bare.body"][data-pane="1"]')!;
  const chart3El = host.querySelector('[data-eid="bare.body"][data-pane="3"]')!;
  const frame9El = host.querySelector('iframe[data-pane="9"]')!;

  // Inactive `keep` tab (3) stays mounted with visibility:hidden and inert.
  const pane3 = host.querySelector('section.pane[data-pane-id="3"]') as HTMLElement;
  expect(pane3.style.visibility).toBe("hidden");
  expect(pane3.hasAttribute("inert")).toBe(true);
  expect(chart3El.getAttribute("data-shown")).toBe("false");

  // Popup (9) is centred at 480x420 above tree panes by z-index.
  const pane9 = host.querySelector('section.pane[data-pane-id="9"]') as HTMLElement;
  expect(pane9.getAttribute("data-popup")).toBe("true");
  expect(pane9.style.position).toBe("absolute");
  expect(host.querySelector(".popup-glass")).not.toBeNull();
  expect(Number(pane9.style.zIndex)).toBeGreaterThan(Number((host.querySelector('section.pane[data-pane-id="1"]') as HTMLElement).style.zIndex));

  // 1) move_pane: tree restructured (2 moved left of [1,3], split changed to col).
  await renderCanvas({
    ...base,
    popup: 9,
    layout: {
      kind: "tree",
      value: {
        focused: 1,
        root: split(11, "col", 8, stack([2]), stack([1, 3], 1)),
      },
    },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 2, kind: "watchlist" },
      { paneId: 3, kind: "chart" },
      { paneId: 9, kind: "outsider.frame" },
    ],
  });
  expect(await obs.drain()).toEqual([]);
  expect(host.querySelector('[data-eid="bare.body"][data-pane="1"]')).toBe(chart1El);
  expect(host.querySelector('iframe[data-pane="9"]')).toBe(frame9El);

  // 2) tab switch: active changes from 1 to 3 inside the keep stack.
  await renderCanvas({
    ...base,
    popup: 9,
    layout: {
      kind: "tree",
      value: {
        focused: 3,
        root: split(11, "col", 8, stack([2]), stack([1, 3], 3)),
      },
    },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 2, kind: "watchlist" },
      { paneId: 3, kind: "chart" },
      { paneId: 9, kind: "outsider.frame" },
    ],
  });
  expect(await obs.drain()).toEqual([]);
  const pane1 = host.querySelector('section.pane[data-pane-id="1"]') as HTMLElement;
  expect(pane1.style.visibility).toBe("hidden");
  expect(pane1.hasAttribute("inert")).toBe(true);
  expect(chart1El.getAttribute("data-shown")).toBe("false");
  expect(pane3.style.visibility).toBe("");
  expect(pane3.hasAttribute("inert")).toBe(false);
  expect(chart3El.getAttribute("data-shown")).toBe("true");

  // 3) popup placed into the tree: 9 moves from popup into a split in the tree.
  await renderCanvas({
    ...base,
    popup: null,
    layout: {
      kind: "tree",
      value: {
        focused: 9,
        root: split(11, "col", 8, stack([2]), split(12, "row", 12, stack([1, 3], 3), stack([9]))),
      },
    },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 2, kind: "watchlist" },
      { paneId: 3, kind: "chart" },
      { paneId: 9, kind: "outsider.frame" },
    ],
  });
  expect(await obs.drain()).toEqual([]);
  expect(pane9.hasAttribute("data-popup")).toBe(false);
  expect(host.querySelector('iframe[data-pane="9"]')).toBe(frame9El);
  expect(mounts).toEqual({ 1: 1, 2: 1, 3: 1, 9: 1 });
  expect(unmounts).toEqual({});

  // 4) add_pane: pane 10 added; observer sees only additions.
  await renderCanvas({
    ...base,
    popup: null,
    layout: {
      kind: "tree",
      value: {
        focused: 10,
        root: split(11, "col", 8, stack([2]), split(12, "row", 12, stack([1, 3], 3), split(13, "col", 16, stack([9]), stack([10])))),
      },
    },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 2, kind: "watchlist" },
      { paneId: 3, kind: "chart" },
      { paneId: 9, kind: "outsider.frame" },
      { paneId: 10, kind: "chart" },
    ],
  });
  const addRecords = await obs.drain();
  expect(addRecords.length).toBeGreaterThan(0);
  expect(addRecords.every((r) => r.removedNodes.length === 0 && r.addedNodes.length > 0)).toBe(true);
  expect(
    addRecords.flatMap((r) => [...r.addedNodes]).map((n) => (n as Element).getAttribute("data-pane-id")),
  ).toEqual(["10"]);
  expect(mounts).toEqual({ 1: 1, 2: 1, 3: 1, 9: 1, 10: 1 });
  expect(unmounts).toEqual({});
  obs.disconnect();
});

test("non-keep inactive tab unmounts; maximize gives focused pane whole canvas and hides others like inactive tabs", async () => {
  const twoTabs: LayoutNode = {
    ...base,
    layout: { kind: "tree", value: { focused: 1, root: split(10, "row", 12, stack([1, 2], 1), stack([3])) } },
    panes: [
      { paneId: 1, kind: "chart" },
      { paneId: 2, kind: "watchlist" },
      { paneId: 3, kind: "chart" },
    ],
  };
  await renderCanvas(twoTabs, false);
  expect(host.querySelector('section.pane[data-pane-id="2"]')).toBeNull();
  expect(mounts[2]).toBeUndefined();

  await renderCanvas(twoTabs, true);
  const pane1 = host.querySelector('section.pane[data-pane-id="1"]') as HTMLElement;
  const pane3 = host.querySelector('section.pane[data-pane-id="3"]') as HTMLElement;
  expect(pane1.style.width).toBe("calc(100% - var(--frame-gap))");
  expect(pane1.style.height).toBe("calc(100% - var(--frame-gap))");
  expect(pane3.style.visibility).toBe("hidden");
  expect(pane3.hasAttribute("inert")).toBe(true);
  expect(host.querySelector('[data-eid="bare.body"][data-pane="3"]')?.getAttribute("data-shown")).toBe("false");
  expect(mounts).toEqual({ 1: 1, 3: 1 });
  expect(unmounts).toEqual({});
});
