// Each surface that seals, unlocks or rekeys the vault, the sheet's forms and the welcome, clicked through in a DOM over a fake
// kernel: the password is shown first and nothing is posted under it until "I saved it". The page's rows only open the sheet.
import { registerDom, until } from "@taji/kit/test/dom";
import { afterEach, beforeAll, beforeEach, expect, test } from "bun:test";
import type { LinkNode } from "@taji/plugin";
import served from "../../../engine/crates/taji/tests/fixtures/wire/link-forms.json";

registerDom("http://localhost/app/");
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { mock } = await import("bun:test");
// The welcome's art draws on a canvas 2D context, which no test DOM has.
mock.module("../art/exchange", () => ({ mountExchange: () => ({ dispose() {} }) }));
const { COPY_FAILED, VaultRows } = await import("./Vault");
const { enroll, generatePassword, prove, rekey } = await import("../sheet/vault");
const { default: Link } = await import("../sheet/Link");
const { default: Welcome } = await import("../sheet/Welcome");
const acts = { enroll, prove, rekey, generate: generatePassword };

/** The fake kernel: every verb posted, each answered by `answers[path]` (200 `{}` when absent); a read answers only from `reads[path]`. */
let posted: { path: string; body: Record<string, unknown> }[] = [];
let answers: Record<string, { status: number; body: unknown }> = {};
let reads: Record<string, unknown> = {};
beforeAll(() => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (path in reads) return Response.json(reads[path]);
    if (!path.startsWith("/verb/")) return new Promise<Response>(() => {});
    posted.push({ path: path.slice("/verb/".length), body: JSON.parse(String(init?.body ?? "{}")) });
    const answer = answers[path.slice("/verb/".length)] ?? { status: 200, body: {} };
    return Response.json(answer.body, { status: answer.status });
  }) as typeof fetch;
});
const count = (path: string) => posted.filter((one) => one.path === path).length;

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(() => {
  posted = [];
  answers = {};
  reads = {};
  queryClient.clear();
  document.body.innerHTML = "";
});
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

async function mount(element: React.ReactElement) {
  const host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
  await act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, element)));
}
const find = <T extends Element = HTMLElement>(eid: string) => document.querySelector<T>(`[data-eid="${eid}"]`);
const press = async (eid: string) => {
  const el = find(eid);
  if (!el) throw new Error(`no ${eid} in ${document.body.innerHTML}`);
  await act(async () => (el as HTMLElement).click());
};
const type = async (eid: string, text: string) => {
  const input = find<HTMLInputElement>(eid)!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
};
const enter = async (eid: string) => {
  const input = find(eid)!;
  await act(async () => void input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
};

const unlocked = (more: Partial<NonNullable<LinkNode["vault"]>> = {}) =>
  ({ accounts: [], venues: {}, vault: { state: "unlocked", locks_at: null, ttl_hours: 12, device: { kind: "touchid", enrolled: true, bound: false }, ...more } }) as unknown as LinkNode;

const GROUPS = /^[A-HJ-NP-Z2-9]{5}(-[A-HJ-NP-Z2-9]{5}){3}$/;
const bodies = (path: string) => posted.filter((one) => one.path === path).map((one) => one.body);
const text = (eid: string) => find(eid)?.textContent ?? null;

/** The rows' New backup password up to its shown password, `OLD` typed as the current one. */
async function newPassword(): Promise<string> {
  await press("link.sheet.rekey");
  await type("link.sheet.current", "OLD");
  await enter("link.sheet.current");
  const shown = text("link.sheet.rekey.shown.password")!;
  expect(shown).toMatch(GROUPS);
  return shown;
}

test("the vault rows: a new backup password is shown and posts no rekey until I saved it", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  const shown = await newPassword();
  expect(count("link/vault/rekey")).toBe(0);
  await press("link.sheet.rekey.shown.saved");
  expect(bodies("link/vault/rekey")).toEqual([{ current: "OLD", password: shown }]);
  expect(find("link.sheet.rekey.shown")).toBeNull();
});

test("the vault rows: Copy says Copied only when the clipboard took it, else that it could not", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  await newPassword();
  const clipboard = { writeText: (): Promise<void> => Promise.reject(new Error("denied")) };
  Object.defineProperty(navigator, "clipboard", { value: clipboard, configurable: true });
  await press("link.sheet.rekey.shown.copy");
  expect(text("link.sheet.rekey.shown.copy")).toBe("Copy");
  expect(text("link.sheet.rekey.shown.said")).toBe(COPY_FAILED);
  clipboard.writeText = () => Promise.resolve();
  await press("link.sheet.rekey.shown.copy");
  expect(text("link.sheet.rekey.shown.copy")).toBe("Copied");
  expect(text("link.sheet.rekey.shown.said")).toBe("");
});

test("the vault rows: a refused rekey keeps the password shown with why, and I saved it posts it again", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  const shown = await newPassword();
  answers["link/vault/rekey"] = { status: 409, body: { error: "locked", reason: "locked" } };
  await press("link.sheet.rekey.shown.saved");
  expect(text("link.sheet.rekey.shown.password")).toBe(shown);
  expect(text("link.sheet.rekey.shown.said")).toBe("Locked");
  delete answers["link/vault/rekey"];
  await press("link.sheet.rekey.shown.saved");
  expect(bodies("link/vault/rekey")).toEqual([
    { current: "OLD", password: shown },
    { current: "OLD", password: shown },
  ]);
  expect(find("link.sheet.rekey.shown")).toBeNull();
});

test("the vault page's rows: the device and a new backup password open the sheet, take no password and post nothing", async () => {
  let doors = 0;
  await mount(createElement(VaultRows, { link: unlocked(), acts: { door: () => void doors++ } }));
  await press("link.sheet.device");
  await press("link.sheet.rekey");
  expect(doors).toBe(2);
  expect(find("link.sheet.current")).toBeNull();
  expect(posted).toEqual([]);
});

/** The link node every read answers: the sheet and the welcome read it, not a prop. */
const known = (link: LinkNode) => queryClient.setQueryData(["read", "link"], link);
/** The sheet's vault form over `link`; its close is the view's, so a close and a reopening are an unmount and a mount. */
const sheetOf = (form: string, link: LinkNode) => {
  known(link);
  return createElement(Link, { asked: { form, again: false } });
};
const sheet = (link: LinkNode) => sheetOf("vault", link);
const close = () => act(async () => root!.unmount());
const rerender = (element: React.ReactElement) => act(async () => root!.render(createElement(QueryClientProvider, { client: queryClient }, element)));

test("the link sheet: a lock while a new password is shown posts no rekey, and the locked vault drops it", async () => {
  await mount(sheet(unlocked()));
  await newPassword();
  await rerender(sheet(unlocked({ state: "locked" })));
  expect(find("link.sheet.rekey.shown")).toBeNull();
  expect(count("link/vault/rekey")).toBe(0);
});

const unsealed = { accounts: [], venues: {}, vault: { state: "unsealed", locks_at: null, ttl_hours: 12, device: { kind: "touchid", enrolled: false, bound: false } } } as unknown as LinkNode;
const submit = async (eid: string) => {
  const form = find(eid)!.closest("form")!;
  await act(async () => void form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
};

test("the link sheet: the seal shows the password, Enter and the close post no mint, I saved it posts one", async () => {
  await mount(sheet(unsealed));
  await press("link.sheet.submit");
  const shown = text("link.sheet.saved.password")!;
  expect(shown).toMatch(GROUPS);
  await submit("link.sheet.saved");
  expect(text("link.sheet.saved.password")).toBe(shown);
  expect(count("link/vault/mint")).toBe(0);
  await press("link.sheet.saved.saved");
  expect(bodies("link/vault/mint")).toEqual([{ password: shown, device: true }]);
});

test("the link sheet: closed while the password is shown, nothing is sealed and the next opening starts over", async () => {
  await mount(sheet(unsealed));
  await press("link.sheet.submit");
  await close();
  await mount(sheet(unsealed));
  expect(find("link.sheet.saved")).toBeNull();
  expect(count("link/vault/mint")).toBe(0);
});

test("the link sheet: an unavailable device keeps the password shown, and Use a backup password only seals under it", async () => {
  await mount(sheet(unsealed));
  await press("link.sheet.submit");
  const shown = text("link.sheet.saved.password")!;
  answers["link/vault/mint"] = { status: 409, body: { error: "device_unavailable", reason: "device unavailable" } };
  await press("link.sheet.saved.saved");
  expect(text("link.sheet.saved.password")).toBe(shown);
  expect(text("link.sheet.saved.said")).toBe("Touch ID is unavailable. Use a backup password only, and turn Touch ID on later in Connections.");
  delete answers["link/vault/mint"];
  await press("link.sheet.saved.bare");
  expect(bodies("link/vault/mint")).toEqual([{ password: shown, device: true }, { password: shown }]);
});

const locked = { ...unsealed, vault: { ...unsealed.vault!, state: "locked" } } as LinkNode;

test("the link sheet: a vault sealed elsewhere drops the shown password for the unlock's field, or the open vault's rows", async () => {
  for (const [now, then] of [
    [locked, "link.sheet.password"],
    [unlocked(), "link.sheet.vault-rows"],
  ] as const) {
    await mount(sheet(unsealed));
    await press("link.sheet.submit");
    expect(find("link.sheet.saved")).not.toBeNull();
    await rerender(sheet(now));
    expect(find("link.sheet.saved")).toBeNull();
    expect(find(then)).not.toBeNull();
    await close();
  }
  root = null;
  expect(count("link/vault/mint")).toBe(0);
});

const first = (link: LinkNode) => {
  known(link);
  return createElement(Welcome);
};

test("the welcome only unlocks: a vault that reads unsealed or unlocked leaves for the board, and it never offers a seal", async () => {
  for (const now of [unsealed, unlocked()]) {
    await mount(first(locked));
    expect(find("first.unlock")).not.toBeNull();
    expect(find("first")!.getAttribute("data-stage")).toBe("welcome");
    await rerender(first(now));
    expect(find("first")!.getAttribute("data-stage")).toBe("board");
    await close();
  }
  await mount(first(unsealed));
  expect(find("first.seal")).toBeNull();
  expect(count("link/vault/mint")).toBe(0);
});

test("a provider's form on an unsealed vault: its brief, the seal with no key field, the password shown and nothing posted, I saved it posts one mint, then the key", async () => {
  known(unsealed);
  queryClient.setQueryData(["read", "link/forms"], served);
  queryClient.setQueryData(["read", "flows"], {
    "alpaca-paper": { title: "Alpaca", plugin: "alpaca", form: "alpaca-paper", prompt: null, steps: [{ id: "type", kind: "type", title: "Paste the API key", say: "", open: null, fails: [], done: false, yours: false }], carried: [], done: false, at: null, after: null, after_open: null, can: null, hand: null },
  });
  await mount(createElement(Link, { asked: { form: "alpaca-paper", again: false } }));
  expect(find("link.sheet.brief")).not.toBeNull();
  await press("link.sheet.brief.go");
  expect(find("link.sheet.key")).toBeNull();
  await press("link.sheet.submit");
  const shown = text("link.sheet.saved.password")!;
  expect(shown).toMatch(GROUPS);
  expect(count("link/vault/mint")).toBe(0);
  expect(find("link.sheet.key")).toBeNull();
  // `invalidate("link")` rereads `link/forms` too, which lands before the seal step lets go.
  reads["/read/link"] = unlocked();
  reads["/read/link/forms"] = served;
  await press("link.sheet.saved.saved");
  await until(() => find("link.sheet.saved") === null && find("link.sheet.key") !== null);
  expect(bodies("link/vault/mint")).toEqual([{ password: shown, device: true }]);
  expect(find("link.sheet.saved")).toBeNull();
  expect(find("link.sheet.key")).not.toBeNull();
  expect(find("link.sheet.secret")).not.toBeNull();
  expect(count("link/vault/mint")).toBe(1);
});

test("the vault rows: a wrong current password keeps the shown one and marks the field; the right one then rekeys to it", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  const shown = await newPassword();
  answers["link/vault/rekey"] = { status: 409, body: { error: "wrong_password", reason: "wrong password" } };
  await press("link.sheet.rekey.shown.saved");
  expect(text("link.sheet.rekey.shown.password")).toBe(shown);
  expect(text("link.sheet.current.error")).toBe("Wrong password");
  expect(find<HTMLInputElement>("link.sheet.current")!.value).toBe("");
  delete answers["link/vault/rekey"];
  await type("link.sheet.current", "RIGHT");
  await press("link.sheet.rekey.shown.saved");
  expect(bodies("link/vault/rekey")).toEqual([
    { current: "OLD", password: shown },
    { current: "RIGHT", password: shown },
  ]);
  expect(find("link.sheet.rekey.shown")).toBeNull();
});

test("the vault rows: a wrong current password is proven first: the field marked, no new password shown, nothing rekeyed", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  await press("link.sheet.rekey");
  await type("link.sheet.current", "BAD");
  answers["link/vault/prove"] = { status: 409, body: { error: "wrong_password", reason: "wrong password" } };
  await enter("link.sheet.current");
  expect(bodies("link/vault/prove")).toEqual([{ password: "BAD" }]);
  expect(count("link/vault/rekey")).toBe(0);
  expect(find("link.sheet.rekey.shown")).toBeNull();
  expect(text("link.sheet.current.error")).toBe("Wrong password");
  answers["link/vault/prove"] = { status: 409, body: { error: "locked", reason: "locked" } };
  await type("link.sheet.current", "OLD");
  await enter("link.sheet.current");
  expect(find("link.sheet.rekey.shown")).toBeNull();
  expect(find("link.sheet.current")).toBeNull();
  expect(text("link.sheet.backup.said")).toBe("Locked");
});

test("the vault rows: an enrol's refusal closes the field and is said on the device row; only a wrong password marks the field", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  await press("link.sheet.device");
  await type("link.sheet.current", "OLD");
  answers["link/vault/enroll_device"] = { status: 409, body: { error: "device_unavailable", reason: "device unavailable" } };
  await enter("link.sheet.current");
  expect(find("link.sheet.current")).toBeNull();
  expect(text("link.sheet.device.said")).toBe("Device unavailable");
  await press("link.sheet.device");
  await type("link.sheet.current", "BAD");
  answers["link/vault/enroll_device"] = { status: 409, body: { error: "wrong_password", reason: "wrong password" } };
  await enter("link.sheet.current");
  expect(text("link.sheet.current.error")).toBe("Wrong password");
  expect(find("link.sheet.device.said")!.getAttribute("role")).toBe("status");
  expect(find("link.sheet.device.said")!.hasAttribute("aria-live")).toBe(false);
  expect(find("link.sheet.current.error")!.getAttribute("role")).toBe("status");
  expect(find("link.sheet.current.error")!.hasAttribute("aria-live")).toBe(false);
  expect(text("link.sheet.device.said")).toBe("");
});

test("vault and welcome password fields have name, required, noValidate on forms, and aria-describedby pointing to refusal id while refused", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  await press("link.sheet.rekey");
  const current = find<HTMLInputElement>("link.sheet.current")!;
  expect(current.name).toBe("password");
  expect(current.required).toBe(true);
  expect(current.getAttribute("aria-describedby")).toBeNull();
  await enter("link.sheet.current");
  const currentErr = find("link.sheet.current.error")!;
  const currentErrId = currentErr.parentElement?.id || currentErr.id;
  expect(currentErrId).toBeTruthy();
  expect(current.getAttribute("aria-describedby")?.split(" ")).toContain(currentErrId);
  await close();

  await mount(first(locked));
  const firstPw = find<HTMLInputElement>("first.password")!;
  expect(firstPw.name).toBe("password");
  expect(firstPw.required).toBe(true);
  expect(firstPw.closest("form")!.noValidate).toBe(true);
  await close();

  await mount(sheet({ ...locked, vault: { ...locked.vault!, device: { kind: null, enrolled: false, bound: false } } } as LinkNode));
  const sheetPw = find<HTMLInputElement>("link.sheet.password")!;
  expect(sheetPw.name).toBe("password");
  expect(sheetPw.required).toBe(true);
  expect(sheetPw.closest("form")!.noValidate).toBe(true);
  expect(sheetPw.getAttribute("aria-describedby")).toBeNull();
  await press("link.sheet.submit");
  const sheetErr = find("link.sheet.error")!;
  const sheetErrId = sheetErr.parentElement?.id || sheetErr.id;
  expect(sheetErrId).toBeTruthy();
  expect(sheetPw.getAttribute("aria-describedby")?.split(" ")).toContain(sheetErrId);
});

test("the vault rows: repeating the same refusal replaces the child span inside the same role=status node", async () => {
  await mount(createElement(VaultRows, { link: unlocked(), acts }));
  await press("link.sheet.device");
  const region = find("link.sheet.current.error")!;
  expect(region.getAttribute("role")).toBe("status");
  expect(region.childNodes.length).toBe(0);
  await enter("link.sheet.current");
  expect(text("link.sheet.current.error")).toBe("Type your backup password");
  const firstChild = region.firstChild;
  expect(firstChild).not.toBeNull();
  await enter("link.sheet.current");
  expect(find("link.sheet.current.error")).toBe(region);
  expect(text("link.sheet.current.error")).toBe("Type your backup password");
  expect(region.firstChild === firstChild).toBe(false);
});
