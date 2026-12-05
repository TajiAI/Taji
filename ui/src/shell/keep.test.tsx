// A `keep` pane under a page: one mount across the page and back, hidden and inert meanwhile; a pane without `keep`
// renders nothing there. The window keys under a page and in the shortcuts sheet. A DOM over a fake kernel that answers no request.
import { registerDom } from "@taji/kit/test/dom";
import { afterAll, beforeAll, expect, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act, createElement, useEffect } = await import("react");
const { createRoot } = await import("react-dom/client");
const { mac } = await import("@taji/kit/shell/keymap");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { usePaneShown } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { register } = await import("@taji/plugin/host");

const lives = { chart: [0, 0], book: [0, 0] };
/** A pane body that counts its mounts and unmounts and says whether it is shown. */
const counted = (kind: keyof typeof lives) =>
  function Body() {
    const shown = usePaneShown();
    useEffect(() => {
      lives[kind][0]!++;
      return () => void lives[kind][1]!++;
    }, []);
    return <i data-eid={`test.${kind}`} data-shown={String(shown)} />;
  };
register([
  {
    id: "stub",
    panes: [
      { kind: "chart", label: "Chart", Icon: () => <i />, bare: true, keep: true, Body: counted("chart") },
      { kind: "book", label: "Book", Icon: () => <i />, Body: counted("book") },
    ],
    pages: [{ id: "page", label: "Page", order: 10, Body: () => <i data-eid="test.page" /> }],
    commands: { "chart.wantSelected@1": () => {} },
  },
]);
const { default: Frame } = await import("./Frame");

const reported = console.error;
beforeAll(() => {
  // A read the fake kernel never answers leaves its seeded answer standing.
  globalThis.fetch = ((_: RequestInfo | URL) => new Promise<Response>(() => {})) as typeof fetch;
  console.error = () => {};
});
afterAll(() => {
  console.error = reported;
});

const LAYOUT: LayoutNode = {
  chart_pane_id: 1,
  popup: null,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: {
    kind: "tree",
    value: {
      focused: 1,
      root: { split: { id: 10, dir: "col", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } },
    },
  },
  panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "book" }],
};

const at = (eid: string) => document.querySelector(`[data-eid="${eid}"]`);

test("the chart keeps its one mount across a page and back, hidden and inert under it; the book unmounts and remounts", async () => {
  queryClient.setQueryData(["read", "desk/d/layout"], LAYOUT);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const show = (view: string) =>
    act(async () =>
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view={view} onView={() => {}} undecided={false} refused={null} />,
        ),
      ),
    );
  await show("desk");
  expect(lives).toEqual({ chart: [1, 0], book: [1, 0] });
  expect(at("test.chart")?.getAttribute("data-shown")).toBe("true");

  await show("page");
  expect(at("test.page")).not.toBeNull();
  expect(lives).toEqual({ chart: [1, 0], book: [1, 1] });
  expect(at("test.chart")?.getAttribute("data-shown")).toBe("false");
  expect(at("test.book")).toBeNull();
  const stage = at("test.chart")!.closest(".fr-chart") as HTMLElement;
  expect(stage.hasAttribute("inert")).toBe(true);
  expect(stage.style.visibility).toBe("hidden");

  await show("desk");
  expect(at("test.page")).toBeNull();
  expect(lives).toEqual({ chart: [1, 0], book: [2, 1] });
  expect(at("test.chart")?.getAttribute("data-shown")).toBe("true");
  expect((at("test.chart")!.closest(".fr-chart") as HTMLElement).hasAttribute("inert")).toBe(false);
  await act(async () => root.unmount());
});

test("⌘W, ⌘\\ and ⌘T act on the desk shown, never on the one a page hides", async () => {
  queryClient.setQueryData(["read", "desk/d/layout"], LAYOUT);
  const posted: string[] = [];
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    posted.push(String(url));
    // Answered, so a post queued behind it goes out.
    return Promise.resolve(new Response("{}", { status: 200, headers: { "content-type": "application/json" } }));
  }) as typeof fetch;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const show = (view: string) =>
    act(async () =>
      root.render(
        createElement(
          QueryClientProvider,
          { client: queryClient },
          <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view={view} onView={() => {}} undecided={false} refused={null} />,
        ),
      ),
    );
  const press = (key: string, code: string) => act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key, code, metaKey: mac(), ctrlKey: !mac(), bubbles: true })));
  await show("page");
  await press("w", "KeyW");
  await press("\\", "Backslash");
  await press("t", "KeyT");
  expect(posted).toEqual([]);
  await show("desk");
  await press("w", "KeyW");
  expect(posted.length).toBe(1);
  await act(async () => root.unmount());
});

test("in the shortcuts sheet's search, ⌘/ closes the sheet and ⌘W closes the focused pane", async () => {
  queryClient.setQueryData(["read", "desk/d/layout"], LAYOUT);
  const posted: string[] = [];
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    posted.push(String(url));
    // Answered, so a post queued behind it goes out.
    return Promise.resolve(new Response("{}", { status: 200, headers: { "content-type": "application/json" } }));
  }) as typeof fetch;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root.render(
      createElement(
        QueryClientProvider,
        { client: queryClient },
        <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view="desk" onView={() => {}} undecided={false} refused={null} />,
      ),
    ),
  );
  const press = (on: EventTarget, key: string, code: string) =>
    act(async () => void on.dispatchEvent(new KeyboardEvent("keydown", { key, code, metaKey: mac(), ctrlKey: !mac(), bubbles: true })));
  await press(window, "/", "Slash");
  const find = at("shortcuts.find");
  expect(find).not.toBeNull();
  await press(find!, "w", "KeyW");
  expect(posted.length).toBe(1);
  await press(find!, "/", "Slash");
  expect(at("shortcuts.find")).toBeNull();
  await act(async () => root.unmount());
});
