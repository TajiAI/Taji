import { registerDom, until } from "@taji/kit/test/dom";
import { beforeEach, expect, mock, test } from "bun:test";

registerDom("http://127.0.0.1:7780/");

type Hear = (event: string, data: unknown) => void;
let hear: Hear = () => {};
const real = await import("@taji/plugin");
mock.module("@taji/plugin", () => ({ ...real, onFrame: (next: Hear) => ((hear = next), () => {}) }));

const { act, createElement } = await import("react");
const { register } = await import("@taji/plugin/host");
const { mountIn } = await import("@taji/kit/test/dom");
const { default: CapturePage } = await import("./Page");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");

// Pane 1 in the grid, 2 the popup, 7 an answer, in no layout; 8 an answer long gone.
const NODE = {
  layout: { kind: "tree", value: { root: { stack: { panes: [1], active: 1 } }, focused: 1 } },
  popup: 2,
  chart_pane_id: null,
  sync: { symbol: true, interval: true, crosshair: true },
  panes: [
    { paneId: 1, kind: "kept.pane" },
    { paneId: 2, kind: "float.pane" },
  ],
  answers: [{ pane_id: 7, kind: "ask.pane", props: { study: "s7" }, title: "Gap day", chat: null, at_utc: 1, last_focus_utc: 1, lease: null }],
  shown: 7,
};
const READS: Record<string, unknown> = { desks: [{ id: "d", active: true }], "desk/d/layout": NODE };
const posts: unknown[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method === "POST") posts.push(JSON.parse(String(init.body)));
  return Promise.resolve(Response.json(init?.method === "POST" ? {} : (READS[url.replace("/read/", "")] ?? null)));
}) as unknown as typeof fetch;

const body = (kind: string) => ({ kind: `${kind}.pane`, label: kind, Icon: () => createElement("i"), Body: ({ paneId, props }: { paneId: number; props?: unknown }) => createElement("div", { "data-eid": `body-${kind}`, "data-id": paneId, "data-props": JSON.stringify(props ?? null) }) });
register([{ id: "capture-kinds", panes: [body("kept"), body("float"), body("ask")] }]);

type Seen = { eid: string | null; id: string | null; props: string | null; head: string | null };
const shot: { seen: Seen | null } = { seen: null };
const found = () => document.querySelector("[data-eid^=body-]");
// Read when the page mounts: the shot records what the page held when it was taken.
Object.assign(window, {
  taji: {
    snapshot: {
      png: async () => {
        shot.seen = { eid: found()?.getAttribute("data-eid") ?? null, id: found()?.getAttribute("data-id") ?? null, props: found()?.getAttribute("data-props") ?? null, head: document.querySelector(".pane-head")?.textContent ?? null };
        return "PNG";
      },
    },
  },
});

/** Asks for `pane`; what the page held when the shot was taken, null with none taken. */
async function ask(id: string, pane: string): Promise<Seen | null> {
  shot.seen = null;
  await act(async () => hear("changed", { path: "ui/capture", record: { id, of: "pane", pane } }));
  await until(() => posts.some((one) => (one as { id: string }).id === id));
  return shot.seen as Seen | null;
}

// Each test mounts its own page: the kit unmounts after each.
// The app's Realm gives the page its reads' cache, which the pane head reads a stored table's hosts through.
beforeEach(async () => void (await mountIn(createElement(QueryClientProvider, { client: queryClient }, createElement(CapturePage)))));

test("an answer, in no grid, is drawn from its row with its title and props, then shot", async () => {
  expect(await ask("a", "7")).toEqual({ eid: "body-ask", id: "7", props: '{"study":"s7"}', head: "Gap day" });
  expect(posts).toContainEqual({ id: "a", png: "PNG" });
});

test("the popup, in no stack either, is found and drawn", async () => {
  expect(await ask("b", "2")).toMatchObject({ eid: "body-float", id: "2" });
  expect(posts).toContainEqual({ id: "b", png: "PNG" });
});

test("an answer the layout no longer holds is no_pane, and no shot is taken", async () => {
  expect(await ask("c", "8")).toBeNull();
  expect(posts).toContainEqual({ id: "c", error: "no_pane" });
});
