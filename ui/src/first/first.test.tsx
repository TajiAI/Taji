// The first run's stage beside the page's link sheet, in a DOM over the window's view stood in for: an unsealed vault's
// hero is the page's, a locked vault's welcome that does not stay up leaves one line and Retry, and an ask heard while
// that welcome holds the stage waits for it.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, test } from "bun:test";
import type { LinkNode } from "@taji/plugin";

registerDom("http://localhost/app/");
const { act, createElement, Fragment } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { setting, keep } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
// The welcome's art draws on a canvas 2D context, which no test DOM has.
mock.module("../art/exchange", () => ({ mountExchange: () => ({ dispose() {} }) }));
// The board's Connections reads half the kernel; this file is about the stage around it.
mock.module("../connections/Page", () => ({ default: ({ step }: { step: string }) => createElement("i", { "data-eid": "test.board", "data-step": step }) }));
mock.module("../agent/Agent", () => ({ default: ({ at }: { at: string }) => createElement("div", { "data-eid": "test.agent", "data-at": at }) }));
const { default: First, dockWidth } = await import("./First");
const { default: LinkSheet, closeLink, openLink } = await import("../link/Sheet");

type Ask = { form: string };
type DockAt = "desk" | "board" | null;
/** The window's view (`window/src/sheet.ts`), as the page's bridge sees it: what it was asked to open, and its close,
 * which every listener hears a turn later, as a close the page asked comes back over IPC. */
let opened: Ask[] = [];
let heard = new Set<(open: boolean) => void>();
let docks: DockAt[] = [];
let agentOpened = 0;
let onAgent = new Set<(docked: boolean) => void>();
let outAgent = new Set<() => void>();
const told = () => [...heard].forEach((hear) => hear(false));
const setWidth = (value: number) => Object.defineProperty(window, "innerWidth", { value, configurable: true });
/** Lets what the window says a turn later land. */
const turn = () => act(async () => new Promise((done) => setTimeout(done, 0)));
const viewCloses = async () => {
  await act(async () => told());
  await turn();
};
(window as unknown as { taji: unknown }).taji = {
  sheet: {
    open: async (ask: Ask) => void opened.push(ask),
    place: async () => {},
    close: async () => void setTimeout(told, 0),
    on: (hear: (open: boolean) => void) => {
      heard.add(hear);
      return () => void heard.delete(hear);
    },
  },
  agent: {
    open: async () => {
      agentOpened++;
    },
    close: async () => {},
    on: (back: (docked: boolean) => void) => {
      onAgent.add(back);
      return () => void onAgent.delete(back);
    },
    out: (back: () => void) => {
      outAgent.add(back);
      return () => void outAgent.delete(back);
    },
    docks: async (at: DockAt) => {
      docks.push(at);
    },
    canDock: () => () => {},
  },
};
// No read answers: the stage and the sheet draw off the `link` handed in.
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const vault = (state: "unsealed" | "locked" | "unlocked") => ({ accounts: [], venues: {}, vault: { state, locks_at: null, ttl_hours: 12 } }) as unknown as LinkNode;

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  opened = [];
  heard = new Set();
  docks = [];
  agentOpened = 0;
  onAgent = new Set();
  outAgent = new Set();
  setWidth(1280);
  keep("taji.agent", null);
  queryClient.clear();
  document.body.innerHTML = "";
  closeLink();
  continued = 0;
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

/** The first run as `Shell.tsx` draws it: the stage, and the sheet beside it. */
let continued = 0;
async function draw(link: LinkNode) {
  root ??= createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      createElement(QueryClientProvider, { client: queryClient }, createElement(Fragment, null, createElement(First, { link, onContinue: () => void continued++ }), createElement(LinkSheet, { link, first: true }))),
    ),
  );
  await turn();
}
const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);

test("a welcome that closes with the vault not open leaves one line and Retry, which opens the welcome again", async () => {
  await draw(vault("locked"));
  expect(opened).toEqual([{ form: "welcome" }]);
  expect(find("first.retry")).toBeNull();
  await viewCloses();
  expect(find("first.retry.said")?.textContent).toBe("Taji could not show your vault's form.");
  await act(async () => find("first.retry.go")!.click());
  expect(opened).toEqual([{ form: "welcome" }, { form: "welcome" }]);
  expect(find("first.retry")).toBeNull();
});

test("an ask heard while the welcome is up waits, the last one only, and opens once the welcome closes itself; its close closes no pane it did not open", async () => {
  await draw(vault("locked"));
  await act(async () => openLink("form-a"));
  await act(async () => openLink("form-b"));
  expect(opened).toEqual([{ form: "welcome" }]);
  expect(find("link.sheet")).toBeNull();
  // The unlock opens the vault, and the welcome closes itself.
  await draw(vault("unlocked"));
  expect(find("link.sheet")).toBeNull();
  await viewCloses();
  expect(opened).toEqual([{ form: "welcome" }, { form: "form-b" }]);
  expect(find("link.sheet")?.dataset.form).toBe("form-b");
  expect(find("first")?.dataset.stage).toBe("board");
});

test("an ask heard while the stage offers Retry waits too: the vault is not open", async () => {
  await draw(vault("locked"));
  await viewCloses();
  await act(async () => openLink("form-a"));
  expect(opened).toEqual([{ form: "welcome" }]);
  expect(find("link.sheet")).toBeNull();
  expect(find("first.retry")).not.toBeNull();
});

test("an unsealed vault asks no view: the page's hero and Get started, whose press stands on the board", async () => {
  await draw(vault("unsealed"));
  expect(opened).toEqual([]);
  expect(find("first")?.dataset.stage).toBe("welcome");
  expect(find("first.title")).not.toBeNull();
  expect(document.activeElement).toBe(find("first.enter"));
  await act(async () => find("first.enter")!.click());
  expect(find("first")?.dataset.stage).toBe("board");
  expect(opened).toEqual([]);
});

test("a form asked on an unsealed vault opens at once, on the board", async () => {
  await draw(vault("unsealed"));
  await act(async () => openLink("form-a"));
  await turn();
  expect(opened).toEqual([{ form: "form-a" }]);
  expect(find("link.sheet")?.dataset.form).toBe("form-a");
  expect(find("first")?.dataset.stage).toBe("board");
});

const fireBack = (docked: boolean) => act(async () => [...onAgent].forEach((hear) => hear(docked)));
const fireOut = () => act(async () => [...outAgent].forEach((hear) => hear()));

test("board at 1280 declares \"board\"; the welcome stage never does; unmount declares null", async () => {
  await draw(vault("unsealed"));
  expect(find("first")?.dataset.stage).toBe("welcome");
  expect(docks).not.toContain("board");

  await draw(vault("unlocked"));
  await viewCloses();
  expect(find("first")?.dataset.stage).toBe("board");
  expect(docks.at(-1)).toBe("board");

  await act(async () => root?.unmount());
  root = null;
  expect(docks.at(-1)).toBeNull();
});

test("back(true) draws the board's Agent, keeps taji.agent \"float\"; with openLink it carries data-sheet=\"true\" and the scrim has an inline right", async () => {
  await draw(vault("unlocked"));
  await fireBack(true);
  expect(find("first.agent")).not.toBeNull();
  expect(find("test.agent")?.dataset.at).toBe("board");
  expect(find("first")?.dataset.agent).toBe("open");
  expect(find("first.agent")?.dataset.sheet).toBe("false");
  expect(setting<unknown>("taji.agent", null)).toBe("float");

  await act(async () => openLink("schwab"));
  expect(find("first.agent")?.dataset.sheet).toBe("true");
  const scrim = document.querySelector<HTMLElement>(".sheet-scrim");
  expect(scrim?.style.right).toBe(`calc(${dockWidth(1280)}px + 420px + 3 * var(--frame-gap))`);
});

test("docked, out opens no window; undocked, out opens it", async () => {
  await draw(vault("unlocked"));
  await fireOut();
  expect(agentOpened).toBe(1);

  await fireBack(true);
  await fireOut();
  expect(agentOpened).toBe(1);
});

test("back(false) closes first.agent and keeps the conversation hidden", async () => {
  await draw(vault("unlocked"));

  await fireBack(true);
  await fireBack(false);
  expect(find("first.agent")).toBeNull();
  expect(setting<unknown>("taji.agent", null)).toBe("");
});

test("docked, then innerWidth 700 and a resize: open called, gone, docks(null) declared", async () => {
  await draw(vault("unlocked"));
  await fireBack(true);
  expect(find("first.agent")).not.toBeNull();

  setWidth(700);
  await act(async () => {
    window.dispatchEvent(new Event("resize"));
  });
  expect(agentOpened).toBe(1);
  expect(find("first.agent")).toBeNull();
  expect(docks.at(-1)).toBeNull();
  expect(setting<unknown>("taji.agent", null)).toBe("window");
});

test("dockWidth clamps 30% of window width between 360 and 480", () => {
  expect(dockWidth(800)).toBe(360);
  expect(dockWidth(1200)).toBe(360);
  expect(dockWidth(1400)).toBe(420);
  expect(dockWidth(2000)).toBe(480);
});

const FLOOR = { needs: "Windows' process isolation", update: "KB5120998", url: "https://support.microsoft.com/kb5120998" };

test("a Windows machine below the sandbox's floor is told on the board, with nothing on yet; one at it is told nothing", async () => {
  queryClient.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper", floor: FLOOR });
  await draw(vault("unlocked"));
  expect(find("first.status")).toBeNull();
  const note = find("first.floor");
  expect(note?.textContent).toBe(
    "Windows needs update KB5120998 for Yahoo, EDGAR, GEX, Order flow and Dark pool. Open Settings › Windows Update, or read KB5120998. Until then Taji refuses those; nothing runs unconfined.",
  );
  expect(note?.querySelector("a")?.getAttribute("href")).toBe(FLOOR.url);

  await act(async () => queryClient.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper", floor: null }));
  await turn();
  expect(find("first.floor")).toBeNull();
});

test("the board goes one step at a time: the agent step offers Skip for now and Continue without connecting, which moves to the link step, whose act enters Taji", async () => {
  await draw(vault("unlocked"));
  expect(find("test.board")?.dataset.step).toBe("agent");
  expect(find("first.skip")?.textContent).toBe("Skip for now");
  expect(find("first.continue")?.textContent).toBe("Continue without connecting");
  await act(async () => find("first.continue")!.click());
  expect(continued).toBe(0);
  expect(find("test.board")?.dataset.step).toBe("link");
  expect(find("first.skip")).toBeNull();
  expect(find("first.continue")?.textContent).toBe("Continue without connecting");
  await act(async () => find("first.continue")!.click());
  expect(continued).toBe(1);
});

test("Skip for now enters Taji; an agent app connected makes the act Continue; a build with no agent apps starts on the link step", async () => {
  queryClient.setQueryData(["read", "agent"], { platforms: [{ id: "codex", name: "Codex", current: true, registered: true }] });
  await draw(vault("unlocked"));
  expect(find("first.continue")?.textContent).toBe("Continue");
  await act(async () => find("first.skip")!.click());
  expect(continued).toBe(1);
  await act(async () => queryClient.setQueryData(["read", "agent"], { platforms: null }));
  await turn();
  expect(find("test.board")?.dataset.step).toBe("link");
});
