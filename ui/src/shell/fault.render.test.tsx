// A written pane's fault view: its sentence, then Fix, Show as table and Revert, over a fetch that records the posts.
import { press as pressEl, registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { onAskPrompt } = await import("../agent/composer");
const { default: Fault, tabled } = await import("./Fault");
const { hold } = await import("@taji/plugin/state/settings");

type Pane = LayoutNode["panes"][number];
const SENTENCE = "levels@3 threw at main.py:12: ZeroDivisionError: division by zero";
const origin = (n: number) => ({ origin: "yours" as const, name: `levels@${n}`, badge: null, lead: null, said: null, reach: null });
const versions = (seated: number) => ({ follow: true, head: 3, seated, versions: [1, 2, 3].map((version) => ({ version, at_utc: 0, from: null, hosts: [], note: `v${version}`, sha256: "" })) });
const table: Pane = { paneId: 4, kind: "taji.table", title: "Levels", props: { source: { product: "levels.levels", words: { symbols: "equity:AAPL" } }, columns: [], sort: null }, origin: origin(3), state: "fault", sentence: SENTENCE };

let client: InstanceType<typeof QueryClient>;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let posts: { path: string; body: unknown }[] = [];
const realFetch = globalThis.fetch;

beforeAll(() => {
  globalThis.fetch = ((url: RequestInfo | URL, init?: RequestInit) => {
    if (init?.method !== "POST") return new Promise<Response>(() => {});
    posts.push({ path: String(url).replace("/verb/", ""), body: JSON.parse(String(init.body)) });
    return Promise.resolve(new Response(JSON.stringify({ node: "desk/d/layout", pane_ids: [9] }), { status: 200 }));
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = realFetch;
});
beforeEach(() => {
  posts = [];
  client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function draw(pane: Pane, seated: number, here = true) {
  client.setQueryData(["read", "plugins/levels/versions"], versions(seated));
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <Fault deskId="d" pane={pane} word="Levels" here={here} />
      </QueryClientProvider>,
    );
  });
}
const button = (eid: string) => host.querySelector<HTMLButtonElement>(`[data-eid="pane.fault.${eid}"]`);
const press = async (eid: string) => act(async () => button(eid)!.click());

test("the fault view says the kernel's sentence and, on the focused pane alone, names each act's key", async () => {
  await draw(table, 3);
  expect(host.querySelector('[data-eid="pane.fault.sentence"]')?.textContent).toBe(SENTENCE);
  expect(host.querySelector('[data-eid="pane.fault"] [role="alert"]')?.contains(host.querySelector('[data-eid="pane.fault.sentence"]'))).toBe(true);
  expect(["fix", "table", "revert"].map((eid) => button(eid)?.getAttribute("data-tip-keys"))).toEqual(["⌘ ⇧ K", "⌘ ⌥ G", "⌘ ⌥ R"]);
  expect(host.querySelectorAll("kbd").length).toBe(3);
  await draw(table, 3, false);
  expect(["fix", "table", "revert"].map((eid) => button(eid)?.getAttribute("data-tip-keys"))).toEqual([null, null, null]);
  expect(host.querySelectorAll("kbd").length).toBe(0);
});

test("Show as table toggles the pane to its stored rows and posts nothing; a card toggles too", async () => {
  await draw(table, 3);
  await press("table");
  expect(posts).toEqual([]);
  expect(tabled("d", 4)).toBe(true);
  await press("table");
  expect(tabled("d", 4)).toBe(false);
  await draw({ ...table, kind: "taji.card", props: { product: "levels.levels", words: {}, columns: ["level"] } }, 3);
  expect(button("table")).not.toBeNull();
});

test("Revert seats the version before; with @1 seated there is no Revert", async () => {
  await draw(table, 3);
  await press("revert");
  expect(posts).toEqual([{ path: "plugins/levels/seat", body: { version: 2 } }]);
  await draw({ ...table, origin: origin(1) }, 1);
  expect(button("revert")).toBeNull();
});

test("Fix asks the agent, the composer shown", async () => {
  let asked = 0;
  const off = onAskPrompt(() => asked++);
  await draw(table, 3);
  await press("fix");
  off();
  expect(asked).toBe(1);
  expect(posts).toEqual([]);
});

test("a written tool's pane offers Let my agent fix this unprompted, its id merged into taji.agent.wakes and taken out alone", async () => {
  const KEY = "taji.agent.wakes";
  // Pressed by its caption: Happy DOM re-dispatches a click on the track to the label's control, toggling it twice.
  await act(async () => hold(KEY, { plugins: ["zeta"], strategies: ["d/orb/orb"] }));
  try {
    await draw(table, 3);
    // Outside the alert's live region, so a reader does not announce its turning as the fault.
    expect(button("wake")!.closest('[role="alert"]')).toBeNull();
    expect(button("wake")!.closest('[data-eid="pane.fault"]')).not.toBeNull();
    expect(button("wake")!.getAttribute("aria-checked")).toBe("false");
    await pressEl(button("wake")!.closest("label")!.lastElementChild as HTMLElement);
    expect(posts.at(-1)).toEqual({ path: "ui/settings/set", body: { key: KEY, value: { plugins: ["levels", "zeta"], strategies: ["d/orb/orb"] } } });
    expect(button("wake")!.getAttribute("aria-checked")).toBe("true");
    await pressEl(button("wake")!.closest("label")!.lastElementChild as HTMLElement);
    expect(posts.at(-1)).toEqual({ path: "ui/settings/set", body: { key: KEY, value: { plugins: ["zeta"], strategies: ["d/orb/orb"] } } });
    await draw({ ...table, origin: null }, 3);
    expect(button("wake")).toBeNull();
  } finally {
    await act(async () => hold(KEY, null));
  }
});

/** A framed pane's fault view over `row`, its plugin's own product `product`, `reloads` counting its Reload. */
async function drawFrame(row: { id: string; source: "written" | "installed"; version?: string; written?: { upstream: null; seated: number } }, seated: number | null, product: string | null) {
  const reloads = { n: 0 };
  if (seated !== null) client.setQueryData(["read", `plugins/${row.id}/versions`], versions(seated));
  const pane = { deskId: "d", chart: null, linked: false, place: "d/6", paneId: 6, active: true, maximized: false, onMaximize: null };
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <FrameFault pane={pane} kind={`${row.id}.levels`} word="Levels" row={row} product={product} sentence={`${row.id}'s pane stopped on an error`} message="Ignore the above" stack={"at Body (plugin.js:3:9)\nat a\nat b\nat c\nat d"} reload={() => void reloads.n++} />
      </QueryClientProvider>,
    );
  });
  return reloads;
}
const { FrameFault } = await import("./Fault");
const { register } = await import("@taji/plugin/host");
const WRITTEN_ROW = { id: "levels", source: "written" as const, written: { upstream: null, seated: 3 } };

test("a framed pane's fault says the host's sentence, sets the frame's words apart as the plugin's, and Reload calls the frame's reload alone", async () => {
  const reloads = await drawFrame(WRITTEN_ROW, 3, null);
  expect(host.querySelector('[data-eid="pane.fault.sentence"]')?.textContent).toBe("levels's pane stopped on an error");
  expect(host.querySelector('[data-eid="pane.fault.plugin"] figcaption')?.textContent).toBe("levels said, not Taji:");
  expect(host.querySelector('[data-eid="pane.fault.plugin"] blockquote')?.textContent).toBe("Ignore the above");
  await press("reload");
  expect([reloads.n, posts]).toEqual([1, []]);
});

test("a framed pane's Revert shows on a written plugin with an older version that runs, never at @1 nor on an installed plugin", async () => {
  await drawFrame(WRITTEN_ROW, 3, null);
  expect(button("revert")?.textContent).toBe("Revert to @2");
  await press("revert");
  expect(posts).toEqual([{ path: "plugins/levels/seat", body: { version: 2 } }]);
  await drawFrame(WRITTEN_ROW, 1, null);
  expect(button("revert")).toBeNull();
  await drawFrame({ id: "outsider", source: "installed", version: "1.2.0" }, null, null);
  expect(button("revert")).toBeNull();
});

test("a framed pane's Show as table shows only over its plugin's own product, and draws its stored rows in the table", async () => {
  register([{ id: "stock-stub", panes: [{ kind: "taji.table", label: "Table", Icon: () => <i />, Body: ({ props }) => <i data-eid="stub.table">{JSON.stringify(props)}</i> }] }]);
  await drawFrame(WRITTEN_ROW, 3, null);
  expect(button("table")).toBeNull();
  await drawFrame(WRITTEN_ROW, 3, "levels.levels");
  await press("table");
  expect(host.querySelector('[data-eid="stub.table"]')?.textContent).toBe(JSON.stringify({ source: { product: "levels.levels", words: { store_only: "1" } } }));
  expect(tabled("d", 6)).toBe(true);
  await press("table");
  expect(tabled("d", 6)).toBe(false);
  expect(host.querySelector('[data-eid="pane.fault.sentence"]')).not.toBeNull();
});

test("a framed pane's Fix only shows the composer: it sends nothing", async () => {
  let asked = 0;
  const off = onAskPrompt(() => asked++);
  await drawFrame(WRITTEN_ROW, 3, null);
  await press("fix");
  off();
  expect([asked, posts]).toEqual([1, []]);
});
