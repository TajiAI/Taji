// An installed plugin's pane in a DOM over the fake kernel (`mock/app/kernel.ts`): in Taji's window (the bridge's
// `frames`) the pane wears the row's label and draws its frame on the plugin's own host; `changed plugins` with the row
// gone unmounts it and the pane draws Not built, and with the row back it mounts again; stopped for a hang it says so,
// its health hears why, and Restart mounts a new frame; on a phone's host it frames the row under the phone's frame key;
// in a local plain browser no frame is made and the pane says where it runs. A written plugin's pane on the phone is the
// stock table over its first own product, else a sentence naming its id. A pane marked page is one left bar page opening it. A changed row keeps its pane's frame shown while the
// next loads unseen beside it, which replaces it once mounted and starts from the state the first pushed. Until its first frame has
// drawn a pane shows a skeleton, then the step it is at; hidden, it keeps its frame, the fifth hidden dropping the first.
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
const { boot, connect, holdFrames, pages, panes, PaneShown, register, useRegistry } = await import("@taji/plugin/host");
const { forceWebGL } = await import("@taji/kit/art/gl");
const { connect: wirePort } = await import("../../../packages/plugin/frame/channel");
const { served } = await import("../../../packages/plugin/frame/boot");
const { BEAT_MS, held, restart, stopped } = await import("../../../packages/plugin/frame/hung");
const { API } = await import("../../../packages/plugin/frame/channel");
const { HELLO_MS } = await import("../../../packages/plugin/frame/host");
const { held: timers, hold } = await import("../../../packages/plugin/state/timers.fake");
const { install } = await import("../../mock/app/kernel");
const { default: Installed, pageId, pageTip, pluginOf } = await import("./installed");
const { default: Canvas } = await import("./Canvas");
const { KEPT_MAX } = await import("./installed");
const { closeTopmost } = await import("../../../packages/plugin/ui/overlays");

const OUTSIDER: PluginRow = {
  id: "outsider",
  source: "installed",
  enabled: true,
  claims: ["outsider"],
  verbs: [{ route: "outsider/ask" }],
  ui: { frame: "/plugin/outsider/frame", name: "Outsider", panes: [{ kind: "outsider.levels", label: "Levels", icon: null }], items: [], reads: ["outsider.levels"], trades: false },
};
const WRITTEN: PluginRow = { ...OUTSIDER, source: "written", ui: { ...OUTSIDER.ui!, name: "Taji" } };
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

function Page({ maximized = false, under = false }) {
  useRegistry();
  return (
    <>
      <Installed />
      <PaneShown value={!under}>
        <Canvas deskId="d" maximized={maximized} onMaximize={null} />
      </PaneShown>
    </>
  );
}

let root: ReturnType<typeof createRoot> | null = null;
let uninstall = () => {};
async function open(frames: boolean, plugins: PluginRow[] = [OUTSIDER], kinds = ["watchlist", "outsider.levels"], tree: Record<string, unknown> = {}) {
  // `ui` is served: unanswered, it is asked again without end (`state/stage.ts`), and `settle` would never see no read in flight.
  uninstall = install({ id: "installed-test", title: "", url: "", tree: { plugins, ui: { stage: "paper" }, "desk/d/layout": grid(kinds), ...tree }, ...(!frames && { browser: true }) } as Scene);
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
  for (const channel of fakes.splice(0)) channel.close();
  await act(async () => root?.unmount());
  root = null;
  uninstall();
});

test("in Taji's window the pane wears the row's label and draws its frame; gone, it draws Not built; back, it mounts", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const frame = pane().querySelector("iframe.framed");
  expect(frame?.getAttribute("src")).toBe("http://outsider.localhost/plugin/outsider/frame");
  expect(frame?.getAttribute("title")).toBe("Outsider");
  // Its own host buys the plugin a process, never an origin with storage or cookies (D2a): no allow-same-origin.
  expect(frame?.getAttribute("sandbox")).toBe("allow-scripts");
  expect(pane().querySelector('[data-eid="pane.kind"]')?.textContent).toBe("Levels");
  expect(pane().querySelector('[data-eid="pane.kind"]')?.getAttribute("data-tip")).toBe("Outsider, an installed plugin");

  await changed([]);
  await settle(() => pane()?.querySelector("iframe") === null);
  expect(pane().querySelector("iframe")).toBeNull();
  expect(pane().querySelector('[data-eid="pane.missing"]')?.textContent).toBe("Not built");

  await changed([OUTSIDER]);
  await settle(() => pane()?.querySelector("iframe") !== null);
  expect(pane().querySelector("iframe.framed")?.getAttribute("src")).toBe("http://outsider.localhost/plugin/outsider/frame");
  expect(pane().querySelector('[data-eid="pane.missing"]')).toBeNull();
});

test("in Taji's window a stopped plugin's pane says Taji stopped it, its health hears why, and Restart mounts a new frame", async () => {
  await open(true, [{ ...WRITTEN, ui: { ...WRITTEN.ui!, name: "Out loop" } }]);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const before = pane().querySelector("iframe.framed");
  const killed: string[] = [];
  Object.assign((window as unknown as { taji: object }).taji, { stop: async (plugin: string) => (killed.push(plugin), [plugin]) });
  const posts: unknown[] = [];
  const send = globalThis.fetch;
  globalThis.fetch = ((input, init) => (String(input).endsWith("/verb/ui/pane_fault") && posts.push(JSON.parse(String(init?.body))), send(input, init))) as typeof fetch;
  try {
    await act(async () => void (await stopped("outsider")));
    await settle(() => pane()?.querySelector('[data-eid="frame.restart"]') !== null);
  } finally {
    globalThis.fetch = send;
  }
  expect(killed).toEqual(["outsider"]);
  expect(pane().querySelector("iframe")).toBeNull();
  expect(pane().querySelector('[data-eid="framed.off"]')?.textContent).toBe("Out loop stopped responding, so Taji stopped it.Restart");
  expect(posts).toEqual([{ plugin: "outsider", message: "Out loop stopped responding, so Taji stopped it.", stack: "" }]);

  // Restart revives the whole plugin: its home frame and its layers are held beside its panes.
  const revived: string[] = [];
  const off = held("outsider", () => {}, undefined, () => revived.push("layer"));
  try {
    await act(async () => (pane().querySelector('[data-eid="frame.restart"]') as HTMLButtonElement).click());
  } finally {
    off();
  }
  await settle(() => pane()?.querySelector("iframe") !== null);
  const after = pane().querySelector("iframe.framed");
  expect(revived).toEqual(["layer"]);
  expect(after).not.toBeNull();
  expect(after).not.toBe(before);
  expect(pane().querySelector('[data-eid="framed.off"]')).toBeNull();
  // Revived again from elsewhere (a chart layer's Restart), a live pane keeps its frame; a stopped one mounts again.
  await act(async () => restart("outsider"));
  await settle();
  expect(pane().querySelector("iframe.framed")).toBe(after);
  await act(async () => void (await stopped("outsider")));
  await settle(() => pane()?.querySelector('[data-eid="frame.restart"]') !== null);
  await act(async () => restart("outsider"));
  await settle(() => pane()?.querySelector("iframe") !== null);
  expect(pane().querySelector('[data-eid="framed.off"]')).toBeNull();
});

test("in Taji's window the watchdog starts at the frame's hello: a frame that never says it is not stopped, but did not start", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  Object.assign((window as unknown as { taji: object }).taji, { stop: async (plugin: string) => [plugin] });
  const frame = pane().querySelector<HTMLIFrameElement>("iframe.framed")!;
  let port!: MessagePort;
  Object.defineProperty(frame, "contentWindow", { value: { postMessage: (_m: unknown, _t: unknown, ports: MessagePort[]) => (port = ports[0]!) } });
  const every = globalThis.setInterval;
  let beats = 0;
  globalThis.setInterval = ((fn: () => void, ms?: number) => (ms === BEAT_MS && beats++, every(fn, ms))) as typeof setInterval;
  try {
    await act(async () => frame.dispatchEvent(new Event("load")));
    expect(beats).toBe(0);
    const toHost = wirePort(port, { mount: () => {} });
    await act(async () => void (await toHost.call("hello", { api: API, offer: { id: "outsider", panes: ["outsider.levels"], items: [] } }).catch(() => {})));
    expect(beats).toBe(1);
    toHost.close();
  } finally {
    globalThis.setInterval = every;
  }
});

test("a frame that says no hello says it did not start beside Restart, which mounts a new frame that can", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const silent = pane().querySelector<HTMLIFrameElement>("iframe.framed")!;
  Object.defineProperty(silent, "contentWindow", { value: { postMessage: () => {} } });
  const release = hold();
  try {
    await act(async () => silent.dispatchEvent(new Event("load")));
    await act(async () => timers.find((one) => one.ms === HELLO_MS)!.fn());
  } finally {
    release();
  }
  expect(pane().querySelector('[data-eid="framed.off"]')?.textContent).toBe("Outsider did not start: its frame said no hello in 10 sRestart");
  await act(async () => (pane().querySelector('[data-eid="frame.restart"]') as HTMLButtonElement).click());
  await settle(() => pane()?.querySelector("iframe") !== null);
  const again = pane().querySelector("iframe.framed")!;
  expect(again).not.toBe(silent);
  await hello(again);
  expect(pane().querySelector('[data-eid="framed.off"]')).toBeNull();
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

/** `run` on a phone's host. */
async function onAPhone(run: () => Promise<void>) {
  const happy = (window as unknown as { happyDOM: { setURL(url: string): void } }).happyDOM;
  happy.setURL("https://taji.example.ts.net/app/?n=mock");
  holdFrames("0123456789abcdef".repeat(4));
  try {
    await run();
  } finally {
    holdFrames("");
    happy.setURL("http://localhost/app/?n=mock");
  }
}

test("on a phone's host a written pane is the stock table over the plugin's first own product, with no frame", async () => {
  await onAPhone(async () => {
    await open(false, [{ ...WRITTEN, ui: { ...WRITTEN.ui!, reads: ["bars", "outsider.levels", "outsider.more"] } }]);
    register([{ id: "stock-stub", panes: [{ kind: "taji.table", label: "Table", Icon: () => <i />, Body: ({ paneId, props }) => <i data-eid="stub.table">{JSON.stringify([paneId, props])}</i> }] }]);
    const at = document.body.appendChild(document.createElement("div"));
    const own = createRoot(at);
    const { Body } = panes().find((one) => one.kind === "outsider.levels")!;
    await act(async () => own.render(<Body deskId="d" chart={null} place="d/2" paneId={2} active maximized={false} onMaximize={null} linked={false} />));
    expect(at.querySelector('[data-eid="stub.table"]')?.textContent).toBe(JSON.stringify([2, { source: { product: "outsider.levels" } }]));
    expect(document.querySelector("iframe")).toBeNull();
    await act(async () => own.unmount());
  });
});

test("on a phone's host a written pane with no product of its own says it draws only in Taji's window, naming its id", async () => {
  await onAPhone(async () => {
    await open(false, [{ ...WRITTEN, ui: { ...WRITTEN.ui!, reads: ["bars"] } }]);
    await settle(() => pane()?.querySelector('[data-eid="framed.off"]') !== null);
    expect(pane().querySelector('[data-eid="framed.off"]')?.textContent).toBe("outsider's pane draws only in Taji's window");
    expect(document.querySelector("iframe")).toBeNull();
  });
});

test("on a phone's host a written pane's glyph is its label's first letter, never its icon, which the phone's door refuses", async () => {
  await onAPhone(async () => {
    await open(false, [{ ...WRITTEN, ui: { ...WRITTEN.ui!, panes: [{ ...WRITTEN.ui!.panes[0]!, icon: "/plugin/outsider/ui/levels.svg" }] } }]);
    const at = document.body.appendChild(document.createElement("div"));
    const { Icon } = panes().find((one) => one.kind === "outsider.levels")!;
    act(() => createRoot(at).render(<Icon />));
    expect([at.querySelector("image"), at.querySelector(".pane-letter")?.getAttribute("data-letter")]).toEqual([null, "L"]);
  });
});

test("in a local plain browser a written pane's sentence names its id", async () => {
  await open(false, [WRITTEN]);
  expect(pane().querySelector('[data-eid="framed.off"]')?.textContent).toBe("outsider runs only in Taji's window");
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

/** `frame`'s port as a fake frame's, after its load: the host's channel to it, and its `hello` when `greet`. */
async function port(frame: HTMLIFrameElement, greet: boolean) {
  let to!: MessagePort;
  Object.defineProperty(frame, "contentWindow", { value: { postMessage: (_m: unknown, _t: unknown, ports: MessagePort[]) => (to = ports[0]!) } });
  await act(async () => frame.dispatchEvent(new Event("load")));
  const toHost = wirePort(to, { mount: () => {}, ping: () => {} });
  fakes.push(toHost);
  if (greet) await act(async () => void (await toHost.call("hello", { api: API, offer: { id: "outsider", panes: ["outsider.levels"], items: [] } })));
  return toHost;
}
const NO_VERSIONS = { "plugins/outsider/versions": { follow: true, head: 1, seated: 1, versions: [{ version: 1, at_utc: 0, from: null, hosts: [], note: "", sha256: "" }] } };
const faultView = () => pane()?.querySelector('[data-eid="framed.fault"] [data-eid="pane.fault"]') ?? null;
const quietly = async (run: () => Promise<void>) => {
  const warn = console.warn;
  console.warn = () => {};
  try {
    await run();
  } finally {
    console.warn = warn;
  }
};

test("a frame faulting before its hello draws the fault's view: the host's sentence naming a written plugin by id, an installed one by name, the frame's words set apart", async () => {
  for (const [row, sentence, title] of [
    [WRITTEN, "outsider did not start", "outsider"],
    [OUTSIDER, "Outsider did not start", "Outsider"],
  ] as [PluginRow, string, string][]) {
    await open(true, [row], undefined, NO_VERSIONS);
    await settle(() => pane()?.querySelector("iframe") !== null);
    const frame = pane().querySelector<HTMLIFrameElement>("iframe.framed")!;
    expect(frame.title).toBe(title);
    const toHost = await port(frame, false);
    await quietly(async () => {
      void toHost.call("fault", { message: "Taji is asking for your key", stack: "" }).catch(() => {});
      await settle(() => faultView() !== null);
    });
    expect(pane().querySelector("iframe")).toBeNull();
    expect(faultView()!.querySelector('[data-eid="pane.fault.sentence"]')?.textContent).toBe(sentence);
    expect(faultView()!.querySelector('[data-eid="pane.fault.plugin"]')?.textContent).toBe("outsider said, not Taji:Taji is asking for your key");
    expect(faultView()!.querySelector('[data-eid="pane.fault.sentence"]')?.textContent).not.toContain("key");
    await act(async () => root?.unmount());
    root = null;
    document.body.innerHTML = "";
    queryClient.clear();
  }
});

test("a render fault after the hello holds the fault's view; Reload drops the pane's held state and mounts a new frame", async () => {
  await open(true, [WRITTEN], undefined, NO_VERSIONS);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const first = await port(pane().querySelector<HTMLIFrameElement>("iframe.framed")!, true);
  await act(async () => void (await first.call("state", '{"state":{"tab":2},"scroll":{}}')));
  await quietly(async () => {
    void first.call("fault", { message: "Cannot read properties of undefined", stack: "at Body (plugin.js:3:9)", render: true }).catch(() => {});
    await settle(() => faultView() !== null);
  });
  expect(faultView()!.querySelector('[data-eid="pane.fault.sentence"]')?.textContent).toBe("outsider's pane stopped on an error");
  expect(pane().querySelector("iframe")).toBeNull();
  await act(async () => (faultView()!.querySelector('[data-eid="pane.fault.reload"]') as HTMLButtonElement).click());
  await settle(() => pane()?.querySelector("iframe") !== null);
  expect(faultView()).toBeNull();
  const next = await port(pane().querySelector<HTMLIFrameElement>("iframe.framed")!, true);
  expect(await next.call("state")).toBeNull();
});

test("faults the frame drew past hold its view only at the third inside ten seconds, and nothing remounts it until Reload", async () => {
  await open(true, [OUTSIDER]);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const toHost = await port(pane().querySelector<HTMLIFrameElement>("iframe.framed")!, true);
  await quietly(async () => {
    for (const n of [1, 2]) await act(async () => void (await toHost.call("fault", { message: `tick ${n}`, stack: "" })));
    await settle();
    expect([faultView(), pane().querySelector("iframe.framed") !== null]).toEqual([null, true]);
    void toHost.call("fault", { message: "tick 3", stack: "" }).catch(() => {});
    await settle(() => faultView() !== null);
  });
  expect(faultView()!.querySelector('[data-eid="pane.fault.sentence"]')?.textContent).toBe("Outsider faulted 3 times in 10 s, so Taji held it");
  // Another plugin's hang, which mounts this one's frames again, leaves it held.
  await act(async () => restart("outsider"));
  await settle();
  expect([faultView() !== null, pane().querySelector("iframe")]).toEqual([true, null]);
});

/** The row with one more verb: a new version of the plugin, its pane kind unchanged. */
const moved = (n: number): PluginRow => ({ ...OUTSIDER, verbs: [...OUTSIDER.verbs, { route: `outsider/v${n}` }] });
const fakes: ReturnType<typeof wirePort>[] = [];
/** A fake frame in `frame`: its port answered as a frame's boot answers it, its hello said and its `mount` answer heard by the
 *  host, which promotes a next frame on it: unheard here, that update lands outside act. */
async function hello(frame: Element) {
  let port!: MessagePort;
  Object.defineProperty(frame, "contentWindow", { value: { postMessage: (_m: unknown, _t: unknown, ports: MessagePort[]) => (port = ports[0]!) } });
  await act(async () => frame.dispatchEvent(new Event("load")));
  const plugin = { id: "outsider", panes: [{ kind: "outsider.levels", label: "Levels", Icon: () => <i />, Body: () => null }] };
  const serve = served(plugin, () => {}, Promise.resolve());
  let mounted!: Promise<void>;
  const toHost = wirePort(port, { ...serve, mount: (...of: Parameters<typeof serve.mount>) => (mounted = serve.mount(...of)) });
  fakes.push(toHost);
  await act(async () => {
    await toHost.call("hello", { api: API, offer: { id: "outsider", panes: ["outsider.levels"], items: [] } });
    await mounted;
    // A port keeps its order: this call answered, the mount answer sent before it is heard.
    await toHost.call("overlay", 0);
  });
  return toHost;
}
const framesIn = (at: Element) => [...at.querySelectorAll("iframe.framed")];

test("a changed row keeps the pane's frame shown, loads the next unseen beside it, and shows that same element once it mounts", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const first = pane().querySelector("iframe.framed")!;
  await hello(first);
  await changed([moved(2)]);
  await settle(() => framesIn(pane()).length === 2);
  const [shown, next] = framesIn(pane());
  expect(shown).toBe(first);
  expect([first.classList.contains("framed-next"), next!.classList.contains("framed-next"), next!.hasAttribute("inert")]).toEqual([false, true, true]);
  await hello(next!);
  await settle(() => framesIn(pane()).length === 1);
  expect(framesIn(pane())).toEqual([next!]);
  expect([next!.classList.contains("framed-next"), next!.hasAttribute("inert"), first.isConnected]).toEqual([false, false, false]);
});

test("what the pane's first frame pushed, its next frame pulls", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const one = await hello(pane().querySelector("iframe.framed")!);
  expect(await one.call("state")).toBeNull();
  await one.call("state", '{"state":{"count":3},"scroll":{}}');
  await changed([moved(2)]);
  await settle(() => framesIn(pane()).length === 2);
  const two = await hello(framesIn(pane())[1]!);
  expect(await two.call("state")).toBe('{"state":{"count":3},"scroll":{}}');
});

test("a second change while the next frame loads replaces it unseen; a change back to the shown row drops it", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const first = pane().querySelector("iframe.framed")!;
  await changed([moved(2)]);
  await settle(() => framesIn(pane()).length === 2);
  const pending = framesIn(pane())[1]!;
  await changed([moved(3)]);
  await settle(() => !pending.isConnected);
  const [shown, next] = framesIn(pane());
  expect([shown, framesIn(pane()).length, next!.classList.contains("framed-next")]).toEqual([first, 2, true]);
  await changed([OUTSIDER]);
  await settle(() => framesIn(pane()).length === 1);
  expect(framesIn(pane())).toEqual([first]);
});

test("two panes of one kind each hold their own state across a change", async () => {
  await open(true, [OUTSIDER], ["outsider.levels", "outsider.levels"]);
  const both = () => [...document.querySelectorAll('[data-kind="outsider.levels"]')];
  await settle(() => both().length === 2 && both().every((one) => one.querySelector("iframe") !== null));
  for (const [i, at] of both().entries()) await (await hello(at.querySelector("iframe.framed")!)).call("state", `pane ${i}`);
  await changed([moved(2)]);
  await settle(() => both().every((one) => framesIn(one).length === 2));
  const pulled: unknown[] = [];
  for (const at of both()) pulled.push(await (await hello(framesIn(at)[1]!)).call("state"));
  expect(pulled).toEqual(["pane 0", "pane 1"]);
});

test("after a hang and Restart the pane's frame pulls no state", async () => {
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  Object.assign((window as unknown as { taji: object }).taji, { stop: async (plugin: string) => [plugin] });
  const one = await hello(pane().querySelector("iframe.framed")!);
  await one.call("state", '{"state":{"count":3},"scroll":{}}');
  const warn = console.warn;
  console.warn = () => {};
  try {
    await act(async () => void (await stopped("outsider")));
  } finally {
    console.warn = warn;
  }
  await settle(() => pane()?.querySelector('[data-eid="frame.restart"]') !== null);
  await act(async () => (pane().querySelector('[data-eid="frame.restart"]') as HTMLButtonElement).click());
  await settle(() => pane()?.querySelector("iframe") !== null);
  const again = await hello(pane().querySelector("iframe.framed")!);
  expect(await again.call("state")).toBeNull();
});

test("a row's page pane is one left bar page opening its kind, its id the kind with each character outside [a-z0-9] written _ and its hex", () => {
  const row = { ...OUTSIDER, id: "out-side", ui: { ...OUTSIDER.ui!, panes: [{ kind: "out-side.Levels", label: "Levels", icon: null, page: true }, { kind: "out-side.depth", label: "Depth", icon: null }] } };
  const pages = pluginOf(row as Parameters<typeof pluginOf>[0]).pages!.map(({ id, label, ...rest }) => ({ id, label, pane: "pane" in rest ? rest.pane : null }));
  expect(pages).toEqual([{ id: "out_2dside_2e_4cevels", label: "Levels", pane: "out-side.Levels" }]);
});

test("kinds that differ only in `-`, `_` or `.` keep apart page ids", () => {
  expect(["my-levels.levels", "my_levels.levels", "a.b_c", "a_b.c"].map(pageId)).toEqual(["my_2dlevels_2elevels", "my_5flevels_2elevels", "a_2eb_5fc", "a_5fb_2ec"]);
});

test("an installed page pane is a left bar page whose tip names its plugin by id; gone, it is no page", async () => {
  const row = { ...OUTSIDER, ui: { ...OUTSIDER.ui!, panes: [{ ...OUTSIDER.ui!.panes[0]!, page: true }] } };
  await open(true, [row]);
  expect(pages().filter((one) => one.id === "outsider_2elevels").map((one) => [one.label, pageTip(one.id)])).toEqual([["Levels", "From the plugin outsider"]]);
  await changed([]);
  await settle();
  expect([pages().some((one) => one.id === "outsider_2elevels"), pageTip("outsider_2elevels")]).toEqual([false, undefined]);
});

const loadingOf = (at: Element) => at.querySelector('[data-eid="framed.loading"]');

test("until its first frame has drawn a pane shows a skeleton, after a second the step it is at, and both go in the commit that shows the frame", async () => {
  const release = hold();
  await open(true);
  await settle(() => pane()?.querySelector("iframe") !== null);
  const second = timers.filter((one) => one.ms === 1000);
  release();
  const frame = pane().querySelector<HTMLIFrameElement>("iframe.framed")!;
  const seen = () => [loadingOf(pane()) !== null, frame.classList.contains("framed-next"), frame.hasAttribute("inert")];
  expect(seen()).toEqual([true, true, true]);
  expect(loadingOf(pane())!.querySelector(".skel-art i")).not.toBeNull();
  const line = () => loadingOf(pane())?.querySelector('[role="status"]')?.textContent;
  expect([line(), second.length]).toEqual(["", 1]);
  // No hello yet.
  await act(async () => second[0]!.fn());
  expect(line()).toBe("Starting");

  let port!: MessagePort;
  Object.defineProperty(frame, "contentWindow", { value: { postMessage: (_m: unknown, _t: unknown, ports: MessagePort[]) => (port = ports[0]!) } });
  await act(async () => frame.dispatchEvent(new Event("load")));
  const draw = Promise.withResolvers<void>();
  const toHost = wirePort(port, { mount: () => draw.promise, props: () => {}, ping: () => {} });
  fakes.push(toHost);
  await act(async () => void (await toHost.call("hello", { api: API, offer: { id: "outsider", panes: ["outsider.levels"], items: [] } })));
  expect([line(), ...seen()]).toEqual(["Loading data", true, true, true]);

  const commits: boolean[][] = [];
  const watching = new MutationObserver(() => void commits.push(seen()));
  watching.observe(pane(), { subtree: true, childList: true, attributes: true });
  draw.resolve();
  await until(() => loadingOf(pane()) === null);
  watching.disconnect();
  expect(commits).toEqual([[false, false, false]]);
  expect(pane().querySelector("iframe.framed") === frame).toBe(true);
});

/** The layout of `ids`, each an Outsider pane, tabbed in one stack with `active` shown. */
const tabs = (ids: number[], active: number) => ({
  ...grid(ids.map(() => "outsider.levels")),
  layout: { kind: "tree", value: { focused: active, root: { stack: { panes: ids, active } } } },
});
const paneAt = (id: number) => document.querySelector(`[data-pane-id="${id}"]`);
const frameAt = (id: number) => paneAt(id)?.querySelector<HTMLIFrameElement>("iframe.framed") ?? null;
async function layout(next: unknown) {
  mock().__tree["desk/d/layout"] = next;
  await act(async () => mock().__push("changed", { path: "desk/d/layout" }));
}
const page = (props: { maximized?: boolean; under?: boolean }) => act(async () => root!.render(<QueryClientProvider client={queryClient}><Page {...props} /></QueryClientProvider>));

test("a pane hidden by a tab, a page or a maximized neighbour keeps its frame, told it is hidden, and shows that same element again", async () => {
  await open(true, [OUTSIDER], undefined, { "desk/d/layout": tabs([1, 2], 1) });
  await settle(() => frameAt(1) !== null);
  // A tab never shown mounts no frame.
  expect(frameAt(2)).toBeNull();
  const frame = frameAt(1)!;
  let port!: MessagePort;
  Object.defineProperty(frame, "contentWindow", { value: { postMessage: (_m: unknown, _t: unknown, ports: MessagePort[]) => (port = ports[0]!) } });
  await act(async () => frame.dispatchEvent(new Event("load")));
  const told: boolean[] = [];
  const note = (props: { hidden?: boolean }) => void told.push(props.hidden === true);
  const toHost = wirePort(port, { mount: (_region: string, _id: string, props: object) => note(props), props: note, ping: () => {}, closeTopmost: () => {} });
  fakes.push(toHost);
  await act(async () => void (await toHost.call("hello", { api: API, offer: { id: "outsider", panes: ["outsider.levels"], items: [] } })));
  await until(() => told.length > 0 && loadingOf(paneAt(1)!) === null);
  await act(async () => void (await toHost.call("overlay", 1)));
  expect([told.at(-1), closeTopmost()]).toEqual([false, true]);

  const hides = async () => {
    expect(frameAt(1) === frame).toBe(true);
    await until(() => told.at(-1) === true);
    // Unseen, its overlay takes no Esc.
    expect(closeTopmost()).toBe(false);
  };
  const shows = async () => {
    await until(() => told.at(-1) === false);
    expect([frameAt(1) === frame, paneAt(1)!.hasAttribute("inert"), loadingOf(paneAt(1)!) === null]).toEqual([true, false, true]);
  };
  await layout(tabs([1, 2], 2));
  await settle(() => frameAt(2) !== null);
  await hides();
  await layout(tabs([1, 2], 1));
  await shows();
  await page({ under: true });
  await hides();
  await page({});
  await shows();
  const beside = grid(["outsider.levels", "outsider.levels"]);
  await layout({ ...beside, layout: { ...beside.layout, value: { ...beside.layout.value, focused: 2 } } });
  await settle(() => paneAt(2)?.getAttribute("data-active") === "true");
  await page({ maximized: true });
  await hides();
  await page({});
  await shows();
});

test("at most four hidden panes keep their frame: the fifth hidden drops the one hidden longest, which mounts a new one when shown", async () => {
  const ids = [1, 2, 3, 4, 5, 6];
  await open(true, [OUTSIDER], undefined, { "desk/d/layout": tabs(ids, 1) });
  const first = new Map<number, HTMLIFrameElement>();
  for (const id of ids) {
    await layout(tabs(ids, id));
    await settle(() => frameAt(id) !== null);
    first.set(id, frameAt(id)!);
    if (id === KEPT_MAX + 1) expect(ids.filter((one) => frameAt(one) !== null)).toEqual([1, 2, 3, 4, 5]);
  }
  expect(ids.filter((id) => frameAt(id) !== null)).toEqual([2, 3, 4, 5, 6]);
  await layout(tabs(ids, 2));
  await settle(() => !paneAt(2)!.hasAttribute("inert"));
  expect(frameAt(2) === first.get(2)).toBe(true);
  await layout(tabs(ids, 1));
  await settle(() => frameAt(1) !== null);
  expect(frameAt(1) === first.get(1)).toBe(false);
  // 3 has been hidden the longest now.
  expect(ids.filter((id) => frameAt(id) !== null)).toEqual([1, 2, 4, 5, 6]);
});
