// What the canvas hands each body as the chart it follows and whether it is linked, over the `link-groups` scene's layout.
import { registerDom } from "@taji/kit/test/dom";
import { afterAll, beforeAll, expect, test } from "bun:test";
import type { Dir, LayoutNode, Node } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { register } = await import("@taji/plugin/host");

const Body = ({ chart, linked }: { chart: string | null; linked: boolean }) => <i data-eid="body" data-chart={chart ?? ""} data-linked={linked} />;
const kinds = ["chart", "watchlist", "ladder", "book"].map((kind) => ({ kind, label: kind, Icon: () => <i />, link: true as const, Body }));
register([{ id: "follow-stub", panes: kinds }]);
const { default: Canvas } = await import("./Canvas");

const stack = (panes: number[]): Node => ({ stack: { panes, active: panes[0]! } });
const split = (id: number, dir: Dir, at: number, a: Node, b: Node): Node => ({ split: { id, dir, at, a, b } });

// Chart 1 in 🔶, chart 2 in 🍀 and focused, a 🔶 watchlist and ladder, an unlinked ladder, a 💧 book with no 💧 chart.
const layout: LayoutNode = {
  layout: {
    kind: "tree",
    value: { focused: 2, root: split(10, "row", 10, split(11, "col", 12, stack([1]), stack([2])), split(12, "row", 16, split(13, "col", 12, stack([3]), stack([6])), split(14, "row", 20, stack([4]), stack([5])))) },
  },
  popup: null,
  chart_pane_id: 2,
  sync: { symbol: false, interval: false, crosshair: false },
  panes: [
    { paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m", link: "rhomb" },
    { paneId: 2, kind: "chart", symbol: "NVDA", timeframe: "5m", link: "leaf" },
    { paneId: 3, kind: "watchlist", link: "rhomb" },
    { paneId: 4, kind: "ladder", link: "rhomb" },
    { paneId: 5, kind: "ladder" },
    { paneId: 6, kind: "book", link: "drop" },
  ],
};

const realFetch = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});

test("each body is handed its group's first chart and linked, the focused chart when unlinked or idle, and a chart (a member, linked) the focused one", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "desk/d/layout"], layout);
  const host = document.body.appendChild(document.createElement("div"));
  await act(async () =>
    createRoot(host).render(
      <QueryClientProvider client={client}>
        <Canvas deskId="d" maximized={false} onMaximize={() => {}} />
      </QueryClientProvider>,
    ),
  );
  const handed = (id: number) => {
    const body = host.querySelector(`section.pane[data-pane-id="${id}"] [data-eid="body"]`) as HTMLElement;
    return [body.dataset.chart, body.dataset.linked];
  };
  const one = "desk/d/chart/1";
  const two = "desk/d/chart/2";
  expect(handed(3)).toEqual([one, "true"]);
  expect(handed(4)).toEqual([one, "true"]);
  expect(handed(5)).toEqual([two, "false"]);
  expect(handed(6)).toEqual([two, "false"]);
  expect(handed(1)).toEqual([two, "true"]);
  expect(handed(2)).toEqual([two, "true"]);
});
