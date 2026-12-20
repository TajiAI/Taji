import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, mock, test } from "bun:test";
import type { LinkNode } from "@taji/plugin";
import type { FormsNode, LinkForm } from "./forms";
import linked from "../../../engine/crates/taji/tests/fixtures/wire/link-linked.json";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";

// A phone's page: a host that is not loopback, and no `window.taji` bridge.
registerDom("https://taji.example.ts.net/app/");

const FORMS = (served as unknown as { forms: LinkForm[] }).forms;
const FRED = FORMS.find((one) => one.form === "fred")!;
const PAIR: LinkForm = { ...FRED, form: "remote", plugin: "tailscale", group: "Phone", title: "Remote Control", act: "Begin", fields: [], sources: [], post: { route: "remote/link", body: {} } };
const READS: Record<string, unknown> = { link: linked, "link/forms": { ...served, forms: [...(served as unknown as FormsNode).forms, PAIR] }, flows: {} };
const posts: { url: string; body: unknown }[] = [];
// The device token each post carried, and the posts the kernel is to refuse for a Face ID past five minutes (401 `passkey`).
const tokens: string[] = [];
let stale = 0;
const REQUEST = { challenge: "c2", rpId: "taji.example.ts.net", allowCredentials: [] };
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method !== "POST") return Promise.resolve(Response.json(READS[url.replace("/read/", "")] ?? null));
  if (url === "/verb/remote/challenge") return Promise.resolve(Response.json({ id: "a1", publicKey: REQUEST }));
  if (url === "/app/token") return Promise.resolve(Response.json({ token: "fresh", rp_id: REQUEST.rpId, user_id: "u1", accepted: ["cred1"] }));
  if (url === "/verb/ui/settings/set") return Promise.resolve(Response.json({ ok: true }));
  if (url === "/verb/flow/hand") {
    posts.push({ url, body: JSON.parse(String(init.body)) });
    return Promise.resolve(Response.json({ opened: true, session: "hand-s1" }));
  }
  posts.push({ url, body: JSON.parse(String(init.body)) });
  tokens.push((init.headers as Record<string, string>)["x-taji-token"]!);
  if (stale > 0) {
    stale--;
    return Promise.resolve(Response.json({ error: "passkey", reason: "Face ID again to do this" }, { status: 401 }));
  }
  return Promise.resolve(Response.json({ opened: true }));
}) as unknown as typeof fetch;
(globalThis as { PublicKeyCredential?: unknown }).PublicKeyCredential = { parseRequestOptionsFromJSON: (options: unknown) => options };
Object.defineProperty(navigator, "credentials", {
  configurable: true,
  value: { get: async () => ({ toJSON: () => ({ id: "cred1", type: "public-key", response: {} }) }) },
});

// The welcome's art draws on a canvas 2D context, which no test DOM has.
mock.module("../art/exchange", () => ({ mountExchange: () => ({ dispose() {} }) }));

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { keep, setting } = await import("@taji/plugin");
const { queryClient } = await import("@taji/plugin/window");
const { askPasskey } = await import("@taji/plugin/host");
const { default: StepUp, stepUp } = await import("../remote/StepUp");
const { default: LinkSheet, closeLink, openLink, setFormsLoader } = await import("./Sheet");
askPasskey(stepUp);

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  queryClient.clear();
  document.body.innerHTML = "";
  closeLink();
});
afterEach(async () => {
  // A step-up left asking would answer the next test's verb with its own never-settled ask.
  await act(async () => find("phone.step-up.cancel")?.click());
  await act(async () => root?.unmount());
  root = null;
  closeLink();
  posts.length = 0;
  tokens.length = 0;
  stale = 0;
  READS.link = linked;
  READS.flows = {};
  delete READS["agent/adapters"];
  keep("taji.agent", "");
  mock.restore();
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
/** `n` turns, for a press the page answers with nothing to wait for. */
const turns = (n: number) => {
  let seen = 0;
  return until(() => ++seen > n);
};
const mounted = () => until(() => find("link.sheet") !== null);
const typeInto = (input: HTMLElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });

async function mount() {
  const opener = document.body.appendChild(document.createElement("button"));
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () =>
    root!.render(
      createElement(QueryClientProvider, { client: queryClient }, createElement(LinkSheet, { link: linked as unknown as LinkNode, first: false }), createElement(StepUp)),
    ),
  );
  return opener;
}

test("a typed-key form on a phone is drawn by the page, posts once, and closes with focus back on the opener", async () => {
  const opener = await mount();
  opener.focus();
  await act(async () => openLink("alpaca-paper"));
  await mounted();
  if (find("link.sheet.brief.go")) {
    expect(document.body.textContent).toContain("Keys stay sealed in the vault on your device.");
    await act(async () => find("link.sheet.brief.go")!.click());
  }

  expect(find("link.sheet.key")).not.toBeNull();
  expect(document.body.textContent).not.toContain("Link in Taji's window");

  await typeInto(find("link.sheet.key")!, "PKTEST");
  await typeInto(find("link.sheet.secret")!, "shh");
  await act(async () => find("link.sheet.submit")!.click());
  await until(() => posts.some((one) => one.url === "/verb/link/venue/link"));
  expect(posts.filter((one) => one.url === "/verb/link/venue/link")).toHaveLength(1);
  expect(posts.filter((one) => /vault\/(unlock_device|enroll_device)/.test(one.url))).toEqual([]);

  await act(async () => find("link.sheet.close")!.click());
  await until(() => find("link.sheet") === null);
  expect(find("link.sheet")).toBeNull();
  expect(document.activeElement).toBe(opener);
});

test("a form the page draws lays the sheet's scrim over the page, so the page's targets beside the sheet take no tap", async () => {
  await mount();
  await act(async () => openLink("alpaca-paper"));
  await until(() => find("link.sheet.close") !== null);
  expect(document.querySelector(".sheet-scrim")).not.toBeNull();
  await act(async () => find("link.sheet.close")!.click());
  await until(() => find("link.sheet") === null);
});

const FOUND = (form: string) => find("link.sheet")?.getAttribute("data-form") === form;

test("a form whose sign-in returns to the device's browser, and the pairing form, say to finish there and post nothing", async () => {
  await mount();
  for (const [form, said] of [
    ["schwab", `${FORMS.find((one) => one.form === "schwab")!.title} signs you in through your device's browser. Open Taji there to link it.`],
    ["remote", "A phone is paired at your device, where Taji shows the code. Open Taji there to pair another."],
  ] as const) {
    await act(async () => openLink(form));
    await until(() => FOUND(form) && find("link.sheet")!.getAttribute("data-state") === "device");
    expect(FOUND(form)).toBe(true);
    expect(find("link.sheet")!.getAttribute("data-state")).toBe("device");
    expect(document.body.textContent).toContain("Finish on your device");
    expect(find("link.sheet.said")!.textContent).toBe(said);
    expect(find("link.sheet.key")).toBeNull();
    expect(find("link.sheet.submit")).toBeNull();
    await act(async () => closeLink());
    await until(() => find("link.sheet") === null);
  }
  expect(posts).toEqual([]);
});

test("Done on the note closes the sheet", async () => {
  const opener = await mount();
  opener.focus();
  await act(async () => openLink("schwab"));
  await until(() => document.querySelector('[data-eid="link.sheet"] .ls-go') !== null);
  await act(async () => document.querySelector<HTMLElement>('[data-eid="link.sheet"] .ls-go')!.click());
  await until(() => find("link.sheet") === null);
  expect(find("link.sheet")).toBeNull();
});

test("a locked vault with an enrolled device draws the backup password and unlocks by it alone", async () => {
  READS.link = { ...linked, vault: { ...linked.vault, state: "locked", device: { kind: "touchid", enrolled: true, bound: false } } };
  await mount();
  await act(async () => openLink("vault"));
  await until(() => find("link.sheet.password") !== null);
  expect(find("link.sheet.password")).not.toBeNull();
  expect(document.body.textContent).not.toContain("Touch ID");
  await typeInto(find("link.sheet.password")!, "ABCDE-FGHJK-LMNPQ-RSTUV");
  await act(async () => find("link.sheet.submit")!.click());
  await until(() => posts.some((one) => one.url === "/verb/link/vault/unlock"));
  expect(posts.map((one) => one.url)).toContain("/verb/link/vault/unlock");
  expect(posts.filter((one) => /unlock_device|enroll_device/.test(one.url))).toEqual([]);
});

const STEP = { kind: "do", fails: [], done: false, yours: false };
const flowing = (to: string) => {
  const keys = { ...STEP, id: "keys", title: "Generate your key pair", say: "Press Generate.", open: { to, label: "Open the site" } };
  const type = { ...STEP, id: "type", kind: "type", title: "Paste the key", say: "Paste it.", open: null };
  READS.flows = { "alpaca-paper": { title: "Alpaca", plugin: "alpaca", form: "alpaca-paper", prompt: null, steps: [keys, type], carried: [], done: false, at: { step: "keys", word: null, say: null, detail: null, until_utc: null }, after: null, after_open: null, can: null, hand: null } };
};
const opening = async () => {
  await mount();
  await act(async () => openLink("alpaca-paper"));
  await mounted();
  if (find("link.sheet.brief.go")) {
    expect(document.body.textContent).toContain("Keys stay sealed in the vault on your device.");
    await act(async () => find("link.sheet.brief.go")!.click());
  }
  await until(() => find("link.sheet.brief.go") === null);
};

test("an https step's Open opens in the phone's browser and posts no flow/open", async () => {
  const open = mock(() => null);
  Object.assign(window, { open });
  flowing("https://app.alpaca.markets/dashboard/overview");
  await opening();
  await act(async () => find("link.sheet.open")!.click());
  await until(() => open.mock.calls.length > 0);
  expect(open).toHaveBeenCalledWith("https://app.alpaca.markets/dashboard/overview", "_blank", "noopener");
  expect(posts.filter((one) => one.url === "/verb/flow/open")).toEqual([]);
});

test("a step's Open that is no https address posts flow/open", async () => {
  const open = mock(() => null);
  Object.assign(window, { open });
  flowing("app:messages");
  await opening();
  await act(async () => find("link.sheet.open")!.click());
  await until(() => posts.some((one) => one.url === "/verb/flow/open"));
  expect(open).not.toHaveBeenCalled();
  expect(posts.filter((one) => one.url === "/verb/flow/open")).toEqual([{ url: "/verb/flow/open", body: { flow: "alpaca-paper", step: "keys" } }]);
});

test("a press outside the pane leaves the form open", async () => {
  await mount();
  await act(async () => openLink("alpaca-paper"));
  await mounted();
  if (find("link.sheet.brief.go")) {
    expect(document.body.textContent).toContain("Keys stay sealed in the vault on your device.");
    await act(async () => find("link.sheet.brief.go")!.click());
  }
  await typeInto(find("link.sheet.key")!, "PKTEST");
  // Over a modal, the dialog's own backdrop is what an outside press lands on; the body holds it and the popup.
  const outside = document.body;
  await act(async () => {
    const press = { bubbles: true, cancelable: true, button: 0, pointerType: "mouse", isPrimary: true };
    for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) outside.dispatchEvent(type.startsWith("pointer") ? new PointerEvent(type, press) : new MouseEvent(type, press));
  });
  await turns(3);
  expect(find("link.sheet.key")).not.toBeNull();
  expect((find("link.sheet.key") as HTMLInputElement).value).toBe("PKTEST");
});

// Past five minutes of Face ID the kernel refuses a sheet verb 401 `passkey`, and `StepUp`'s native <dialog> opens over the
// sheet's Base UI modal. The webhook form's URL is no secret, so it is what a post leaves typed (`kept`).
const WEBHOOK = "https://hooks.example.net/taji";
const stepping = async () => {
  stale = 1;
  await mount();
  await act(async () => openLink("webhook"));
  await mounted();
  if (find("link.sheet.brief.go")) await act(async () => find("link.sheet.brief.go")!.click());
  await typeInto(find("link.sheet.url")!, WEBHOOK);
  await act(async () => find("link.sheet.submit")!.click());
  await until(() => document.querySelector("dialog") !== null);
  const dialog = document.querySelector<HTMLDialogElement>('dialog[data-eid="phone.step-up"]');
  expect(dialog).not.toBeNull();
  expect(dialog!.textContent).toContain("Confirm it's you");
  return dialog!;
};
const press = (el: HTMLElement) =>
  act(async () => {
    const init = { bubbles: true, cancelable: true, button: 0, pointerType: "mouse", isPrimary: true };
    for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) el.dispatchEvent(type.startsWith("pointer") ? new PointerEvent(type, init) : new MouseEvent(type, init));
  });

test("the step-up's buttons take presses over the open sheet: Cancel closes the dialog, the sheet and its typed URL stay", async () => {
  const dialog = await stepping();
  expect(dialog.open).toBe(true);
  expect(find("link.sheet")).not.toBeNull();
  expect((find("link.sheet.url") as HTMLInputElement).value).toBe(WEBHOOK);
  await press(find("phone.step-up.cancel")!);
  await until(() => document.querySelector("dialog") === null);
  expect(document.querySelector("dialog")).toBeNull();
  expect(find("link.sheet")).not.toBeNull();
  expect((find("link.sheet.url") as HTMLInputElement).value).toBe(WEBHOOK);
  expect(posts.filter((one) => one.url === "/verb/channels/link")).toHaveLength(1);
});

test("Escape in the step-up's dialog does not reach the sheet's modal", async () => {
  const dialog = await stepping();
  await act(async () => void dialog.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })));
  await turns(3);
  expect(find("link.sheet")).not.toBeNull();
  expect((find("link.sheet.url") as HTMLInputElement).value).toBe(WEBHOOK);
});

test("Unlock sends the verb again with the fresh token and the same body, the typed URL still in its field until then", async () => {
  const dialog = await stepping();
  expect((find("link.sheet.url") as HTMLInputElement).value).toBe(WEBHOOK);
  expect(dialog.open).toBe(true);
  await press(find("phone.step-up.go")!);
  await until(() => posts.filter((one) => one.url === "/verb/channels/link").length === 2 && document.querySelector("dialog") === null);
  const sent = posts.filter((one) => one.url === "/verb/channels/link");
  expect(sent).toHaveLength(2);
  expect(sent[1]!.body).toEqual(sent[0]!.body);
  expect(tokens.slice(-1)).toEqual(["fresh"]);
  expect(tokens[0]).not.toBe("fresh");
  expect(document.querySelector("dialog")).toBeNull();
});

test("a rejected forms import shows the error line and Try again retries", async () => {
  let calls = 0;
  setFormsLoader((real) => {
    calls++;
    return calls === 1 ? Promise.reject(new Error("offline")) : real();
  });
  try {
    await mount();
    await act(async () => openLink("alpaca-paper"));
    await until(() => document.body.textContent!.includes("Taji didn't answer. Try again."));
    expect(document.body.textContent).toContain("Taji didn't answer. Try again.");
    await act(async () => find("link.sheet.retry")!.click());
    await until(() => calls === 2 && !!(find("link.sheet.brief.go") ?? find("link.sheet.key")));
    expect(calls).toBe(2);
    expect(find("link.sheet.brief.go") ?? find("link.sheet.key")).not.toBeNull();
  } finally {
    setFormsLoader(null);
  }
});

test("after a second failed forms load, the sheet asks to reload and Reload calls location.reload", async () => {
  let calls = 0;
  let reloads = 0;
  const realReload = location.reload;
  Object.defineProperty(location, "reload", { configurable: true, value: () => void reloads++ });
  setFormsLoader(() => {
    calls++;
    return Promise.reject(new Error("offline"));
  });
  try {
    await mount();
    await act(async () => openLink("alpaca-paper"));
    await until(() => find("link.sheet.said")?.textContent === "Taji didn't answer. Try again.");
    expect(find("link.sheet.said")!.textContent).toBe("Taji didn't answer. Try again.");
    expect(find("link.sheet.retry")!.textContent).toBe("Try again");
    await act(async () => find("link.sheet.retry")!.click());
    await until(() => find("link.sheet.said")?.textContent === "Taji still didn't answer. Reload the page.");
    expect(calls).toBe(2);
    expect(find("link.sheet.said")!.textContent).toBe("Taji still didn't answer. Reload the page.");
    expect(find("link.sheet.retry")!.textContent).toBe("Reload");
    await act(async () => find("link.sheet.retry")!.click());
    expect(reloads).toBe(1);
    expect(calls).toBe(2);
  } finally {
    setFormsLoader(null);
    Object.defineProperty(location, "reload", { configurable: true, value: realReload });
  }
});

test("handing a flow to the agent on a phone yields the sheet and opens the floating chat", async () => {
  READS["agent/adapters"] = [{ id: "claude", name: "Claude Code", installed: true, last: true }];
  flowing("https://app.alpaca.markets/dashboard/overview");
  (READS.flows as Record<string, Record<string, unknown>>)["alpaca-paper"]!.prompt = "Link Alpaca paper";
  await opening();
  await act(async () => find("link.sheet.agent.ask")!.click());
  await until(() => posts.some((one) => one.url === "/verb/flow/hand") && find("link.sheet") === null && setting<unknown>("taji.agent", "") === "float");
  expect(posts.filter((one) => one.url === "/verb/flow/hand")).toEqual([{ url: "/verb/flow/hand", body: { flow: "alpaca-paper", agent: "claude" } }]);
  expect(find("link.sheet") === null).toBe(true);
  expect(setting<unknown>("taji.agent", "")).toBe("float");
});

test("Show chat on a handed flow on a phone yields the sheet and opens the floating chat", async () => {
  READS["agent/adapters"] = [{ id: "claude", name: "Claude Code", installed: true, last: true }];
  flowing("https://app.alpaca.markets/dashboard/overview");
  (READS.flows as Record<string, Record<string, unknown>>)["alpaca-paper"]!.hand = {
    session: "hand-s2",
    agent: "claude",
    name: "Claude Code",
    state: "needs_you",
    why: "Paste the key pair",
    last: null,
    flow: "alpaca-paper",
  };
  await opening();
  await act(async () => find("hand.chat")!.click());
  await until(() => find("link.sheet") === null && setting<unknown>("taji.agent", "") === "float");
  expect(find("link.sheet") === null).toBe(true);
  expect(setting<unknown>("taji.agent", "")).toBe("float");
});
