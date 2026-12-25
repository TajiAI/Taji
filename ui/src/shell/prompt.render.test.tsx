// The window's composer: a question sent with no chat open starts one and goes once it is live, the conversation then
// shown where it last was, as the toolbar's agent chip shows it; while the conversation is on screen the window's
// composer is not drawn, and it comes back hidden. ⌘K and a pane head's Ask show and focus the composer drawn; a press on
// the placed conversation focuses its pane.
import { quiet, registerDom } from "@taji/kit/test/dom";
import { expect, jest, mock, test } from "bun:test";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom("http://localhost/app/");
// happy-dom has no popover API; the lists are shown by `togglePopover`.
HTMLElement.prototype.togglePopover = function (this: HTMLElement) {
  this.dataset.shown = "";
  return true;
};

const host = await import("@taji/plugin/host");
type Frames = (event: string, data: unknown) => void;
const subscriptions: { session: string; onFrame: Frames }[] = [];
mock.module("@taji/plugin/host", () => ({ ...host, agentFrames: (session: string, onFrame: Frames) => void subscriptions.push({ session, onFrame }) }));
// Voice's chimes need an audio device.
mock.module("../agent/chimes", () => ({ chime: () => {} }));
/** `agent/start`'s next answers' statuses, each taken once; 200 when none is left. */
const starts: number[] = [];
const at = (spec: string) => Bun.resolveSync(spec, import.meta.dir);
await mockModule(at("./LeftBar"), () => ({ default: () => null, useBar: () => ({ drawer: false, shown: false, toggle() {}, close() {} }) }));
// The toolbar's agent chip is its `onAgent`.
let onAgent: () => void = () => {};
await mockModule(at("./Toolbar"), () => ({
  default: (props: { onAgent: () => void }) => {
    onAgent = props.onAgent;
    return null;
  },
}));
await mockModule(at("./Dock"), () => ({ default: () => null }));
await mockModule(at("../trade/Ticket"), () => ({ default: () => null }));
const { install, live, sent } = await import("@taji/plugin/test");
install();
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { mac } = await import("@taji/kit/shell/keymap");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { keep, setting } = await import("@taji/plugin");
const { queryClient: client } = await import("@taji/plugin/window");
const { showAgent } = await import("../agent/place");
const { seat } = await import("../agent/voiceState");
const { keepDraft } = await import("../agent/drafts");
const { agentPane } = await import("../agent/plugin");
/** What `/go`'s `run` does, set by the test. */
let go: (arg: string, at: { deskId: string | null; chart: string | null }) => void | Promise<void> = () => {};
host.register([
  { id: "prompt-stub", commands: { "chart.wantSelected@1": () => {} }, panes: [agentPane, { kind: "chart", label: "Chart", Icon: () => <i />, Body: () => <i /> }, { kind: "taji.table", label: "Table", Icon: () => <i />, Body: () => <i /> }] },
  { id: "mine", items: [{ slot: "composer.command@1", id: "mine.go", order: 0, label: "Go", hint: "a word", run: (arg, at) => go(arg, at) }] },
]);
const { default: Frame } = await import("./Frame");

const CHART = { layout: { kind: "tree", value: { root: { stack: { panes: [1], active: 1 } }, focused: 1 } }, panes: [{ paneId: 1, kind: "chart" }], popup: null, chart_pane_id: 1, sync: {} } as unknown as LayoutNode;
const BESIDE = {
  ...CHART,
  layout: { kind: "tree", value: { root: { split: { id: 10, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, focused: 1 } },
  panes: [{ paneId: 1, kind: "chart" }, { paneId: 2, kind: "agent" }],
} as unknown as LayoutNode;

const LAYOUTS = [
  { id: 1, name: "Main", active: true, symbol: null, timeframe: null, panes: [1] },
  { id: 2, name: "Two", active: false, symbol: null, timeframe: null, panes: [] },
];
/** The agents `agent/adapters` lists. */
let adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null as string | null, last: true }];
/** Reads the kernel serves, by `/read/` path. */
const served = new Map<string, unknown>();
/** A desk's past chat: its empty box offers playbooks, not the first prompts. */
const PAST = [{ session: "s0", agent: "claude", title: "Earlier", at: null, pinned: false }];
/** The kernel's refusals by path, each taken once. */
const refusals = new Map<string, { status: number; body: unknown }>();

async function frame(
  agentAt: "float" | "",
  look: (it: { posted: { path: string; body: Record<string, unknown> }[]; verbs: { path: string; body: Record<string, unknown> }[]; settle: () => Promise<void> }) => Promise<void>,
) {
  const posted: { path: string; body: Record<string, unknown> }[] = [];
  const verbs: { path: string; body: Record<string, unknown> }[] = [];
  /** The stub answers at once, so `settle` is done once three turns pass with no further call. */
  let calls = 0;
  const fake = (async (url: string, init?: RequestInit) => {
    calls++;
    if (String(url).endsWith("/read/desk/d/layouts")) return new Response(JSON.stringify(LAYOUTS), { status: 200 });
    if (String(url).endsWith("/read/desk/d/layout")) return new Response(JSON.stringify(CHART), { status: 200 });
    const reading = String(url).split("/read/")[1];
    if (reading !== undefined && served.has(reading)) return new Response(JSON.stringify(served.get(reading)), { status: 200 });
    if (!String(url).includes("/verb/")) return new Promise<Response>(() => {});
    const path = String(url).split("/verb/")[1]!;
    const body = JSON.parse(String(init?.body ?? "{}"));
    if (path.startsWith("agent/")) posted.push({ path, body });
    else if (path.startsWith("desk/")) verbs.push({ path, body });
    const refused = refusals.get(path);
    refusals.delete(path);
    if (refused) return new Response(JSON.stringify(refused.body), { status: refused.status });
    if (path !== "agent/start") return new Response("{}", { status: 200 });
    const status = starts.shift() ?? 200;
    return new Response(JSON.stringify(status === 200 ? { session: "s1", agent: "claude", config: [] } : { error: "Claude Code did not answer" }), { status });
  }) as unknown as typeof fetch;
  const prev = [globalThis.fetch, window.fetch] as const;
  globalThis.fetch = fake;
  window.fetch = fake;
  client.setQueryData(["read", "agent/adapters"], adapters);
  client.setQueryData(["read", "agent/chats/d"], served.get("agent/chats/d") ?? []);
  client.setQueryData(["read", "desk/d/layout"], CHART);
  await act(async () => {
    keep("taji.agent", agentAt);
    keep("taji.composer.hide", false);
  });
  const mount = document.body.appendChild(document.createElement("div"));
  mount.className = "app";
  const root = createRoot(mount);
  const settle = () => quiet(() => String(calls));
  try {
    await act(async () =>
      root.render(
        <QueryClientProvider client={client}>
          <Frame desks={[{ id: "d", name: "Desk", active: true } as never]} link={undefined} linkRefused={null} view="desk" onView={() => {}} undecided={false} refused={null} />
        </QueryClientProvider>,
      ),
    );
    await settle();
    await look({ posted, verbs, settle });
  } finally {
    await act(async () => {
      keep("taji.composer.hide", true);
      root.unmount();
    });
    await settle();
    mount.remove();
    [globalThis.fetch, window.fetch] = prev;
  }
}

const prompt = () => document.querySelector<HTMLElement>('[data-eid="prompt"]');
const conversation = () => document.querySelector<HTMLElement>('.frame > [data-eid="agent"]')!;
/** `words` typed into `field` and Enter pressed there. */
async function enter(field: HTMLTextAreaElement, words: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field, words);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
}

test("Enter in the window's composer with no chat open starts one and sends the question once, then floats the conversation", async () => {
  await frame("", async ({ posted, settle }) => {
    expect(posted).toEqual([]);
    const field = prompt()!.querySelector("textarea")!;
    expect(field.closest("form")).not.toBeNull();
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field, "Where is support?");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => void field.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
    await settle();
    await settle();
    expect(posted.map((one) => one.path)).toEqual(["agent/start", "agent/prompt"]);
    expect(posted[1]!.body).toMatchObject({ session: "s1", text: "Where is support?" });
    expect(conversation().inert).toBe(false);
    expect(prompt()).toBeNull();
    expect(document.querySelector('[data-eid="prompt.said"]')!.textContent).toBe("Sent");
  });
});

test("the window's composer is not drawn while the conversation is shown, and comes back hidden", async () => {
  await frame("float", async ({ settle }) => {
    expect(conversation().inert).toBe(false);
    expect(prompt()).toBeNull();
    await act(async () => keep("taji.composer.hide", true));
    await act(async () => showAgent(""));
    await settle();
    expect(conversation().inert).toBe(true);
    expect(prompt()).not.toBeNull();
    expect(prompt()!.inert).toBe(true);
  });
});

test("with voice on, the conversation closing brings the window's composer back shown", async () => {
  let hears: import("../agent/voiceState").Hears | null = null;
  seat((_, heard) => {
    hears = heard;
    return { rebind: () => {}, mute: () => {}, muteVoice: () => {}, speed: () => {}, close: () => {} };
  });
  client.setQueryData(["read", "voice"], [{ id: "openai", name: "OpenAI", fields: ["key"], state: "linked", error: null, voices: [] }]);
  try {
    await frame("float", async ({ settle }) => {
      await act(async () => keep("taji.composer.hide", true));
      await act(async () => conversation().querySelector<HTMLElement>('[data-eid="agent.voice"]')!.click());
      await act(async () => hears!.ready({ provider: "openai", name: "OpenAI", voice: "marin", desk: "d", session: "v1" }));
      await act(async () => showAgent(""));
      await settle();
      expect(prompt()!.inert).toBe(false);
      expect(prompt()!.querySelector('[data-eid="agent.voice"]')!.getAttribute("aria-pressed")).toBe("true");
    });
  } finally {
    seat(null);
    client.removeQueries({ queryKey: ["read", "voice"] });
  }
});

test("voice turned on from the window's composer shows the conversation once; closed again, it stays closed while voice is on", async () => {
  let hears: import("../agent/voiceState").Hears | null = null;
  seat((_, heard) => {
    hears = heard;
    return { rebind: () => {}, mute: () => {}, muteVoice: () => {}, speed: () => {}, close: () => {} };
  });
  client.setQueryData(["read", "voice"], [{ id: "openai", name: "OpenAI", fields: ["key"], state: "linked", error: null, voices: [] }]);
  try {
    await frame("",async ({ settle }) => {
      expect(conversation().inert).toBe(true);
      await act(async () => prompt()!.querySelector<HTMLElement>('[data-eid="agent.voice"]')!.click());
      await settle();
      expect(conversation().inert).toBe(false);
      await act(async () => showAgent(""));
      await act(async () => hears!.ready({ provider: "openai", name: "OpenAI", voice: "marin", desk: "d", session: "v1" }));
      await act(async () => hears!.speaking(true));
      await settle();
      expect(conversation().inert).toBe(true);
      expect(prompt()!.querySelector('[data-eid="agent.voice"]')!.getAttribute("aria-pressed")).toBe("true");
    });
  } finally {
    seat(null);
    client.removeQueries({ queryKey: ["read", "voice"] });
  }
});

test("the conversation coming on screen takes the focus only from the window's composer: another field keeps its own", async () => {
  await frame("float", async ({ settle }) => {
    await act(async () => showAgent(""));
    await settle();
    const other = document.body.appendChild(document.createElement("input"));
    try {
      other.focus();
      await act(async () => client.setQueryData(["read", "desk/d/layout"], BESIDE));
      await settle();
      expect(conversation().dataset.place).toBe("pane");
      expect(document.activeElement === other).toBe(true);
    } finally {
      other.remove();
    }

    await act(async () => client.setQueryData(["read", "desk/d/layout"], CHART));
    await settle();
    prompt()!.querySelector("textarea")!.focus();
    await act(async () => client.setQueryData(["read", "desk/d/layout"], BESIDE));
    await settle();
    expect(document.activeElement === conversation().querySelector("textarea")).toBe(true);
  });
});

test("a chat going live takes the focus only when nothing holds it: another field keeps its own, a Send from the window's composer lands in the conversation's", async () => {
  await frame("", async ({ posted, settle }) => {
    const other = document.body.appendChild(document.createElement("input"));
    try {
      other.focus();
      await act(async () => client.setQueryData(["read", "desk/d/layout"], BESIDE));
      await settle();
      await settle();
      expect(posted.map((one) => one.path)).toEqual(["agent/start"]);
      expect(conversation().querySelector("textarea")).not.toBeNull();
      expect(document.activeElement === other).toBe(true);
    } finally {
      other.remove();
    }
  });
  await frame("", async ({ posted, settle }) => {
    const field = prompt()!.querySelector("textarea")!;
    field.focus();
    await enter(field, "Where is support?");
    await settle();
    await settle();
    expect(posted.map((one) => one.path)).toEqual(["agent/start", "agent/prompt"]);
    expect(document.activeElement === conversation().querySelector("textarea")).toBe(true);
  });
});

test("a chat going live from a button's press (the dock's, a chip) takes the focus: a button takes no keys", async () => {
  await frame("", async ({ settle }) => {
    const pressed = document.body.appendChild(document.createElement("button"));
    try {
      pressed.focus();
      await act(async () => client.setQueryData(["read", "desk/d/layout"], BESIDE));
      await settle();
      await settle();
      expect(document.activeElement === conversation().querySelector("textarea")).toBe(true);
    } finally {
      pressed.remove();
    }
  });
});

test("the toolbar's agent chip shows the conversation where it last was: floating, in its pane, or in its own window only when kept there", async () => {
  let opened = 0;
  const bridge = { open: async () => void opened++, close: async () => {}, on: () => () => {}, out: () => () => {}, docks: async () => {}, canDock: () => () => {} };
  (globalThis as { taji?: unknown }).taji = { agent: bridge };
  try {
    await frame("", async ({ settle }) => {
      // Hidden, no pane: it floats, though the app could pop it out.
      await act(async () => onAgent());
      await settle();
      expect(setting("taji.agent", "")).toBe("float");
      expect(conversation().inert).toBe(false);
      expect(opened).toBe(0);

      // Hidden with its pane on the layout: the pane draws it and the chip leaves it there.
      await act(async () => showAgent(""));
      await act(async () => client.setQueryData(["read", "desk/d/layout"], BESIDE));
      await settle();
      expect(conversation().dataset.place).toBe("pane");
      await act(async () => onAgent());
      await settle();
      expect(setting("taji.agent", "float")).toBe("");
      expect(opened).toBe(0);

      // Kept in its own window: the chip fronts that window.
      await act(async () => showAgent("window"));
      opened = 0;
      await act(async () => onAgent());
      expect(opened).toBe(1);
      expect(setting("taji.agent", "")).toBe("window");
    });
  } finally {
    delete (globalThis as { taji?: unknown }).taji;
  }
});

test("a refused start hands the held question back to the field, and the next Send after a start that opens sends it once", async () => {
  starts.push(500);
  await frame("", async ({ posted, settle }) => {
    await enter(prompt()!.querySelector("textarea")!, "Where is support?");
    await settle();
    expect(posted.map((one) => one.path)).toEqual(["agent/start"]);
    expect(conversation().textContent).toContain("Claude Code did not answer");
    await act(async () => showAgent(""));
    await settle();
    const field = prompt()!.querySelector("textarea")!;
    expect(field.value).toBe("Where is support?");

    await enter(field, field.value);
    await settle();
    await settle();
    expect(posted.map((one) => one.path)).toEqual(["agent/start", "agent/start", "agent/prompt"]);
    expect(posted[2]!.body).toMatchObject({ session: "s1", text: "Where is support?" });
  });
});

test("an ended chat's composer says Send reopens it, and Send does: the desk's current chat started again, the question sent once", async () => {
  subscriptions.length = 0;
  await frame("float", async ({ posted, settle }) => {
    expect(posted.map((one) => one.path)).toEqual(["agent/start"]);
    await act(async () => subscriptions.at(-1)!.onFrame("closed", {}));
    await settle();
    const field = conversation().querySelector("textarea")!;
    expect(field.placeholder).toBe("This chat has ended. Ask to reopen it");
    await enter(field, "Still there?");
    await settle();
    await settle();
    expect(posted.map((one) => one.path)).toEqual(["agent/start", "agent/start", "agent/prompt"]);
    expect(posted[1]!.body).toMatchObject({ agent: "claude", desk: "d" });
    expect(posted[1]!.body).not.toHaveProperty("new");
    expect(posted[2]!.body).toMatchObject({ session: "s1", text: "Still there?" });
  });
});

test("the window's composer is two tiers: the field and Send in the box, then `+`, the note and the pickers in the row under it; bare with Hiding off, on a glass plate with it on", async () => {
  await frame("", async ({ settle }) => {
    const box = prompt()!.querySelector('[data-slot="aui_composer-shell"]')!;
    const row = prompt()!.querySelector('[data-slot="aui_composer-row"]')!;
    expect(box.querySelector("textarea")).not.toBeNull();
    expect(box.querySelector('[aria-label="Send message"]')).not.toBeNull();
    expect(box.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect([...row.querySelectorAll("[data-eid]")].map((one) => one.getAttribute("data-eid"))).toEqual(["agent.add", "prompt.agent", "prompt.thread"]);
    expect(row.textContent).toContain("Your agent can make mistakes. Not financial advice.");
    expect(prompt()!.classList.contains("float")).toBe(false);
    await act(async () => keep("taji.composer.hide", true));
    await settle();
    expect(prompt()!.classList.contains("float")).toBe(true);
  });
});

test("Hiding on, the hidden composer's place is the agent's orb, whose press shows it with the field focused; Hiding off, no orb", async () => {
  await frame("", async ({ settle }) => {
    const orb = () => document.querySelector<HTMLButtonElement>('[data-eid="prompt.orb"]');
    expect(orb()).toBeNull();
    await act(async () => keep("taji.composer.hide", true));
    await settle();
    expect([prompt()!.inert, orb()!.inert, orb()!.getAttribute("aria-label")]).toEqual([true, false, "Open the composer"]);
    await act(async () => orb()!.click());
    await settle();
    expect([prompt()!.inert, orb()!.inert, orb()!.dataset.shown]).toEqual([false, true, "true"]);
    expect(document.activeElement === prompt()!.querySelector("textarea")).toBe(true);
  });
});

const said = () => document.querySelector('[data-eid="prompt.said"]')!.textContent;
const words = () => prompt()!.querySelector("textarea")!.value;

test("each Window command posts its route with the argument, starts no agent and leaves the field empty", async () => {
  await frame("", async ({ posted, verbs, settle }) => {
    const field = () => prompt()!.querySelector("textarea")!;
    const last = () => verbs.at(-1)!;
    await enter(field(), "/open chart");
    await settle();
    expect(last()).toEqual({ path: "desk/d/layout/popup", body: { kind: "chart" } });
    expect(words()).toBe("");

    await enter(field(), "/split Chart");
    await settle();
    expect(last()).toEqual({ path: "desk/d/layout/add_pane", body: { kind: "chart" } });
    expect(words()).toBe("");

    await enter(field(), "/layout two");
    await settle();
    expect(last()).toEqual({ path: "desk/d/layouts/pick", body: { id: 2 } });
    expect(words()).toBe("");

    // The symbol box's own commit, on the focused chart, for the first symbol the search names.
    await enter(field(), "/symbol aapl");
    await settle();
    const get = sent.filter((one) => one.type === "get").at(-1)!;
    expect(get).toMatchObject({ product: "search", query: "search=aapl" });
    await act(async () => live().frame({ type: "json", id: get.id, body: { rows: [{ symbol: "AAPL", item: "equity:AAPL" }, { symbol: "AAPL.X", item: "equity:AAPL.X" }] } }));
    await settle();
    expect(last()).toEqual({ path: "desk/d/chart/1/set_symbol", body: { symbol: "equity:AAPL" } });
    expect(words()).toBe("");

    // `/alert` presses the focused chart's head Alert, as ⌥A does.
    const alert = document.body.appendChild(document.createElement("button"));
    alert.dataset.eid = "w.1.alert";
    let pressed = 0;
    alert.addEventListener("click", () => void pressed++);
    await enter(field(), "/alert");
    await settle();
    alert.remove();
    expect(pressed).toBe(1);
    expect(words()).toBe("");

    expect(posted).toEqual([]);
    expect(conversation().inert).toBe(true);
  });
});

test("a refused Window command keeps the draft and says the kernel's words in the composer's line; no agent starts", async () => {
  await frame("", async ({ posted, verbs, settle }) => {
    const field = () => prompt()!.querySelector("textarea")!;
    await enter(field(), "/layout nope");
    await settle();
    expect(words()).toBe("/layout nope");
    expect(said()).toBe('No layout is named "nope". This desk has Main, Two.');
    // The same words are drawn above the composer's row, and typing clears them.
    expect(document.querySelector('[data-eid="agent.refusal"]')!.textContent).toBe('No layout is named "nope". This desk has Main, Two.');
    await act(async () => void field().dispatchEvent(new Event("input", { bubbles: true })));
    expect(document.querySelector('[data-eid="agent.refusal"]')).toBeNull();
    expect(verbs.map((one) => one.path)).toEqual([]);

    refusals.set("desk/d/layout/add_pane", { status: 409, body: { error: "no_room", reason: "no room for a Chart beside the focused pane" } });
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field(), "/split chart");
      field().dispatchEvent(new Event("input", { bubbles: true }));
    });
    await act(async () => void field().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
    await settle();
    expect(verbs.at(-1)).toEqual({ path: "desk/d/layout/add_pane", body: { kind: "chart" } });
    expect(said()).toBe("No room for a Chart beside the focused pane");
    expect(words()).toMatch(/^\/split chart/);
    expect(posted).toEqual([]);
  });
});

test("a plugin's command runs its `run` with the argument, the desk and the focused chart, and a rejection is its words with the draft kept", async () => {
  await frame("", async ({ posted, settle }) => {
    const field = () => prompt()!.querySelector("textarea")!;
    const calls: unknown[] = [];
    go = (arg, at) => void calls.push([arg, at]);
    await enter(field(), "/go  two words ");
    await settle();
    expect(calls).toEqual([["two words", { deskId: "d", chart: "desk/d/chart/1" }]]);
    expect(words()).toBe("");

    go = () => Promise.reject(new Error('No column set "x"'));
    await enter(field(), "/go x");
    await settle();
    expect(said()).toBe('No column set "x"');
    expect(words()).toBe("/go x");
    expect(posted).toEqual([]);
  });
});

test("`/` lists Window, then Plugins, then the agent's own; any other word is sent to the agent as text", async () => {
  await frame("", async ({ posted, settle }) => {
    const field = prompt()!.querySelector("textarea")!;
    expect(field.getAttribute("aria-expanded")).toBe("false");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field, "/");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle();
    const popup = document.querySelector('[data-eid="agent.slash"]')!;
    expect([...popup.querySelectorAll("[data-eid^='agent.slash.group.']")].map((one) => one.textContent)).toEqual(["Window", "Plugins", "Agent"]);
    expect([...popup.querySelectorAll("[data-eid^='agent.slash.']:not([data-eid*='.group.'])")].map((one) => one.getAttribute("data-eid"))).toEqual([
      "agent.slash.open",
      "agent.slash.split",
      "agent.slash.layout",
      "agent.slash.symbol",
      "agent.slash.alert",
      "agent.slash.plugin.mine.go",
      "agent.slash.clear",
    ]);
    expect(popup.textContent).toContain("a word · mine");
    // The list is a top-layer popover, and the field says it is open and what it controls; closed, it says it is not.
    expect(popup.getAttribute("popover")).toBe("manual");
    expect(popup.hasAttribute("data-shown")).toBe(true);
    expect(field.getAttribute("role")).toBe("combobox");
    expect(field.getAttribute("aria-expanded")).toBe("true");
    expect(field.getAttribute("aria-controls")).toBe(popup.id);
    expect(popup.id).not.toBe("");

    // After `/open ` the list completes a pane, by the registry's labels.
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(field, "/open ch");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle();
    expect([...document.querySelectorAll("[data-eid^='agent.slash.pane.']")].map((one) => [one.getAttribute("data-eid"), one.textContent])).toEqual([["agent.slash.pane.open.chart", "Chart"]]);

    await enter(field, "/nope now");
    await settle();
    await settle();
    expect(posted.map((one) => one.path)).toEqual(["agent/start", "agent/prompt"]);
    expect(posted[1]!.body).toMatchObject({ text: "/nope now" });
  });
});

const AAPL = {
  ...CHART,
  panes: [{ paneId: 1, kind: "chart", symbol: "equity:AAPL", timeframe: "5m" }],
} as unknown as LayoutNode;
/** Six charts side by side: one more than a question's mentions. */
const SIX = (() => {
  const row = (ids: number[]): unknown => (ids.length === 1 ? { stack: { panes: ids, active: ids[0] } } : { split: { id: 100 + ids[0]!, dir: "row", at: 12, a: { stack: { panes: [ids[0]], active: ids[0] } }, b: row(ids.slice(1)) } });
  return {
    ...CHART,
    layout: { kind: "tree", value: { root: row([1, 2, 3, 4, 5, 6]), focused: 1 } },
    panes: [1, 2, 3, 4, 5, 6].map((paneId) => ({ paneId, kind: "chart", symbol: `equity:S${paneId}` })),
  } as unknown as LayoutNode;
})();
const ask = (paneId: number) => document.querySelector<HTMLElement>(`[data-pane-id="${paneId}"] [data-eid="pane.ask"]`)!;
const chips = () => [...document.querySelectorAll('[data-eid="agent.mention.chip"]')].map((one) => one.textContent);
const key = (init: KeyboardEventInit) =>
  act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init, metaKey: mac(), ctrlKey: !mac() })));

test("⌘K shows and focuses the window's composer, and the conversation's when it is shown; ⌘⇧T alone opens the symbol search", async () => {
  const symbol = document.body.appendChild(document.createElement("button"));
  symbol.dataset.eid = "toolbar.symbol";
  let searches = 0;
  symbol.addEventListener("click", () => void searches++);
  try {
    await frame("", async () => {
      await act(async () => keep("taji.composer.hide", true));
      await act(async () => void (document.activeElement as HTMLElement | null)?.blur());
      expect(prompt()!.inert).toBe(true);
      await key({ key: "k", code: "KeyK" });
      expect(prompt()!.inert).toBe(false);
      expect(document.activeElement).toBe(prompt()!.querySelector("textarea"));

      await key({ key: "T", code: "KeyT", shiftKey: true });
      expect(searches).toBe(1);
      await key({ key: "k", code: "KeyK" });
      expect(searches).toBe(1);
    });
    await frame("float", async () => {
      await act(async () => void (document.activeElement as HTMLElement | null)?.blur());
      await key({ key: "k", code: "KeyK" });
      expect(document.activeElement === conversation().querySelector("textarea")).toBe(true);
    });
  } finally {
    symbol.remove();
  }
});

test("Ask puts the pane's chip on the draft once and focuses the composer; the question carries the mention", async () => {
  await frame("", async ({ posted, settle }) => {
    await act(async () => keep("taji.composer.hide", true));
    await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
    await settle();
    await act(async () => ask(1).click());
    await act(async () => ask(1).click());
    expect(chips()).toEqual(["Chart · AAPL"]);
    expect(prompt()!.inert).toBe(false);
    expect(document.activeElement).toBe(prompt()!.querySelector("textarea"));

    await enter(prompt()!.querySelector("textarea")!, "Where is support?");
    await settle();
    await settle();
    expect(posted.at(-1)!.body).toMatchObject({
      text: "Where is support?",
      mentions: [{ uri: "taji://desk/d/chart/1/view", name: "Chart · AAPL", text: "Chart AAPL 5m" }],
    });
  });
});

test("Hiding on, a click out of the composer hides it again though it holds a draft, and the draft is kept", async () => {
  await frame("", async ({ settle }) => {
    await act(async () => keep("taji.composer.hide", true));
    await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
    await settle();
    await act(async () => ask(1).click());
    expect(prompt()!.inert).toBe(false);
    jest.useFakeTimers();
    try {
      await act(async () => void (document.activeElement as HTMLElement | null)?.blur());
      await act(async () => void jest.advanceTimersByTime(300));
    } finally {
      jest.useRealTimers();
    }
    expect(prompt()!.inert).toBe(true);
    expect(chips()).toEqual(["Chart · AAPL"]);
  });
});

test("Ask at the mention cap adds nothing and says the cap in the composer's line", async () => {
  await frame("", async ({ settle }) => {
    await act(async () => client.setQueryData(["read", "desk/d/layout"], SIX));
    await settle();
    for (const id of [1, 2, 3, 4, 5]) await act(async () => ask(id).click());
    expect(chips()).toHaveLength(5);
    await act(async () => ask(6).click());
    expect(chips()).toHaveLength(5);
    expect(document.querySelector('[data-eid="agent.refusal"]')!.textContent).toBe("A question carries at most 5 mentions");
  });
});

test("a press on the conversation placed over its pane focuses that pane once; a float, or the pane already focused, posts nothing", async () => {
  const press = () => act(async () => void conversation().dispatchEvent(new MouseEvent("pointerdown", { bubbles: true, cancelable: true })));
  const focuses = (verbs: { path: string; body: Record<string, unknown> }[]) => verbs.filter((one) => one.path === "desk/d/layout/focus_pane");
  await frame("", async ({ verbs, settle }) => {
    await act(async () => client.setQueryData(["read", "desk/d/layout"], BESIDE));
    await settle();
    expect(conversation().dataset.place).toBe("pane");
    await press();
    await settle();
    expect(focuses(verbs)).toEqual([{ path: "desk/d/layout/focus_pane", body: { pane_id: 2 } }]);

    // Already the focused pane: nothing more is said.
    const focused = { ...BESIDE, layout: { kind: "tree", value: { ...(BESIDE.layout as { value: object }).value, focused: 2 } } } as unknown as LayoutNode;
    await act(async () => client.setQueryData(["read", "desk/d/layout"], focused));
    await settle();
    await press();
    expect(focuses(verbs)).toHaveLength(1);
  });
  await frame("float", async ({ verbs, settle }) => {
    await settle();
    expect(conversation().dataset.place).toBeUndefined();
    await press();
    expect(focuses(verbs)).toEqual([]);
  });
});

const TABLE = { ...CHART, layout: { kind: "tree", value: { root: { stack: { panes: [3], active: 3 } }, focused: 3 } }, panes: [{ paneId: 3, kind: "taji.table", title: "Two names", props: { source: { table: "t1" } } }] } as unknown as LayoutNode;

test("⌘⇧K asks about the focused pane as its head's button does: a stock pane mentioned at its own path, the composer shown", async () => {
  keepDraft("d", { chips: [] });
  await frame("", async ({ posted, settle }) => {
    await act(async () => keep("taji.composer.hide", true));
    await act(async () => client.setQueryData(["read", "desk/d/layout"], TABLE));
    await settle();
    expect(prompt()!.inert).toBe(true);
    await key({ key: "K", code: "KeyK", shiftKey: true });
    expect(chips()).toEqual(["Two names"]);
    expect(prompt()!.inert).toBe(false);
    expect(document.activeElement).toBe(prompt()!.querySelector("textarea"));

    await enter(prompt()!.querySelector("textarea")!, "Why these two?");
    await settle();
    await settle();
    expect(posted.at(-1)!.body).toMatchObject({
      mentions: [{ uri: "taji://desk/d/layout/panes/3", name: "Two names", text: JSON.stringify({ kind: "taji.table", title: "Two names", props: { source: { table: "t1" } } }) }],
    });
  });
});

test("Ask on a chart with objects selected adds them as a mention beside its view; with another pane's selection, only the view", async () => {
  keepDraft("d", { chips: [] });
  const body = { primitive: { kind: "horizontal", payload: { anchor: { price: 184.8 } } } };
  served.set("desk/d/chart/1/objects", [{ id: "o1", kind: "horizontal", node: "desk/d/chart/1/objects/o1" }, { id: "o2", kind: "horizontal", node: "desk/d/chart/1/objects/o2" }]);
  served.set("desk/d/chart/1/objects/o1", body);
  try {
    served.set("ui/cursor", { desk: "d", pane: 1, selection: ["o1"], at_utc: 1, price: null, time: null });
    await frame("", async ({ settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
      await settle();
      await act(async () => ask(1).click());
      await settle();
      expect(chips()).toEqual(["Chart · AAPL", "Selected horizontal"]);
    });
    keepDraft("d", { chips: [] });
    served.set("ui/cursor", { desk: "d", pane: 2, selection: ["o1"], at_utc: 1, price: null, time: null });
    await frame("", async ({ settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
      await settle();
      await act(async () => ask(1).click());
      await settle();
      expect(chips()).toEqual(["Chart · AAPL"]);
    });
  } finally {
    served.clear();
  }
});

/** `read/desk/<id>/playbooks` rows: the params and questions the window reads off them. */
const PLAYBOOKS = [
  { id: "gap-day", question: "It gapped this morning. What do days like this usually do?", params: { symbol: { about: null, default: "equity:SPY", fills: "symbol" }, within: { about: null, default: 0.5 } } },
  { id: "breakout-swing", question: "What is breaking out tonight?", params: { symbols: { about: null, default: ["equity:AAPL"], fills: "symbols" }, lookback: { about: null, default: 50 } } },
  { id: "is-this-real", question: "Does this pattern, level or print have an edge?", params: { when: { about: null, default: null, fills: "signal" }, horizons: { about: null, default: [5, 20] } } },
  { id: "earnings-hold", question: "Should I hold this through earnings?", params: { report: { about: null, default: null }, symbols: { about: null, default: ["equity:AAPL"], fills: "symbols" } } },
  { id: "value-screen", question: "Which companies screen well?", params: { top: { about: null, default: 20 } } },
].map((one) => ({ ...one, origin: "taji", needs: [], readiness: [] }));

test("the empty box offers the playbooks the chart's symbol fills, agent linked or not, and no generic starter; a pick runs it on the desk, and its answer opens", async () => {
  const offers = () => [...(prompt()?.querySelectorAll<HTMLElement>('[data-eid^="agent.offer."]') ?? [])];
  adapters = [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }];
  served.set("desk/d/chart/1/view", { symbol: "equity:AAPL" });
  served.set("desk/d/playbooks", PLAYBOOKS);
  served.set("agent/chats/d", PAST);
  // The canvas measured, so the answers draw over it.
  const measured = HTMLElement.prototype.getBoundingClientRect;
  HTMLElement.prototype.getBoundingClientRect = () => ({ x: 0, y: 0, top: 0, left: 0, right: 1200, bottom: 800, width: 1200, height: 800, toJSON: () => ({}) });
  try {
    await frame("", async ({ posted, verbs, settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
      await settle();
      expect(offers().map((one) => one.textContent)).toEqual(["It gapped this morning. What do days like this usually do? AAPL", "What is breaking out tonight? AAPL"]);
      await act(async () => offers()[0]!.click());
      await settle();
      expect(verbs).toEqual([{ path: "desk/d/playbooks/gap-day/run", body: { params: { symbol: "equity:AAPL" } } }]);
      expect(posted).toEqual([]);
      expect(offers()).toEqual([]);
      const answer = { pane_id: 9, kind: "taji.card", props: { study: "s1" }, title: "Gap day", chat: null, at_utc: 1, last_focus_utc: 1, lease: null, badge: null, origin: null, state: null, sentence: null };
      await act(async () => client.setQueryData(["read", "desk/d/layout"], { ...AAPL, answers: [answer], shown: 9 }));
      await settle();
      expect(document.querySelector('[data-eid="answers.chip.9"]')?.textContent).toBe("Gap day");
    });
    adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
    await frame("", async ({ settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
      await settle();
      expect(offers().map((one) => one.textContent)).toEqual(["It gapped this morning. What do days like this usually do? AAPL", "What is breaking out tonight? AAPL"]);
      expect(document.body.textContent).not.toContain("What's the trend");
    });
  } finally {
    HTMLElement.prototype.getBoundingClientRect = measured;
    adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
    served.clear();
  }
});

test("with no agent linked a refused pick says the kernel's words and offers the playbooks again, nothing typed", async () => {
  const offers = () => [...(prompt()?.querySelectorAll<HTMLElement>('[data-eid^="agent.offer."]') ?? [])];
  adapters = [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }];
  served.set("desk/d/chart/1/view", { symbol: "equity:AAPL" });
  served.set("desk/d/playbooks", PLAYBOOKS);
  served.set("agent/chats/d", PAST);
  refusals.set("desk/d/playbooks/gap-day/run", { status: 409, body: { error: "busy", reason: "A playbook is already reading on this desk" } });
  try {
    await frame("", async ({ verbs, settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
      await settle();
      await act(async () => offers()[0]!.click());
      await settle();
      expect(verbs).toEqual([{ path: "desk/d/playbooks/gap-day/run", body: { params: { symbol: "equity:AAPL" } } }]);
      expect(document.querySelector('[data-eid="agent.refusal"]')?.textContent).toContain("A playbook is already reading on this desk");
      expect(offers().map((one) => one.dataset.eid)).toEqual(["agent.offer.gap-day", "agent.offer.breakout-swing"]);
    });
  } finally {
    refusals.clear();
    adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
    served.clear();
  }
});

/** The AAPL chart beside a table over `mine.levels`, `focused` the pane focused. */
const signalled = (focused: number, words?: Record<string, string>) =>
  ({
    ...AAPL,
    layout: { kind: "tree", value: { root: { split: { id: 10, dir: "row", at: 12, a: { stack: { panes: [1], active: 1 } }, b: { stack: { panes: [2], active: 2 } } } }, focused } },
    panes: [...AAPL.panes, { paneId: 2, kind: "taji.table", title: "My levels", props: { source: { product: "mine.levels", ...(words && { words }) } } }],
  }) as unknown as LayoutNode;

test("with no agent linked, a box pointed at a product pane offers Is this real?, its when the product's rows on the symbols; a pick posts it", async () => {
  const offers = () => [...(prompt()?.querySelectorAll<HTMLElement>('[data-eid^="agent.offer."]') ?? [])];
  const real = () => prompt()?.querySelector<HTMLElement>('[data-eid="agent.offer.is-this-real"]') ?? null;
  adapters = [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }];
  served.set("desk/d/chart/1/view", { symbol: "equity:AAPL" });
  served.set("desk/d/playbooks", PLAYBOOKS);
  served.set("agent/chats/d", PAST);
  try {
    await frame("", async ({ verbs, settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/layout"], signalled(1)));
      await settle();
      expect(real()).toBeNull();
      await act(async () => client.setQueryData(["read", "desk/d/layout"], signalled(2)));
      await settle();
      expect(offers().map((one) => one.textContent)).toContain("Does this pattern, level or print have an edge? My levels");
      await act(async () => real()!.click());
      await settle();
      expect(verbs).toEqual([{ path: "desk/d/playbooks/is-this-real/run", body: { params: { when: { product: "mine.levels", symbols: ["equity:AAPL"], timeframe: null, where: {} } } } }]);

      // A chip names the pane over the focused chart; its own symbols are the events' symbols.
      await act(async () => client.setQueryData(["read", "desk/d/layout"], signalled(1, { symbols: "equity:MSFT, equity:NVDA" })));
      await act(async () => keepDraft("d", { chips: [{ uri: "taji://desk/d/layout/panes/2", name: "My levels", path: "desk/d/layout/panes/2", text: "" }] }));
      await settle();
      await act(async () => real()!.click());
      await settle();
      expect(verbs.at(-1)).toEqual({ path: "desk/d/playbooks/is-this-real/run", body: { params: { when: { product: "mine.levels", symbols: ["equity:MSFT", "equity:NVDA"], timeframe: null, where: {} } } } });

      // A word the events cannot carry: not offered.
      await act(async () => client.setQueryData(["read", "desk/d/layout"], signalled(2, { symbols: "equity:MSFT", strike: "100" })));
      await act(async () => keepDraft("d", { chips: [] }));
      await settle();
      expect(real()).toBeNull();
    });
  } finally {
    keepDraft("d", { chips: [] });
    adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
    served.clear();
  }
});

test("a playbook is offered on the chart's item by what its params declare they fill, not by their names", async () => {
  const offers = () => [...(prompt()?.querySelectorAll<HTMLElement>('[data-eid^="agent.offer."]') ?? [])];
  adapters = [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }];
  served.set("desk/d/chart/1/view", { symbol: "equity:AAPL" });
  const rows = [
    { id: "by-ticker", question: "Ticker question?", params: { ticker: { about: null, default: null, fills: "symbol" }, within: { about: null, default: 1 } } },
    { id: "undeclared", question: "Undeclared question?", params: { symbol: { about: null, default: null }, within: { about: null, default: 1 } } },
    { id: "needs-more", question: "Needs more?", params: { ticker: { about: null, default: null, fills: "symbol" }, report: { about: null, default: null } } },
  ].map((one) => ({ ...one, origin: "taji", needs: [], readiness: [] }));
  served.set("desk/d/playbooks", rows);
  served.set("agent/chats/d", PAST);
  try {
    await frame("", async ({ verbs, settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/playbooks"], rows));
      await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
      await settle();
      expect(offers().map((one) => one.textContent)).toEqual(["Ticker question? AAPL"]);
      await act(async () => offers()[0]!.click());
      await settle();
      expect(verbs).toEqual([{ path: "desk/d/playbooks/by-ticker/run", body: { params: { ticker: "equity:AAPL" } } }]);
    });
  } finally {
    adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
    served.clear();
  }
});

test("with no agent linked, an offer the kernel refuses says the refusal on the visible line above the box, kept until the next edit", async () => {
  const offers = () => [...(prompt()?.querySelectorAll<HTMLElement>('[data-eid^="agent.offer."]') ?? [])];
  const line = () => document.querySelector('[data-eid="agent.refusal"]')?.textContent ?? null;
  adapters = [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }];
  served.set("desk/d/chart/1/view", { symbol: "equity:AAPL" });
  const rows = [{ id: "by-ticker", question: "Ticker question?", params: { ticker: { about: null, default: null, fills: "symbol" } }, origin: "taji", needs: [], readiness: [] }];
  served.set("desk/d/playbooks", rows);
  served.set("agent/chats/d", PAST);
  try {
    await frame("", async ({ settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/playbooks"], rows));
      await act(async () => client.setQueryData(["read", "desk/d/layout"], AAPL));
      await settle();
      refusals.set("desk/d/playbooks/by-ticker/run", { status: 400, body: { error: "bad_ask", reason: "step 1: missing field `session`" } });
      await act(async () => offers()[0]!.click());
      await settle();
      expect(line() ?? "no line").toContain("Step 1: missing field `session`");
      await settle();
      expect(line() ?? "no line").toContain("Step 1: missing field `session`");
      const field = prompt()!.querySelector("textarea")!;
      await act(async () => void field.dispatchEvent(new Event("input", { bubbles: true })));
      expect(line()).toBeNull();
    });
  } finally {
    refusals.clear();
    adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
    served.clear();
  }
});

test("with no agent linked, Is this real? is offered on a chip naming a horizontal line or ray, its trigger the kernel's level crossing the price on the chart's item, interval and session, and on an answer over a product; not on a bare chart", async () => {
  const real = () => prompt()?.querySelector<HTMLElement>('[data-eid="agent.offer.is-this-real"]') ?? null;
  adapters = [{ id: "claude", name: "Claude Code", installed: false, why: "Install Claude Code", last: false }];
  // The kernel's layout names the pane's symbol bare; its chart's view names it with its kind, and the session it draws.
  const view = { symbol: "equity:AAPL", timeframe: "5m", session: "regular" };
  served.set("desk/d/chart/1/view", view);
  served.set("desk/d/playbooks", PLAYBOOKS);
  served.set("agent/chats/d", PAST);
  const bare = { ...AAPL, panes: [{ paneId: 1, kind: "chart", symbol: "AAPL", timeframe: "5m" }] } as unknown as LayoutNode;
  /** The posted `when`, as the kernel's `the_windows_drawn_line_signal_is_events_and_runs_is_this_real` reads it. */
  const posted = (verb: { body: unknown } | undefined) => JSON.stringify((verb?.body as { params: { when: unknown } } | undefined)?.params.when);
  const line = (kind: string, price: number) =>
    ({ uri: "taji://desk/d/chart/1/selection", path: "desk/d/chart/1/selection", name: `Selected ${kind}`, text: JSON.stringify([{ id: "o1", kind, body: { primitive: { kind, payload: { anchor: { price } } } } }]) });
  try {
    await frame("", async ({ verbs, settle }) => {
      await act(async () => client.setQueryData(["read", "desk/d/playbooks"], PLAYBOOKS));
      await act(async () => client.setQueryData(["read", "desk/d/chart/1/view"], view));
      await act(async () => client.setQueryData(["read", "desk/d/layout"], bare));
      await settle();
      expect(real()).toBeNull();

      await act(async () => keepDraft("d", { chips: [line("horizontal", 100.5)] }));
      await settle();
      await act(async () => real()!.click());
      await settle();
      expect(verbs.map((one) => one.path)).toEqual(["desk/d/playbooks/is-this-real/run"]);
      expect(posted(verbs.at(-1))).toBe('{"trigger":{"symbol":"equity:AAPL","when":"crosses","price":100.5,"interval":"5m","session":"regular"},"symbols":["equity:AAPL"],"timeframe":"5m"}');

      // A horizontal ray as the kernel lists it: a drawing whose one point carries the price.
      const ray = { uri: "taji://desk/d/chart/1/selection", path: "desk/d/chart/1/selection", name: "Selected drawing", text: JSON.stringify([{ id: "o2", kind: "drawing", body: { primitive: { kind: "drawing", payload: { tool: "horizontal_ray", points: [{ kind: "time_price", time: 1_791_878_400, price: 186.25 }] } } } }]) };
      await act(async () => keepDraft("d", { chips: [ray] }));
      await settle();
      expect(real()?.textContent ?? "no offer").toContain("AAPL 186.25");
      await act(async () => real()!.click());
      await settle();
      expect(posted(verbs.at(-1))).toBe('{"trigger":{"symbol":"equity:AAPL","when":"crosses","price":186.25,"interval":"5m","session":"regular"},"symbols":["equity:AAPL"],"timeframe":"5m"}');

      // A drawing with no one price is no level.
      await act(async () => keepDraft("d", { chips: [line("fib_circles", 1)] }));
      await settle();
      expect(real()).toBeNull();

      // An answer over a product, named by its chip.
      const answer = { pane_id: 9, kind: "taji.card", props: { source: { product: "mine.levels" } }, title: "My levels", chat: null, at_utc: 1, last_focus_utc: 1, lease: null, badge: null, origin: null, state: null, sentence: null };
      await act(async () => client.setQueryData(["read", "desk/d/layout"], { ...AAPL, answers: [answer], shown: 9 }));
      await act(async () => keepDraft("d", { chips: [{ uri: "taji://desk/d/layout/panes/9", name: "My levels", path: "desk/d/layout/panes/9", text: "" }] }));
      await settle();
      await act(async () => real()!.click());
      await settle();
      expect(verbs.at(-1)).toEqual({ path: "desk/d/playbooks/is-this-real/run", body: { params: { when: { product: "mine.levels", symbols: ["equity:AAPL"], timeframe: null, where: {} } } } });
    });
  } finally {
    keepDraft("d", { chips: [] });
    adapters = [{ id: "claude", name: "Claude Code", installed: true, why: null, last: true }];
    served.clear();
  }
});
