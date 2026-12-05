import { registerDom } from "@taji/kit/test/dom";
import { afterAll, afterEach, beforeEach, expect, test } from "bun:test";

registerDom("https://taji.tail-test.ts.net/app/");

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { holdToken, wireToken } = await import("@taji/plugin/state/wire");
const { default: StepUp, stepUp } = await import("./StepUp");

const REQUEST = { challenge: "c2", rpId: "taji.tail-test.ts.net", allowCredentials: [] };
const SIGNED = { token: "fresh", rp_id: REQUEST.rpId, user_id: "u1", accepted: ["cred1"], frames: "f".repeat(64) };

let posted: string[] = [];
let tokens: (string | null)[] = [];
let challenge: { status: number; body: unknown } = { status: 200, body: { id: "a1", publicKey: REQUEST } };
let postedAtGet = -1;
const realFetch = globalThis.fetch;
afterAll(() => {
  globalThis.fetch = realFetch;
});

beforeEach(() => {
  posted = [];
  tokens = [];
  challenge = { status: 200, body: { id: "a1", publicKey: REQUEST } };
  postedAtGet = -1;
  holdToken("held-token");
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    posted.push(path);
    tokens.push(new Headers(init?.headers).get("x-taji-token"));
    return path === "/verb/remote/challenge" ? Response.json(challenge.body, { status: challenge.status }) : Response.json(SIGNED);
  }) as typeof fetch;
  (globalThis as { PublicKeyCredential?: unknown }).PublicKeyCredential = { parseRequestOptionsFromJSON: (options: unknown) => options };
  const get = async () => {
    postedAtGet = posted.length;
    return { toJSON: () => ({ id: "cred1", type: "public-key", response: {} }) };
  };
  Object.defineProperty(navigator, "credentials", { configurable: true, value: { get } });
});

let root: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
});

/** StepUp mounted and asked; its answer (boxed: an async function would await it), once the held ceremony is begun. */
async function ask(): Promise<{ answer: Promise<boolean> }> {
  const box = document.body.appendChild(document.createElement("div"));
  root = createRoot(box);
  await act(async () => root!.render(createElement(StepUp)));
  let answer!: Promise<boolean>;
  await act(async () => {
    answer = stepUp();
  });
  await act(async () => {
    while (!posted.includes("/verb/remote/challenge")) await Bun.sleep(1);
  });
  return { answer };
}

const press = (eid: string) => act(async () => (document.querySelector(`[data-eid="${eid}"]`) as HTMLButtonElement).click());

test("Unlock reaches the browser's call with no request before it, holds the fresh token and answers true", async () => {
  const { answer } = await ask();
  const dialog = document.querySelector("dialog")!;
  expect(dialog.open).toBe(true);
  expect(dialog.querySelector("h1")?.textContent).toBe("Confirm it's you");
  expect(dialog.querySelector(".ph-line")?.textContent).toBe("Taji asks again for an order (when approvals are on), an approval, a link or the vault, five minutes after the last.");
  expect(document.querySelector('[data-eid="phone.step-up.go"]')?.textContent).toBe("Continue");
  await press("phone.step-up.go");
  expect(await answer).toBe(true);
  expect(postedAtGet).toBe(1);
  expect(posted).toEqual(["/verb/remote/challenge", "/app/token"]);
  expect(wireToken()).toBe("fresh");
  expect(document.querySelector("dialog")).toBeNull();
});

test("Cancel answers false and closes the dialog", async () => {
  const { answer } = await ask();
  await press("phone.step-up.cancel");
  expect(await answer).toBe(false);
  expect(postedAtGet).toBe(-1);
  expect(document.querySelector("dialog")).toBeNull();
});

test("the step-up's challenge carries the held token, naming its device", async () => {
  const { answer } = await ask();
  expect(tokens).toEqual(["held-token"]);
  await press("phone.step-up.cancel");
  await answer;
});

test("a challenge refused 401 token (a lapsed token) closes the dialog and answers false", async () => {
  challenge = { status: 401, body: { error: "token", reason: "x-taji-token is no paired device's" } };
  const { answer } = await ask();
  await press("phone.step-up.go");
  expect(await answer).toBe(false);
  expect(postedAtGet).toBe(-1);
  expect(document.querySelector("dialog")).toBeNull();
});
