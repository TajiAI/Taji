import { afterAll, beforeEach, expect, test } from "bun:test";
import { pluginUrl } from "@taji/plugin/host";
import { beginPair, beginUnlock, pair, STALE_MS, unlock } from "./passkey";

const RP = "taji.tail-test.ts.net";
const CREATION = { challenge: "c1", rp: { id: RP, name: "Taji" }, user: { id: "u1", name: "Taji on Mac", displayName: "Taji on Mac" }, pubKeyCredParams: [] };
const REQUEST = { challenge: "c2", rpId: RP, allowCredentials: [] };
const FRAMES = "a".repeat(64);
const SIGNED = { token: "phone-token", rp_id: RP, user_id: "u1", accepted: ["cred1", "cred0"], frames: FRAMES };

type Answer = { status: number; body: unknown } | "offline";
let answers: Record<string, Answer> = {};
let posted: { path: string; body: unknown }[] = [];
let tokens: (string | null)[] = [];
let sheet: { name: string } | null = null;
let signals: [string, unknown][] = [];
let standalone = false;
let asked: { publicKey: unknown; mediation?: unknown }[] = [];

const real = { fetch: globalThis.fetch, credential: (globalThis as { PublicKeyCredential?: unknown }).PublicKeyCredential };
afterAll(() => {
  globalThis.fetch = real.fetch;
  (globalThis as { PublicKeyCredential?: unknown }).PublicKeyCredential = real.credential;
});

function credentialSays(made: { publicKey: unknown; mediation?: unknown }) {
  asked.push(made);
  if (sheet) return Promise.reject(new DOMException("", sheet.name));
  return Promise.resolve({ toJSON: () => ({ id: "cred1", rawId: "cred1", type: "public-key", response: {} }) });
}

beforeEach(() => {
  answers = {
    "/verb/remote/pair/options": { status: 200, body: { id: "p1", publicKey: CREATION } },
    "/verb/remote/pair": { status: 200, body: SIGNED },
    "/verb/remote/challenge": { status: 200, body: { id: "a1", publicKey: REQUEST } },
    "/app/token": { status: 200, body: SIGNED },
  };
  posted = [];
  tokens = [];
  sheet = null;
  signals = [];
  asked = [];
  standalone = false;
  (globalThis as { matchMedia?: unknown }).matchMedia = (query: string) => ({ matches: standalone && query === "(display-mode: standalone)" });
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    posted.push({ path, body: JSON.parse(String(init?.body)) });
    tokens.push(new Headers(init?.headers).get("x-taji-token"));
    const answer = answers[path]!;
    if (answer === "offline") throw new TypeError("Load failed");
    return Response.json(answer.body, { status: answer.status });
  }) as typeof fetch;
  (globalThis as { PublicKeyCredential?: unknown }).PublicKeyCredential = {
    parseCreationOptionsFromJSON: (options: unknown) => ({ parsed: options }),
    parseRequestOptionsFromJSON: (options: unknown) => ({ parsed: options }),
    signalUnknownCredential: async (options: unknown) => void signals.push(["unknown", options]),
    signalAllAcceptedCredentials: async (options: unknown) => void signals.push(["accepted", options]),
  };
  Object.defineProperty(navigator, "credentials", { configurable: true, value: { create: credentialSays, get: credentialSays } });
});

const refusal = (error: string, status: number) => ({ status, body: { error, reason: error } });

test("pair: the code's options, a passkey made from them with no mediation, its JSON posted, the token back", async () => {
  expect(await pair("hjkmnpqr", "iPhone")).toEqual({ token: "phone-token" });
  expect(posted).toEqual([
    { path: "/verb/remote/pair/options", body: { code: "hjkmnpqr", name: "iPhone" } },
    { path: "/verb/remote/pair", body: { code: "hjkmnpqr", id: "p1", credential: { id: "cred1", rawId: "cred1", type: "public-key", response: {} } } },
  ]);
  expect(asked).toEqual([{ publicKey: { parsed: CREATION } }]);
  expect(signals).toEqual([["accepted", { rpId: RP, userId: "u1", allAcceptedCredentialIds: ["cred1", "cred0"] }]]);
});

test("unlock: a challenge, a discoverable sign-in with no mediation, /app/token, the token back", async () => {
  expect(await unlock()).toEqual({ token: "phone-token" });
  expect(posted.map(({ path, body }) => [path, body])).toEqual([
    ["/verb/remote/challenge", {}],
    ["/app/token", { id: "a1", credential: { id: "cred1", rawId: "cred1", type: "public-key", response: {} }, app: false }],
  ]);
  expect(asked).toEqual([{ publicKey: { parsed: REQUEST } }]);
  expect(signals).toEqual([["accepted", { rpId: RP, userId: "u1", allAcceptedCredentialIds: ["cred1", "cred0"] }]]);
  expect(tokens).toEqual([null, null]);
});

test("pair and unlock each hold the frame key their answer carries", async () => {
  await pair("hjkmnpqr", "iPhone");
  expect(pluginUrl("/plugin/outsider/frame")).toBe(`/plugin/outsider/frame?key=${FRAMES}`);
  const next = "b".repeat(64);
  answers["/app/token"] = { status: 200, body: { ...SIGNED, frames: next } };
  await unlock();
  expect(pluginUrl("/plugin/outsider/frame")).toBe(`/plugin/outsider/frame?key=${next}`);
});

test("unlock: the token's body says whether the page runs as a Home Screen app", async () => {
  standalone = true;
  await unlock();
  expect(posted.find(({ path }) => path === "/app/token")!.body).toMatchObject({ app: true });
});

test("unlock as a step-up: the challenge carries the held token, also when the held ceremony is spent", async () => {
  expect(await unlock(null, "held-token")).toEqual({ token: "phone-token" });
  expect(tokens).toEqual(["held-token", null]);
});

test("a dismissed or timed-out sheet is cancelled, and nothing is posted after it", async () => {
  sheet = { name: "NotAllowedError" };
  expect(await pair("hjkmnpqr", "iPhone")).toEqual({ refused: "cancelled" });
  expect(await unlock()).toEqual({ refused: "cancelled" });
  expect(posted.map(({ path }) => path)).toEqual(["/verb/remote/pair/options", "/verb/remote/challenge"]);
  expect(signals).toEqual([]);
});

test("a passkey this phone already holds here is paired", async () => {
  sheet = { name: "InvalidStateError" };
  expect(await pair("hjkmnpqr", "iPhone")).toEqual({ refused: "paired" });
});

test("the code's refusals are the kernel's words, before any sheet", async () => {
  for (const [error, status] of [["code", 401], ["lapsed", 410], ["no_code", 404]] as const) {
    answers["/verb/remote/pair/options"] = refusal(error, status);
    expect(await pair("hjkmnpqx", "iPhone")).toEqual({ refused: error });
  }
  expect(asked).toEqual([]);
});

test("a refused passkey after a made one is signalled unknown at the options' rpId, not the page's host", async () => {
  answers["/verb/remote/pair"] = refusal("passkey", 401);
  expect(await pair("hjkmnpqr", "iPhone")).toEqual({ refused: "passkey" });
  expect(signals).toEqual([["unknown", { rpId: RP, credentialId: "cred1" }]]);
});

test("a passkey no device holds is unknown, signalled at the request options' rpId", async () => {
  answers["/app/token"] = refusal("unknown", 404);
  expect(await unlock()).toEqual({ refused: "unknown" });
  expect(signals).toEqual([["unknown", { rpId: RP, credentialId: "cred1" }]]);
  answers["/app/token"] = refusal("passkey", 401);
  signals = [];
  expect(await unlock()).toEqual({ refused: "passkey" });
  expect(signals).toEqual([]);
});

test("no answer is offline at any step, and signals nothing", async () => {
  for (const path of ["/verb/remote/pair/options", "/verb/remote/pair"]) {
    answers["/verb/remote/pair/options"] = { status: 200, body: { id: "p1", publicKey: CREATION } };
    answers[path] = "offline";
    expect(await pair("hjkmnpqr", "iPhone")).toEqual({ refused: "offline" });
  }
  for (const path of ["/verb/remote/challenge", "/app/token"]) {
    answers["/verb/remote/challenge"] = { status: 200, body: { id: "a1", publicKey: REQUEST } };
    answers[path] = "offline";
    expect(await unlock()).toEqual({ refused: "offline" });
  }
  // A gateway's answer with no kernel word is no answer either.
  answers["/app/token"] = { status: 502, body: null };
  expect(await unlock()).toEqual({ refused: "offline" });
  expect(signals).toEqual([]);
});

test("a browser without the Signal API pairs and unlocks; a Signal call that fails only warns", async () => {
  const credential = PublicKeyCredential as unknown as Record<string, unknown>;
  delete credential.signalUnknownCredential;
  delete credential.signalAllAcceptedCredentials;
  expect(await pair("hjkmnpqr", "iPhone")).toEqual({ token: "phone-token" });
  answers["/app/token"] = refusal("unknown", 404);
  expect(await unlock()).toEqual({ refused: "unknown" });

  const warned: unknown[] = [];
  const warn = console.warn;
  console.warn = (...said: unknown[]) => void warned.push(said);
  credential.signalAllAcceptedCredentials = () => Promise.reject(new DOMException("", "SecurityError"));
  try {
    expect(await pair("hjkmnpqr", "iPhone")).toEqual({ token: "phone-token" });
    await Promise.resolve();
    expect(warned).toHaveLength(1);
  } finally {
    console.warn = warn;
  }
});

/** What was posted when the browser's own call began: a held ceremony posts nothing before it. */
let postedAtSheet = -1;
function watchSheet() {
  const was = navigator.credentials;
  const spy = (made: { publicKey: unknown }) => {
    postedAtSheet = posted.length;
    return credentialSays(made);
  };
  Object.defineProperty(navigator, "credentials", { configurable: true, value: { create: spy, get: spy } });
  return () => Object.defineProperty(navigator, "credentials", { configurable: true, value: was });
}

test("a held ceremony reaches the browser's call with no request before it, and is spent by it", async () => {
  const restore = watchSheet();
  try {
    const held = await beginUnlock();
    const heldPair = await beginPair("hjkmnpqr", "iPhone");
    posted = [];
    expect(await unlock(held)).toEqual({ token: "phone-token" });
    expect(postedAtSheet).toBe(0);
    expect(posted.map(({ path }) => path)).toEqual(["/app/token"]);
    posted = [];
    expect(await pair("hjkmnpqr", "iPhone", heldPair)).toEqual({ token: "phone-token" });
    expect(postedAtSheet).toBe(0);
    expect(posted.map(({ path }) => path)).toEqual(["/verb/remote/pair"]);
    expect(held.spent && heldPair.spent).toBe(true);
  } finally {
    restore();
  }
});

test("a stale, spent, refused or differently-begun ceremony is begun again", async () => {
  const restore = watchSheet();
  try {
    const first = await beginUnlock();
    first.at -= STALE_MS + 1;
    posted = [];
    await unlock(first);
    expect(posted.map(({ path }) => path)).toEqual(["/verb/remote/challenge", "/app/token"]);
    expect(postedAtSheet).toBe(1);

    const spent = await beginUnlock();
    await unlock(spent);
    posted = [];
    await unlock(spent);
    expect(posted.map(({ path }) => path)).toEqual(["/verb/remote/challenge", "/app/token"]);

    const other = await beginPair("hjkmnpqr", "iPhone");
    for (const [code, name] of [["hjkmnpqx", "iPhone"], ["hjkmnpqr", "Phone"]]) {
      posted = [];
      await pair(code!, name!, other);
      expect(posted[0]).toEqual({ path: "/verb/remote/pair/options", body: { code, name } });
    }

    answers["/verb/remote/pair/options"] = refusal("code", 401);
    const refused = await beginPair("hjkmnpqx", "iPhone");
    expect(refused.ceremony).toEqual({ refused: "code" });
    answers["/verb/remote/pair/options"] = { status: 200, body: { id: "p1", publicKey: CREATION } };
    posted = [];
    expect(await pair("hjkmnpqx", "iPhone", refused)).toEqual({ token: "phone-token" });
    expect(posted[0]!.path).toBe("/verb/remote/pair/options");
  } finally {
    restore();
  }
});
