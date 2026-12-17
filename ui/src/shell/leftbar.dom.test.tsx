// The left bar in a DOM: a pane page's entry is off with no desk and opens its pane, a chevron's fold is kept in `taji.bar.folded` and a switch to
// a folded desk unfolds it, the new desk's field is named, From a playbook opens a playbook's requirements sheet, the docked bar's switch keeps `taji.bar`, and a desk's
// conversations: their hands, eight and Show more, the open across desks, New conversation, a refused delete, the search,
// and pinning and moving them by menu and by drag; then the MCP sessions under them, their acts and an act's Undo.
import { answered, press as tap, registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { DeskRow } from "@taji/kit/shell/layout";
import type { View } from "@taji/plugin";

registerDom("http://localhost/app/");
const posted: { path: string; body: unknown }[] = [];
/** The reads a test serves, by path; any other is a 404, so no node holds anything. */
let reads: Record<string, unknown> = {};
/** A verb held in flight until the test lets it answer, by path. */
let holds: Record<string, Promise<void>> = {};
/** The verbs a test refuses, or answers other than `{}`, by path. */
let refused: Record<string, { status: number; body: unknown }> = {};
/** Verbs and the acts the bar hands up, in the order they happened. */
const timeline: string[] = [];
const asks: unknown[] = [];
/** Every request's path, reads and verbs, in order. */
const seen: string[] = [];
globalThis.fetch = (async (url: string, init?: RequestInit) => {
  const path = String(url);
  seen.push(path);
  if (!path.startsWith("/verb/")) {
    const body = reads[path.replace("/read/", "")];
    return new Response(JSON.stringify(body ?? { error: "not_found" }), { status: body === undefined ? 404 : 200 });
  }
  posted.push({ path, body: init?.body ? JSON.parse(String(init.body)) : null });
  timeline.push(path);
  await holds[path.replace("/verb/", "")];
  const no = refused[path.replace("/verb/", "")];
  return new Response(JSON.stringify(no?.body ?? {}), { status: no?.status ?? 200 });
}) as unknown as typeof fetch;

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { keep, setting } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { setInstalled } = await import("@taji/plugin/host");
const { default: LeftBar, useBar } = await import("./LeftBar");
const { default: Apps, closeApps } = await import("./Apps");
const { keyLabel } = await import("@taji/kit/shell/keymap");

const Body = () => null;
setInstalled([
  {
    id: "stub",
    pages: [{ id: "opener", label: "Opener", order: 10, pane: "stub.page" }],
    panes: [{ kind: "stub.page", label: "Opener", Icon: () => createElement("i"), Body }],
  },
]);
const views: string[] = [];
const opened: string[] = [];

const DESKS: DeskRow[] = [
  { id: "d1", name: "Main", active: true, notes: 0 } as DeskRow,
  { id: "d2", name: "Swing", active: false, notes: 0 } as DeskRow,
];

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  posted.length = 0;
  timeline.length = 0;
  asks.length = 0;
  seen.length = 0;
  views.length = 0;
  opened.length = 0;
  reads = {};
  refused = {};
  holds = {};
});
afterEach(async () => {
  await act(async () => closeApps());
  await act(async () => root?.unmount());
  root = null;
});

function Bar({ desks, view = "desk", shown = null }: { desks: DeskRow[]; view?: View; shown?: string | null }) {
  const bar = useBar();
  return (
    <>
      <button type="button" data-eid="toolbar.side" onClick={bar.toggle} />
      <Apps />
      <LeftBar bar={bar} desks={desks} view={view} onView={(to) => void views.push(to)} onPane={(kind) => void opened.push(kind)} status={{ dot: "live", lines: ["Live feed", "Taji reconnecting"] }}
        shown={shown}
        onChat={(ask) => {
          asks.push(ask);
          timeline.push("ask");
        }}
      />
    </>
  );
}
async function mount(desks: DeskRow[], view?: View, shown?: string | null) {
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Bar, { desks, view, shown }))));
  await settle();
}
const find = <T extends Element = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);

test("a pane page's entry is off with no desk and says why, and is never current", async () => {
  await mount([]);
  expect(find<HTMLButtonElement>("side.page.opener")!.disabled).toBe(true);
  expect(find("side.page.opener")!.getAttribute("data-tip")).toBe("Opener opens on a desk");
  await act(async () => root!.unmount());
  await mount(DESKS);
  expect(find<HTMLButtonElement>("side.page.opener")!.disabled).toBe(false);
  expect(find("side.page.opener")!.hasAttribute("aria-current")).toBe(false);
});

test("a pane page's entry opens its kind and goes to the desk", async () => {
  await mount(DESKS);
  await press(find("side.page.opener")!);
  expect(opened).toEqual(["stub.page"]);
  expect(views).toEqual(["desk"]);
});

test("the open desk is current; its chevron folds it, kept in taji.bar.folded; a switch to a folded desk unfolds it", async () => {
  await mount(DESKS);
  expect(find("side.desk.d1.name")!.getAttribute("aria-current")).toBe("true");
  expect(find("side.desk.d2.name")!.hasAttribute("aria-current")).toBe(false);
  await press(find("side.chev.d2")!);
  expect(setting<string[]>("taji.bar.folded", [])).toEqual(["d2"]);
  expect(find("side.desk.d2")!.getAttribute("data-open")).toBe("false");
  expect(find("side.chev.d2")!.getAttribute("aria-expanded")).toBe("false");
  await press(find("side.desk.d2.name")!);
  expect(setting<string[]>("taji.bar.folded", ["x"])).toEqual([]);
  expect(posted.map((one) => one.path)).toContain("/verb/desk/d2/switch");
});

test("the new desk's field is named, and Escape puts the row back", async () => {
  await mount(DESKS);
  await press(find("side.newdesk")!);
  const field = find<HTMLInputElement>("side.newdesk.name")!;
  expect(field.getAttribute("aria-label")).toBe("Desk name");
  await act(async () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  expect(find("side.newdesk.name")).toBeNull();
  expect(find("side.newdesk")).not.toBeNull();
});

test("Enter again while the new desk's post is in flight posts once", async () => {
  let land = () => {};
  holds["desks/new"] = new Promise<void>((done) => (land = done));
  await mount(DESKS);
  await press(find("side.newdesk")!);
  const field = find<HTMLInputElement>("side.newdesk.name")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, "Scalps");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  const enter = () => act(async () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  await enter();
  await enter();
  expect(posted.filter((one) => one.path === "/verb/desks/new")).toHaveLength(1);
  await act(async () => land());
  await settle();
  expect(find("side.newdesk.name")).toBeNull();
});

test("From a playbook lists the playbooks that carry a desk, and a pick opens its requirements sheet, planned dry", async () => {
  const row = (id: string, title: string, desk: boolean) => ({ id, kind: "playbook", title, desk });
  reads = { "catalog?kind=playbook": { rows: [row("gap-day", "Gap day", false), row("earnings-season", "Earnings season", true)] } };
  refused = { "desks/new": { status: 200, body: { desk: null, path: null, recipe: null, items: [], text: null } } };
  await mount(DESKS);
  await press(find("side.newdesk.playbook")!);
  await until(() => find("side.newdesk.playbook.earnings-season") !== null);
  expect(find("side.newdesk.playbook.gap-day")).toBeNull();
  await press(find("side.newdesk.playbook.earnings-season")!);
  await until(() => posted.some((one) => one.path === "/verb/desks/new"));
  expect(posted.find((one) => one.path === "/verb/desks/new")!.body).toEqual({ name: "Earnings season", playbook: { id: "earnings-season" }, dry: true });
  expect(find("plan.dialog")).not.toBeNull();
});

test("docked, the switch keeps taji.bar closed: the bar takes no width and is inert, and opens again", async () => {
  await mount(DESKS);
  expect(find("side")!.getAttribute("data-open")).toBe("true");
  await press(find("toolbar.side")!);
  expect(setting("taji.bar", "open")).toBe("closed");
  expect(find("side")!.getAttribute("data-open")).toBe("false");
  expect(find("side")!.hasAttribute("inert")).toBe(true);
  expect(find("prov.logos")).toBeNull();
  await press(find("toolbar.side")!);
  expect(setting("taji.bar", "closed")).toBe("open");
  expect(find("side")!.hasAttribute("inert")).toBe(false);
  expect(find("side")!.querySelector('[data-eid="prov.logos"]')).not.toBeNull();
});

const chat = (n: number, over: object = {}) => ({ session: `s${n}`, agent: "claude", title: `Chat ${n}`, at: null, pinned: false, ...over });
const hand = (session: string, state: string, why: string | null = null) => ({ session, agent: "claude", name: "Claude Code", state, why, last: null, flow: null });
const ADAPTERS = [
  { id: "claude", name: "Claude Code", installed: true, why: null, last: true },
  { id: "codex", name: "Codex", installed: true, why: null, last: false },
];
/** Main (d1) holds `main`, Swing (d2) one chat; the hands are the running agent's. */
const serve = (main: object[], hands: object[] = []) => {
  reads = { "agent/adapters": ADAPTERS, agent: { hands }, "agent/chats/d1": main, "agent/chats/d2": [chat(90, { title: "SPY levels" })] };
};
const settle = () => answered(queryClient);
/** `el` pressed, and the reads the press starts (an unfolded desk's) answered. */
async function press(el: Element) {
  await tap(el);
  await settle();
}
/** `text` typed into `field`, and the reads it starts (the search's) answered. */
async function typeIn(field: HTMLInputElement, text: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await settle();
}
const titles = (desk: string) => [...find(`side.desk.${desk}`)!.querySelectorAll<HTMLElement>(".sd-thread .sd-tt")].map((el) => el.textContent);

test("a chat's hand moving is said to a screen reader alone: the row shows it, and the bar's visible line is for refusals", async () => {
  serve([chat(1)], [hand("s1", "working")]);
  await mount(DESKS);
  serve([chat(1)], [hand("s1", "done")]);
  await act(async () => void (await queryClient.invalidateQueries()));
  await settle();
  expect(find("side.heard")!.textContent).toBe("Chat 1: Done");
  expect(find("side.heard")!.classList.contains("said-unseen")).toBe(true);
  expect(find("side.said")!.textContent).toBe("");
});

test("a desk lists its conversations newest first with the hand's words, the agent's mark and no hand for one without", async () => {
  serve([chat(1), chat(2), chat(3, { agent: "codex", title: null })], [hand("s1", "working"), hand("s2", "asking", "AAPL buy")]);
  await mount(DESKS);
  await settle();
  expect(titles("d1")).toEqual(["Chat 1", "Chat 2", "Untitled chat"]);
  expect(find("side.thread.s1")!.querySelector(".hand-label")!.textContent).toBe("Working");
  expect(find("side.thread.s1")!.querySelector(".spin")).not.toBeNull();
  expect(find("side.thread.s2")!.querySelector(".hand-label")!.textContent).toBe("Needs approval");
  expect(find("side.thread.s2")!.querySelector('[data-state="asking"] .hand-dot')).not.toBeNull();
  expect(find("side.thread.s3")!.querySelector(".hand")).toBeNull();
  expect(find("side.thread.s3")!.querySelector("img")!.getAttribute("alt")).toBe("Codex");
  expect(titles("d2")).toEqual(["SPY levels"]);
});

test("a desk with none says so; the shown conversation is current", async () => {
  serve([]);
  await mount(DESKS);
  await settle();
  expect(find("side.desk.d1.none")!.textContent).toBe("No conversations yet");
  await act(async () => root!.unmount());
  serve([chat(1), chat(2)]);
  queryClient.clear();
  await mount(DESKS, "desk", "s2");
  await settle();
  expect(find("side.thread.s2")!.getAttribute("aria-current")).toBe("true");
  expect(find("side.thread.s1")!.hasAttribute("aria-current")).toBe(false);
});

test("eight are listed and Show more lists the rest", async () => {
  serve(Array.from({ length: 10 }, (_, n) => chat(n + 1)));
  await mount(DESKS);
  await settle();
  expect(titles("d1")).toHaveLength(8);
  await press(find("side.desk.d1.more")!);
  expect(titles("d1")).toHaveLength(10);
});

test("a desk's name button says whether it is unfolded", async () => {
  serve([]);
  await mount(DESKS);
  expect(find("side.desk.d1.name")!.getAttribute("aria-expanded")).toBe("true");
  await press(find("side.chev.d1")!);
  expect(find("side.desk.d1.name")!.getAttribute("aria-expanded")).toBe("false");
  await press(find("side.chev.d1")!);
  expect(find("side.desk.d1.name")!.getAttribute("aria-expanded")).toBe("true");
});

test("a conversation of another desk switches the desk first, then asks the Agent to open it", async () => {
  serve([chat(1)]);
  await mount(DESKS);
  await settle();
  await press(find("side.thread.s90")!);
  expect(timeline).toEqual(["/verb/desk/d2/switch", "ask"]);
  expect(asks).toEqual([{ desk: "d2", agent: "claude", session: "s90" }]);
});

test("a conversation of the open desk asks at once, with no switch", async () => {
  serve([chat(1)]);
  await mount(DESKS);
  await settle();
  await press(find("side.thread.s1")!);
  expect(timeline).toEqual(["ask"]);
});

test("a refused switch asks nothing", async () => {
  serve([chat(1)]);
  refused = { "desk/d2/switch": { status: 409, body: { error: "busy", reason: "busy" } } };
  await mount(DESKS);
  await settle();
  await press(find("side.thread.s90")!);
  expect(timeline).toEqual(["/verb/desk/d2/switch"]);
  expect(asks).toEqual([]);
});

test("New conversation asks a fresh chat on the open desk with the last agent; with none installed it asks nothing but the Agent shown", async () => {
  serve([]);
  await mount(DESKS);
  await settle();
  await press(find("side.new")!);
  expect(asks).toEqual([{ desk: "d1", agent: "claude", fresh: true }]);
  await act(async () => root!.unmount());
  asks.length = 0;
  queryClient.clear();
  reads = { agent: { hands: [] }, "agent/adapters": [{ ...ADAPTERS[0], installed: false }] };
  await mount(DESKS);
  await settle();
  await press(find("side.new")!);
  expect(asks).toEqual([null]);
});

test("a delete the kernel refuses shows its sentence and keeps the row", async () => {
  serve([chat(1, { agent: "codex" })]);
  refused = { "agent/delete": { status: 409, body: { error: "wrong_agent", reason: "Open the chat in Codex to delete it." } } };
  await mount(DESKS);
  await settle();
  await press(find("side.thread.s1.menu")!);
  await press(find("side.thread.s1.remove")!);
  expect(document.body.textContent).toContain("Deletes the chat from Codex too.");
  await press(find("side.thread.s1.go")!);
  expect(posted.at(-1)).toEqual({ path: "/verb/agent/delete", body: { desk: "d1", session: "s1" } });
  expect(document.querySelector('[data-eid="side.thread.s1.refused"]')!.textContent).toBe("Open the chat in Codex to delete it.");
  expect(find("side.thread.s1")).not.toBeNull();
});

test("a rename posts the title; an unchanged one posts nothing", async () => {
  serve([chat(1)]);
  await mount(DESKS);
  await settle();
  await press(find("side.thread.s1.menu")!);
  await press(find("side.thread.s1.rename")!);
  const field = find<HTMLInputElement>("side.thread.s1.field")!;
  expect(field.getAttribute("aria-label")).toBe("Chat title");
  await act(async () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
  expect(posted.some((one) => one.path === "/verb/agent/rename")).toBe(false);
});

test("the search keeps the desks and conversations that match and drops the rest", async () => {
  serve([chat(1, { title: "Backtest the ORB on SPY" }), chat(2, { title: "Scan for gappers" })]);
  await mount(DESKS);
  await settle();
  const search = find<HTMLInputElement>("side.search")!;
  const type = (text: string) => typeIn(search, text);
  await type("spy");
  expect(titles("d1")).toEqual(["Backtest the ORB on SPY"]);
  expect(titles("d2")).toEqual(["SPY levels"]);
  await type("swing");
  expect(find("side.desk.d1")).toBeNull();
  expect(titles("d2")).toEqual(["SPY levels"]);
  await type("zzz");
  expect(find("side.desk.d1")).toBeNull();
  expect(find("side.desk.d2")).toBeNull();
  await type("");
  expect(titles("d1")).toEqual(["Backtest the ORB on SPY", "Scan for gappers"]);
});

test("the search also lists the conversations whose words match, once each: a title match is above, not under In conversations; a click asks that chat", async () => {
  serve([chat(1, { title: "Fomc watch" }), chat(2)]);
  const hit = (desk: string, session: string, title: string | null) => ({ desk, session, agent: "claude", title, snippet: "…held until the FOMC statement…" });
  reads["agent/search?q=fomc"] = [hit("d1", "s1", "Fomc watch"), hit("d2", "s90", "SPY levels"), hit("gone", "s7", null)];
  await mount(DESKS);
  await settle();
  const search = find<HTMLInputElement>("side.search")!;
  const type = (text: string) => typeIn(search, text);
  await type("f");
  expect(find("side.search.deep")).toBeNull();
  expect(seen.some((path) => path.startsWith("/read/agent/search"))).toBe(false);
  await type("fomc");
  expect(titles("d1")).toEqual(["Fomc watch"]);
  expect(find("side.desk.d2")).toBeNull();
  const rows = [...find("side.search.deep")!.querySelectorAll<HTMLElement>(".sd-thread")];
  expect(rows.map((row) => row.getAttribute("data-eid"))).toEqual(["side.search.deep.s90"]);
  expect(rows[0]!.querySelector(".sd-snippet")!.textContent).toBe("…held until the FOMC statement…");
  expect(rows[0]!.getAttribute("data-tip")).toBe("Swing · SPY levels");
  await press(find("side.search.deep.s90")!);
  expect(timeline).toEqual(["/verb/desk/d2/switch", "ask"]);
  expect(asks).toEqual([{ desk: "d2", agent: "claude", session: "s90" }]);
});

test("the foot's Plugins opens the Plugins dialog", async () => {
  await mount(DESKS);
  expect(find("apps")).toBeNull();
  await press(find("side.apps")!);
  expect(find("apps")).not.toBeNull();
});

test("the account menu's Connections row wears the status dot and its lines", async () => {
  await mount(DESKS);
  await press(find("side.account")!);
  expect(find("side.account.connections.dot")!.getAttribute("data-state")).toBe("live");
  expect(find("side.account.connections")!.getAttribute("data-tip")).toBe("Live feed\nTaji reconnecting");
  expect(find("side.account.quit")).not.toBeNull();
});

test("the account menu's Settings sits above Connections and carries the ⌘, hint; Connections carries none", async () => {
  await mount(DESKS);
  await press(find("side.account")!);
  const settings = find("side.account.settings")!;
  const connections = find("side.account.connections")!;
  expect(settings.compareDocumentPosition(connections) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(settings.querySelector(".tb-kb")!.textContent).toBe(keyLabel("settings"));
  expect(connections.querySelector(".tb-kb")).toBeNull();
});

test("on the phone, the account menu leaves out Quit Taji", async () => {
  const held = window.location.href;
  (window as unknown as { happyDOM?: { setURL(url: string): void } }).happyDOM?.setURL("https://taji.example.ts.net/app/");
  try {
    await mount(DESKS);
    await press(find("side.account")!);
    expect(find("side.account.connections") !== null).toBe(true);
    expect(find("side.account.quit") === null).toBe(true);
  } finally {
    (window as unknown as { happyDOM?: { setURL(url: string): void } }).happyDOM?.setURL(held);
  }
});

test("the account menu's Accent row lists Gold, Sky, Iris and Graphite each with its swatch, the kept one checked, and a pick keeps taji.accent", async () => {
  await mount(DESKS);
  await press(find("side.account")!);
  await press(find("side.account.accent")!);
  const choices = ["gold", "sky", "iris", "graphite"];
  const item = (one: string) => find(`side.account.accent.${one}`)!;
  const checked = () => choices.filter((one) => item(one).getAttribute("aria-checked") === "true");
  expect(choices.map((one) => item(one).textContent)).toEqual(["Gold", "Sky", "Iris", "Graphite"]);
  expect(choices.map((one) => item(one).querySelector<HTMLElement>(".sd-swatch")!.style.background)).toEqual(choices.map((one) => `var(--accent-${one})`));
  expect(checked()).toEqual(["gold"]);
  await press(find("side.account.accent.sky")!);
  expect(setting("taji.accent", "gold")).toBe("sky");
  expect(checked()).toEqual(["sky"]);
  await act(async () => keep("taji.accent", null));
});

const THREE: DeskRow[] = [...DESKS, { id: "d3", name: "Wheel", active: false, notes: 0 } as DeskRow];
const idsOf = () => posted.filter((one) => one.path === "/verb/desks/order").map((one) => (one.body as { ids: string[] }).ids);

test("a desk's menu moves it up or down, the row absent at the end it cannot go, and posts the whole order once", async () => {
  await mount(THREE);
  await press(find("side.desk.d1.menu")!);
  expect([find("side.desk.d1.up"), find("side.desk.d1.down")].map((one) => one !== null)).toEqual([false, true]);
  await press(find("side.desk.d1.down")!);
  expect(idsOf()).toEqual([["d2", "d1", "d3"]]);

  await press(find("side.desk.d2.menu")!);
  expect([find("side.desk.d2.up"), find("side.desk.d2.down")].map((one) => one !== null)).toEqual([true, true]);
  await act(async () => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await press(find("side.desk.d3.menu")!);
  expect([find("side.desk.d3.up"), find("side.desk.d3.down")].map((one) => one !== null)).toEqual([true, false]);
  await press(find("side.desk.d3.up")!);
  expect(idsOf().at(-1)).toEqual(["d1", "d3", "d2"]);
});

test("a desk's menu offers What it reads, which asks the shell for that desk's plan by #reads=", async () => {
  await mount(THREE);
  await press(find("side.desk.d2.menu")!);
  await press(find("side.desk.d2.reads")!);
  expect(location.hash).toBe("#reads=d2");
  location.hash = "";
});

// A desk is 32px tall in a column from y 0, so a desk's middle is 16, 48 and 80.
const realRect = Element.prototype.getBoundingClientRect;
const box = (x: number, y: number, width: number, height: number) => ({ x, y, left: x, top: y, width, height, right: x + width, bottom: y + height }) as DOMRect;
const pointer = (type: string, y: number) => act(async () => void window.dispatchEvent(new PointerEvent(type, { clientX: 0, clientY: y, pointerId: 1, isPrimary: true, bubbles: true })));
async function lift(id: string, y: number) {
  Element.prototype.getBoundingClientRect = function (this: Element) {
    if (!this.matches(".sd-desk, .sd-desk-row")) return realRect.call(this);
    return box(0, [...document.querySelectorAll(".sd-desk")].indexOf(this.closest(".sd-desk")!) * 32, 240, 32);
  };
  HTMLElement.prototype.setPointerCapture = () => {};
  HTMLElement.prototype.releasePointerCapture = () => {};
  HTMLElement.prototype.hasPointerCapture = () => false;
  await act(async () => void find(`side.desk.${id}.name`)!.dispatchEvent(new PointerEvent("pointerdown", { clientX: 0, clientY: y, pointerId: 1, isPrimary: true, button: 0, bubbles: true })));
}
afterEach(() => void (Element.prototype.getBoundingClientRect = realRect));

test("a desk dragged to a new place shows the line there and the drop posts one order with it moved", async () => {
  await mount(THREE);
  await lift("d3", 80);
  await pointer("pointermove", 20);
  const line = find("reorder.line")!;
  expect([line.getAttribute("data-axis"), line.style.top]).toEqual(["y", "32px"]);
  await pointer("pointerup", 20);
  expect(find("reorder.line")).toBeNull();
  expect(idsOf()).toEqual([["d1", "d3", "d2"]]);
});

test("Escape, or a release on the desk's own place, posts nothing", async () => {
  await mount(THREE);
  await lift("d3", 80);
  await pointer("pointermove", 20);
  await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })));
  await pointer("pointerup", 20);
  expect(find("reorder.line")).toBeNull();

  await lift("d3", 80);
  await pointer("pointermove", 70);
  expect(find("reorder.line")).toBeNull();
  await pointer("pointerup", 70);
  expect(idsOf()).toEqual([]);
});

/** The reads of `node` since the last verb. */
const reread = (node: string) => seen.slice(seen.findLastIndex((path) => path.startsWith("/verb/")) + 1).filter((path) => path === `/read/${node}`).length;
const pins = () => posted.filter((one) => one.path === "/verb/agent/pin").map((one) => one.body);
const moves = () => posted.filter((one) => one.path === "/verb/agent/move").map((one) => one.body);

test("a pinned conversation wears the pin mark; an unpinned one none", async () => {
  serve([chat(1, { pinned: true }), chat(2)]);
  await mount(DESKS);
  await settle();
  const mark = find("side.thread.s1")!.querySelector('[aria-label="Pinned"]')!;
  expect(mark.getAttribute("role")).toBe("img");
  expect(find("side.thread.s2")!.querySelector('[aria-label="Pinned"]')).toBeNull();
});

test("Pin ranks the row last among the pinned, Unpin posts no rank, and Move up a step back; the ends have no Move row", async () => {
  serve([chat(1, { pinned: true }), chat(2, { pinned: true }), chat(3)]);
  await mount(DESKS);
  await settle();
  await press(find("side.thread.s3.menu")!);
  expect([find("side.thread.s3.up"), find("side.thread.s3.down"), find("side.thread.s3.unpin")]).toEqual([null, null, null]);
  await press(find("side.thread.s3.pin")!);
  await press(find("side.thread.s1.menu")!);
  expect([find("side.thread.s1.up"), find("side.thread.s1.down") !== null]).toEqual([null, true]);
  await press(find("side.thread.s1.unpin")!);
  await press(find("side.thread.s2.menu")!);
  expect(find("side.thread.s2.down")).toBeNull();
  await press(find("side.thread.s2.up")!);
  expect(pins()).toEqual([
    { desk: "d1", session: "s3", rank: 2 },
    { desk: "d1", session: "s1", rank: null },
    { desk: "d1", session: "s2", rank: 0 },
  ]);
  expect(reread("agent/chats/d1")).toBe(1);
  expect(find("side.said")!.textContent).toBe("");
});

test("Move to lists the other desks in the bar's order and posts agent/move; with one desk it is absent", async () => {
  serve([chat(1)]);
  await mount(THREE);
  await settle();
  await press(find("side.thread.s1.menu")!);
  await press(find("side.thread.s1.moveto")!);
  await settle();
  expect([...document.querySelectorAll('[data-eid^="side.thread.s1.moveto."]')].map((el) => el.textContent)).toEqual(["Swing", "Wheel"]);
  await press(find("side.thread.s1.moveto.d3")!);
  expect(moves()).toEqual([{ desk: "d1", session: "s1", to: "d3" }]);
  await settle();
  expect([reread("agent/chats/d1"), reread("agent/chats/d3")]).toEqual([1, 1]);
  expect(find("side.said")!.textContent).toBe("");
  await act(async () => root!.unmount());
  queryClient.clear();
  await mount([DESKS[0]!]);
  await settle();
  await press(find("side.thread.s1.menu")!);
  expect(find("side.thread.s1.moveto")).toBeNull();
});

// A conversation is 40px tall in its desk from y 0; any point at or past y 1000 is over Swing (d2).
async function liftThread(session: string, y: number) {
  Element.prototype.getBoundingClientRect = function (this: Element) {
    if (!this.matches(".sd-th")) return realRect.call(this);
    return box(0, [...this.parentElement!.querySelectorAll(".sd-th")].indexOf(this) * 40, 200, 40);
  };
  document.elementFromPoint = (_x: number, at: number) => (at >= 1000 ? find("side.desk.d2") : find(`side.thread.${session}`));
  HTMLElement.prototype.setPointerCapture = () => {};
  HTMLElement.prototype.releasePointerCapture = () => {};
  HTMLElement.prototype.hasPointerCapture = () => false;
  await act(async () => void find(`side.thread.${session}`)!.dispatchEvent(new PointerEvent("pointerdown", { clientX: 0, clientY: y, pointerId: 1, isPrimary: true, button: 0, bubbles: true })));
}

test("a conversation dragged onto another desk rings it, draws no line and posts agent/move once", async () => {
  serve([chat(1, { pinned: true }), chat(2, { pinned: true }), chat(3)]);
  await mount(DESKS);
  await settle();
  await liftThread("s3", 100);
  await pointer("pointermove", 1200);
  expect(find("side.desk.d2")!.hasAttribute("data-drop")).toBe(true);
  expect(find("reorder.line")).toBeNull();
  await pointer("pointerup", 1200);
  expect(find("side.desk.d2")!.hasAttribute("data-drop")).toBe(false);
  expect(moves()).toEqual([{ desk: "d1", session: "s3", to: "d2" }]);
  expect(pins()).toEqual([]);
});

test("a pinned conversation dragged among the pinned posts agent/pin with its new rank", async () => {
  serve([chat(1, { pinned: true }), chat(2, { pinned: true }), chat(3)]);
  await mount(DESKS);
  await settle();
  await liftThread("s1", 20);
  await pointer("pointermove", 75);
  expect(find("reorder.line")!.style.top).toBe("80px");
  await pointer("pointerup", 75);
  expect(pins()).toEqual([{ desk: "d1", session: "s1", rank: 1 }]);
  expect(moves()).toEqual([]);
});

const mcp = (session: string, name: string, title: string | null, mark: string | null, acts: object[]) => ({ session, name, version: "1.0", title, mark, first_at_utc: 1_800_000_000, last_at_utc: 1_800_000_300, acts });
const mcpAct = (seq: number, title: string, undo: object | null = null) => ({ seq, at_utc: 1_800_000_000 + seq, title, node: "desk/d1/chart", undo });
const CLIENTS = [
  mcp("c1", "claude-code", null, "claude", [mcpAct(30, "add indicator", { desk: "d1", seq: 31 }), mcpAct(20, "add alert"), mcpAct(10, "layout set layout")]),
  mcp("c2", "zed", "Zed", null, [mcpAct(5, "add drawing")]),
];

test("the MCP sessions list under the conversations with their mark or a dot; a click lists the acts newest first", async () => {
  serve([chat(1)]);
  reads["agent/clients/d1"] = CLIENTS;
  await mount(DESKS);
  await settle();
  const threads = [...find("side.desk.d1")!.querySelectorAll<HTMLElement>(".sd-threads > *")].map((el) => el.querySelector("[data-eid]")?.getAttribute("data-eid") ?? el.getAttribute("data-eid"));
  expect(threads).toEqual(["side.thread.s1", "side.mcp.c1", "side.mcp.c2"]);
  expect(find("side.mcp.c1")!.querySelector("img")!.getAttribute("src")).toBeTruthy();
  expect(find("side.mcp.c1")!.querySelector(".sd-tt")!.textContent).toBe("claude-code");
  expect(find("side.mcp.c1")!.querySelector(".sd-mcp-at")!.textContent).toStartWith("3 acts · ");
  expect(find("side.mcp.c2")!.querySelector("img")).toBeNull();
  expect(find("side.mcp.c2")!.querySelector(".dot")).not.toBeNull();
  expect(find("side.mcp.c2")!.querySelector(".sd-tt")!.textContent).toBe("Zed");
  await press(find("side.mcp.c1")!);
  await settle();
  const acts = [...find("side.mcp.c1.acts")!.querySelectorAll<HTMLElement>(".sd-mcp-act")];
  expect(acts.map((el) => el.getAttribute("data-eid"))).toEqual(["side.mcp.act.30", "side.mcp.act.20", "side.mcp.act.10"]);
  expect(acts.map((el) => el.querySelector(".sd-tt")!.textContent)).toEqual(["Add indicator", "Add alert", "Layout set layout"]);
  expect(acts.map((el) => el.querySelector('[data-eid="side.mcp.undo"]') !== null)).toEqual([true, false, false]);
});

test("a desk with MCP sessions and no conversations does not say it has none; the search hides the sessions", async () => {
  serve([]);
  reads["agent/clients/d1"] = CLIENTS;
  await mount(DESKS);
  await settle();
  expect(find("side.desk.d1.none")).toBeNull();
  expect(find("side.mcp.c1")).not.toBeNull();
  const search = find<HTMLInputElement>("side.search")!;
  await typeIn(search, "main");
  expect(find("side.mcp.c1")).toBeNull();
});

test("an MCP act's Undo posts the desk's chart undo and leaves at a later undo frame on its desk", async () => {
  const { default: Notices } = await import("./Notices");
  const { heard } = await import("@taji/plugin/test");
  serve([chat(1)]);
  reads["agent/clients/d1"] = CLIENTS;
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, createElement(Notices, null, createElement(Bar, { desks: DESKS })))));
  // Notices' `ui` read stays unanswered here, so this waits on what the steps need, not on every read.
  await until(() => find("side.mcp.c1") !== null);
  await tap(find("side.mcp.c1")!);
  await until(() => find("side.mcp.undo") !== null);
  await tap(find("side.mcp.undo")!);
  expect(posted.at(-1)!.path).toBe("/verb/desk/d1/chart/undo");
  await act(async () => heard("changed", { type: "changed", seq: 31, paths: [{ path: "desk/d1/undo" }] }));
  expect(find("side.mcp.undo")).not.toBeNull();
  await act(async () => heard("changed", { type: "changed", seq: 32, paths: [{ path: "desk/d1/undo" }] }));
  expect(find("side.mcp.undo")).toBeNull();
});

test("a folded desk reads no MCP sessions", async () => {
  serve([chat(1)]);
  keep("taji.bar.folded", ["d2"]);
  await mount(DESKS);
  await settle();
  expect(seen).toContain("/read/agent/clients/d1");
  expect(seen).not.toContain("/read/agent/clients/d2");
  await act(async () => keep("taji.bar.folded", []));
  await settle();
});

test("a desk the user has not named reads Untitled desk, and the search reads it by that name", async () => {
  serve([chat(1, { title: "Scan for gappers" })]);
  await mount([{ id: "d1", name: null, active: true, notes: 0 } as DeskRow]);
  await settle();
  expect(find("side.desk.d1.name")!.textContent).toBe("Untitled desk");
  const search = find<HTMLInputElement>("side.search")!;
  await typeIn(search, "untitled");
  expect(titles("d1")).toEqual(["Scan for gappers"]);
});

test("the link's dot is on the bar itself, its state in words, with the Account menu closed", async () => {
  await mount(DESKS);
  await settle();
  const dot = find("side.account.link")!;
  expect(dot.getAttribute("data-state")).toBe("live");
  expect(dot.getAttribute("aria-label")).toBe("Live feed. Taji reconnecting");
  expect(find("side.account.connections.dot")).toBeNull();
});
