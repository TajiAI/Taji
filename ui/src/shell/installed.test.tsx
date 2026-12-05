// An installed plugin's pane in a DOM over the fake kernel (`mock/app/kernel.ts`): in Taji's window (the bridge's
// `frames`) the pane wears the row's label and draws its frame; `changed plugins` with the row gone unmounts it and the
// pane says it is not installed, and with the row back it mounts again; on a phone's host it frames the row under the
// phone's frame key; in a local plain browser no frame is made and the pane says where it runs.
import { registerDom, until } from "@taji/kit/test/dom";
import { allowConsoleError } from "@taji/kit/test/quiet";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { Scene } from "../../mock/app/scenes";
import type { PluginRow } from "./installed";

registerDom("http://localhost/app/?n=mock");
// The fake kernel has no link read; the pane under test asks it anyway.
allowConsoleError(/mock kernel: no GET \/read\/link/);
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { items } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { boot, connect, holdFrames, panes, useRegistry } = await import("@taji/plugin/host");
const { forceWebGL } = await import("@taji/kit/art/gl");
const { connect: wirePort } = await import("../../../packages/plugin/frame/channel");
const { served } = await import("../../../packages/plugin/frame/boot");
const { install } = await import("../../mock/app/kernel");
const { default: Installed } = await import("./installed");
const { default: Canvas } = await import("./Canvas");

const OUTSIDER: PluginRow = {
  id: "outsider",
  source: "installed",
  enabled: true,
  claims: ["outsider"],
  verbs: [{ route: "outsider/ask" }],
  ui: { frame: "/plugin/outsider/frame", name: "Outsider", panes: [{ kind: "outsider.levels", label: "Levels", icon: null }], items: [], reads: ["outsider.levels"] },
};
const stack = (paneId: number) => ({ stack: { panes: [paneId], active: paneId } });
const grid = (kinds: string[]) => ({
  chart_pane_id: 1,
  popup: null,
  sync: { symbol: false, interval: false, crosshair: false },
  layout: {
    kind: "tree",
    value: {
      focused: 1,
      root: kinds.length === 1 ? stack(1) : { split: { id: 10, dir: "row", at: 12, a: stack(1), b: stack(2) } },
    },
  },
  panes: kinds.map((kind, i) => ({ paneId: i + 1, kind })),
});
const mock = () => window as unknown as { __tree: Record<string, unknown>; __push(event: string, data: unknown): void };

function Page() {
  useRegistry();
  return (
    <>
      <Installed />
      <Canvas deskId="d" maximized={false} onMaximize={null} />
    </>
  );
}

let root: ReturnType<typeof createRoot> | null = null;
async function open(frames: boolean, plugins: PluginRow[] = [OUTSIDER]) {
  // `ui` is served: unanswered, it is asked again without end (`state/stage.ts`), and `settle` would never see no read in flight.
  install({ id: "installed-test", title: "", url: "", tree: { plugins, ui: { stage: "paper" }, "desk/d/layout": grid(["watchlist", "outsider.levels"]) }, ...(!frames && { browser: true }) } as Scene);
  await boot();
  connect();
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(<QueryClientProvider client={queryClient}><Page /></QueryClientProvider>));
  await settle();
}
/** Inside act, a turn at a time, until `done` holds and a turn passes with no read in flight or landing: an answer
 *  reaches the page on a timer after it lands, and the render it causes may read again. Throws after 500 turns. */
async function settle(done: () => boolean = () => true) {
  let moved = true;
  const off = queryClient.getQueryCache().subscribe(() => (moved = true));
  try {
    for (let turn = 0; turn < 500; turn++) {
      if (!moved && done() && queryClient.isFetching() === 0) return;
      moved = false;
      await until(() => true);
    }
    throw new Error(`settle: not quiet after 500 turns, ${queryClient.isFetching()} reads in flight`);
  } finally {
    off();
  }
}
const pane = () => document.querySelector('[data-kind="outsider.levels"]')!;
async function changed(rows: PluginRow[]) {
  mock().__tree.plugins = rows;
  await act(async () => mock().__push("changed", { path: "plugins" }));
}

beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

test("in Taji's window the pane wears the row's label and draws its frame; gone, it is not installed; back, it mounts", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const frame = pane().querySelector("iframe.framed");
  expect(frame?.getAttribute("src")).toBe("/plugin/outsider/frame");
  expect(frame?.getAttribute("title")).toBe("Outsider");
  expect(frame?.getAttribute("sandbox")).toBe("allow-scripts");
  expect(pane().querySelector('[data-eid="pane.kind"]')?.textContent).toBe("Levels");
  expect(pane().querySelector('[data-eid="pane.kind"]')?.getAttribute("data-tip")).toBe("Outsider, an installed plugin");

  await changed([]);
  await settle(() => pane()?.querySelector("iframe") === null);
  expect(pane().querySelector("iframe")).toBeNull();
  expect(pane().querySelector('[data-eid="pane.missing"]')?.textContent).toBe("outsider.levels is not installed");

  await changed([OUTSIDER]);
  await settle(() => pane()?.querySelector("iframe") !== null);
  expect(pane().querySelector("iframe.framed")?.getAttribute("src")).toBe("/plugin/outsider/frame");
  expect(pane().querySelector('[data-eid="pane.missing"]')).toBeNull();
});

test("in a local plain browser no frame is made and the pane says it runs only in Taji's window", async () => {
  await open(false);
  await settle(() => pane()?.querySelector('[data-eid="framed.off"]') !== null);
  expect(document.querySelector("iframe")).toBeNull();
  expect(pane().querySelector('[data-eid="framed.off"]')?.textContent).toBe("Outsider runs only in Taji's window");
});

test("on a phone's host the pane draws its frame and its icon under the phone's frame key, gl after the key", async () => {
  const key = "0123456789abcdef".repeat(4);
  const happy = (window as unknown as { happyDOM: { setURL(url: string): void } }).happyDOM;
  happy.setURL("https://taji.example.ts.net/app/?n=mock&gl=1");
  holdFrames(key);
  try {
    const iconed = { ...OUTSIDER, ui: { ...OUTSIDER.ui!, panes: [{ ...OUTSIDER.ui!.panes[0]!, icon: "/plugin/outsider/ui/levels.svg" }] } };
    await open(false, [iconed]);
    await settle(() => pane()?.querySelector("iframe") !== null);
    expect(pane().querySelector("iframe.framed")?.getAttribute("src")).toBe(`/plugin/outsider/frame?key=${key}&gl=1`);
    expect(pane().querySelector('[data-eid="framed.off"]')).toBeNull();
    const at = document.body.appendChild(document.createElement("div"));
    const { Icon } = panes().find((one) => one.kind === "outsider.levels")!;
    act(() => createRoot(at).render(<Icon />));
    expect(at.querySelector("image")?.getAttribute("href")).toBe(`/plugin/outsider/ui/levels.svg?key=${key}`);
  } finally {
    forceWebGL(false);
    holdFrames("");
    happy.setURL("http://localhost/app/?n=mock");
  }
});

test("an installed pane's glyph is its package's icon, else its label's first letter", async () => {
  const iconed = { ...OUTSIDER, ui: { ...OUTSIDER.ui!, panes: [{ ...OUTSIDER.ui!.panes[0], icon: "/plugin/outsider/ui/levels.svg" }] } };
  const glyph = () => {
    const at = document.body.appendChild(document.createElement("div"));
    const { Icon } = panes().find((one) => one.kind === "outsider.levels")!;
    act(() => createRoot(at).render(<Icon />));
    return at;
  };
  await open(true, [iconed]);
  expect(glyph().querySelector("image")?.getAttribute("href")).toBe("/plugin/outsider/ui/levels.svg");
  await changed([OUTSIDER]);
  await settle();
  expect(glyph().querySelector(".pane-letter")?.getAttribute("data-letter")).toBe("L");
});

test("an installed composer.command@1 item sends {arg, at} as the 3rd item arg and returns rejections", async () => {
  const row: PluginRow = {
    ...OUTSIDER,
    ui: { ...OUTSIDER.ui!, items: [{ slot: "composer.command@1", id: "outsider.go", label: "Go", order: 0 }, { slot: "composer.command@1", id: "outsider.fail", label: "Fail", order: 1 }] },
  };
  await open(true, [row]);
  const home = document.querySelector<HTMLIFrameElement>('div[hidden] iframe.framed');
  expect(home).not.toBeNull();
  let port!: MessagePort;
  Object.defineProperty(home!, "contentWindow", { value: { postMessage: (_m: unknown, _t: unknown, ports: MessagePort[]) => (port = ports[0]!) } });
  await act(async () => home!.dispatchEvent(new Event("load")));
  const ran: unknown[] = [];
  const toHost = wirePort(
    port,
    served(
      {
        id: "outsider",
        items: [
          { slot: "composer.command@1", id: "outsider.go", order: 0, label: "Go", run: (arg, at) => void ran.push([arg, at]) },
          { slot: "composer.command@1", id: "outsider.fail", order: 1, label: "Fail", run: () => Promise.reject(new Error("bad arg")) },
        ],
      },
      () => {},
      Promise.resolve(),
    ),
  );
  try {
    const [go, fail] = items("composer.command@1").filter((one) => one.id.startsWith("outsider."));
    await go!.run("perf", { deskId: "d", chart: "desk/d/chart/1" });
    expect(ran).toEqual([["perf", { deskId: "d", chart: "desk/d/chart/1" }]]);
    const err = await Promise.resolve(fail!.run("nope", { deskId: "d", chart: null })).then(
      () => null,
      (e: unknown) => e,
    );
    expect(err).toBeInstanceOf(Error);
    expect((err as Error).message).toBe("bad arg");
  } finally {
    toHost.close();
  }
});
