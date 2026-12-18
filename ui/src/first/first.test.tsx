// The first run's stage beside the page's link sheet, in a DOM over the window's view stood in for: an unsealed vault's
// hero is the page's, a locked vault's welcome that does not stay up leaves one line and Retry, and an ask heard while
// that welcome holds the stage waits for it.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, jest, mock, test } from "bun:test";
import type { LinkNode } from "@taji/plugin";

registerDom("http://localhost/app/");
const { act, createElement, Fragment } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { keep } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
// The welcome's art draws on a canvas 2D context, which no test DOM has.
mock.module("../art/exchange", () => ({ mountExchange: () => ({ dispose() {} }) }));
const { default: First } = await import("./First");
const { default: LinkSheet, closeLink, openLink } = await import("../link/Sheet");

type Ask = { form: string };
/** The window's view (`window/src/sheet.ts`), as the page's bridge sees it: what it was asked to open, and its close,
 * which every listener hears a turn later, as a close the page asked comes back over IPC. */
let opened: Ask[] = [];
let heard = new Set<(open: boolean) => void>();
const told = () => [...heard].forEach((hear) => hear(false));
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
    open: async () => {},
    on: () => () => {},
    out: () => () => {},
  },
};
// No read answers: the stage and the sheet draw off the `link` handed in.
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const vault = (state: "unsealed" | "locked" | "unlocked") => ({ accounts: [], venues: {}, vault: { state, locks_at: null, ttl_hours: 12 } }) as unknown as LinkNode;

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  opened = [];
  heard = new Set();
  keep("taji.agent", null);
  queryClient.clear();
  document.body.innerHTML = "";
  closeLink();
  continued = 0;
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  jest.useRealTimers();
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

const FLOOR = { needs: "Windows' process isolation", update: "KB5120998", url: "https://support.microsoft.com/kb5120998" };

test("a Windows machine below the sandbox's floor is told on the board; one at it is told nothing", async () => {
  queryClient.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper", floor: FLOOR });
  await draw(vault("unlocked"));
  const note = find("first.floor");
  expect(note?.textContent).toBe(
    "Windows needs update KB5120998 for Yahoo, EDGAR, GEX, Order flow and Dark pool. Open Settings › Windows Update, or read KB5120998. Until then Taji refuses those; nothing runs unconfined.",
  );
  expect(note?.querySelector("a")?.getAttribute("href")).toBe(FLOOR.url);

  await act(async () => queryClient.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper", floor: null }));
  await turn();
  expect(find("first.floor")).toBeNull();
});

const steps = () => [...document.querySelectorAll<HTMLElement>('[data-eid="first.progress"] li')].map((row) => `${row.textContent}:${row.dataset.state}`);
const PLUGINS = [
  { id: "taji-gex", name: "GEX" },
  { id: "taji-orderflow", name: "Order flow" },
  { id: "yahoo", name: "Yahoo Finance" },
  { id: "taji-sectors", name: "Sector heatmap" },
];

test("the steps one at a time: Agents' Not now, Vault's seal in the view until it closes on a sealed vault, Accounts, then Plugins' Open my desk", async () => {
  queryClient.setQueryData(["read", "agent"], { platforms: [{ id: "codex", name: "Codex", current: false, registered: false }] });
  queryClient.setQueryData(["read", "plugins"], PLUGINS);
  await draw(vault("unsealed"));
  expect(find("first.progress")).toBeNull();
  await act(async () => find("first.enter")!.click());
  expect(steps()).toEqual(["Agents:now", "Vault:next", "Accounts:next", "Plugins:next"]);
  expect(find("first.progress.agents")?.getAttribute("aria-current")).toBe("step");
  expect(find("first.agents")).not.toBeNull();
  expect(find("first.continue")).toBeNull();
  await act(async () => find("first.agents.skip")!.click());
  expect(steps()).toEqual(["Agents:done", "Vault:now", "Accounts:next", "Plugins:next"]);
  expect(opened).toEqual([{ form: "seal" }]);
  expect(find("first.continue")).toBeNull();
  // The mint seals the vault while the backup password still shows: the step holds until the view closes.
  await draw(vault("unlocked"));
  expect(steps()[1]).toBe("Vault:now");
  await viewCloses();
  expect(steps()).toEqual(["Agents:done", "Vault:done", "Accounts:now", "Plugins:next"]);
  expect(find("first.accounts")).not.toBeNull();
  expect(find("first.continue")?.textContent).toBe("Skip for now");
  // Plugins' demo ticks every 28 ms without end: on the wall's clock a tick lands between two acts.
  jest.useFakeTimers();
  await act(async () => find("first.continue")!.click());
  expect(steps()[3]).toBe("Plugins:now");
  expect([...document.querySelectorAll<HTMLElement>('li[data-eid^="first.plugin."]')].map((row) => row.dataset.eid)).toEqual(["first.plugin.taji-orderflow", "first.plugin.taji-gex", "first.plugin.taji-sectors"]);
  expect(find("first.continue")?.textContent).toBe("Open my desk");
  expect(continued).toBe(0);
  await act(async () => find("first.continue")!.click());
  expect(continued).toBe(1);
});

test("a seal view closed unsealed leaves one line and Seal vault, which opens the seal again; an ask heard meanwhile waits for the seal", async () => {
  queryClient.setQueryData(["read", "agent"], { platforms: null });
  await draw(vault("unsealed"));
  await act(async () => find("first.enter")!.click());
  expect(steps()).toEqual(["Vault:now", "Accounts:next", "Plugins:next"]);
  await act(async () => openLink("form-a"));
  expect(opened).toEqual([{ form: "seal" }]);
  await viewCloses();
  expect(steps()[0]).toBe("Vault:now");
  expect(find("first.seal.again")?.textContent).toBe("Taji seals the vault before any key.Seal vault");
  await act(async () => find("first.seal.go")!.click());
  expect(opened).toEqual([{ form: "seal" }, { form: "seal" }]);
  await draw(vault("unlocked"));
  await viewCloses();
  expect(steps()[0]).toBe("Vault:done");
  expect(opened).toEqual([{ form: "seal" }, { form: "seal" }, { form: "form-a" }]);
});

test("an Agents step is not listed for a build with no agent apps, nor a Vault step for a vault already sealed", async () => {
  queryClient.setQueryData(["read", "agent"], { platforms: null });
  await draw(vault("unlocked"));
  expect(steps()).toEqual(["Accounts:now", "Plugins:next"]);
  expect(find("first.continue")?.textContent).toBe("Skip for now");
});

test("an agent app connected and none ticked makes Agents' act Continue", async () => {
  queryClient.setQueryData(["read", "agent"], { platforms: [{ id: "codex", name: "Codex", current: true, registered: true }] });
  await draw(vault("unlocked"));
  expect(steps()).toEqual(["Agents:now", "Accounts:next", "Plugins:next"]);
  expect(find("first.agents.go")?.textContent).toBe("Continue");
  await act(async () => find("first.agents.go")!.click());
  expect(steps()).toEqual(["Agents:done", "Accounts:now", "Plugins:next"]);
});
