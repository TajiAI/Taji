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
