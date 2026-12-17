import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { LinkNode } from "@taji/plugin";
import { enroll, generatePassword, prove, rekey, seal, unlock } from "../sheet/vault";
import { deviceName, deviceNote } from "./device";
import { VaultRows } from "./Vault";

let posted: { path: string; body: unknown }[] = [];
let answer: { status: number; body: unknown } = { status: 200, body: {} };
const real = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    posted.push({ path: String(input), body: JSON.parse(String(init?.body)) });
    return Response.json(answer.body, { status: answer.status });
  }) as typeof fetch;
});
afterAll(() => void (globalThis.fetch = real));
beforeEach(() => {
  posted = [];
  answer = { status: 200, body: {} };
});
const refused = (error: string) => (answer = { status: 409, body: { error, reason: error.replace(/_/g, " ") } });

test("the device's name is the kernel's probed kind; none, no name", () => {
  const link = (device?: { kind: "touchid" | "hello" | null; enrolled: boolean; bound: boolean }) => ({ vault: { state: "unsealed", device } }) as LinkNode;
  expect(deviceName(link({ kind: "touchid", enrolled: false, bound: false }))).toBe("Touch ID");
  expect(deviceName(link({ kind: "hello", enrolled: true, bound: false }))).toBe("Windows Hello");
  expect(deviceName(link({ kind: null, enrolled: true, bound: false }))).toBeNull();
  expect(deviceName(link())).toBeNull();
  expect(deviceName(undefined)).toBeNull();
});

test("on a phone the device that seals the vault is not there to ask: no name, no note", () => {
  const link = { vault: { state: "unlocked", ttl_hours: 12, device: { kind: "touchid", enrolled: true, bound: false } } } as LinkNode;
  const at = (hostname: string) => Object.assign(globalThis, { location: { hostname } });
  try {
    at("taji.example.ts.net");
    expect(deviceName(link)).toBeNull();
    expect(deviceNote(link)).toBeNull();
    at("localhost");
    expect(deviceName(link)).toBe("Touch ID");
  } finally {
    delete (globalThis as { location?: unknown }).location;
  }
});

test("an unbound device shows the tier note where offered; a bound one and no device do not", () => {
  const link = (device?: { kind: "touchid" | "hello" | null; enrolled: boolean; bound: boolean }) => ({ vault: { state: "unlocked", ttl_hours: 12, device } }) as LinkNode;
  const unbound = link({ kind: "touchid", enrolled: false, bound: false });
  const bound = link({ kind: "touchid", enrolled: false, bound: true });
  const none = link({ kind: null, enrolled: false, bound: false });
  const note = "On this build, Touch ID guards against someone else using this device or a copied disk, not against other software running as you.";
  expect(deviceNote(unbound)).toBe(note);
  expect(deviceNote(bound)).toBeNull();
  expect(deviceNote(none)).toBeNull();
  const acts = { enroll, prove, rekey, generate: generatePassword };
  expect(renderToStaticMarkup(createElement(VaultRows, { link: unbound, acts }))).toContain(note);
  expect(renderToStaticMarkup(createElement(VaultRows, { link: bound, acts }))).not.toContain(note);
});

test("a seal is one mint posting no password: the device asks first, and the password shown is the kernel's", async () => {
  answer = { status: 200, body: { password: "K7XPM-RQ4HT-W9Z2N-BC6FE" } };
  expect(await seal("Touch ID")).toEqual({ password: "K7XPM-RQ4HT-W9Z2N-BC6FE" });
  expect(posted).toEqual([{ path: "/verb/link/vault/mint", body: { device: true } }]);
  posted = [];
  await seal(null);
  expect(posted).toEqual([{ path: "/verb/link/vault/mint", body: { device: false } }]);
});

test("a seal's refusals in the user's words: a device that cannot ask goes bare, a vault sealed already is done", async () => {
  refused("cancelled");
  expect(await seal("Touch ID")).toEqual({ said: "Touch ID was cancelled. Taji seals the vault before any key; try again." });
  refused("device_unavailable");
  expect(await seal("Touch ID")).toEqual({ said: "Touch ID isn't available now.", bare: true });
  refused("vault_busy");
  expect(await seal("Touch ID")).toEqual({ said: "Taji is busy with the vault; try again." });
  refused("already_sealed");
  expect(await seal("Touch ID")).toBe("sealed");
  refused("vault");
  expect(await seal("Touch ID")).toEqual({ said: "Vault" });
});

test("an unlock by the device posts no body the kernel reads; a device that cannot open it now is the password field", async () => {
  expect(await unlock("Touch ID")).toBe("ok");
  expect(posted).toEqual([{ path: "/verb/link/vault/unlock_device", body: {} }]);
  refused("cancelled");
  expect(await unlock("Touch ID")).toBe("cancelled");
  refused("device_invalid");
  expect(await unlock("Touch ID")).toEqual({ backup: "Touch ID changed on this device. Unlock with your backup password, then turn it on again." });
  refused("device_unavailable");
  expect(await unlock("Windows Hello")).toEqual({ backup: "Windows Hello is unavailable. Unlock with your backup password." });
  refused("locked");
  expect(await unlock("Touch ID")).toEqual({ said: "Locked" });
});

test("an enrol writes the slot anew under the current backup password; cancelled is unsaid", async () => {
  expect(await enroll("OLD")).toBe("ok");
  expect(posted).toEqual([{ path: "/verb/link/vault/enroll_device", body: { password: "OLD" } }]);
  refused("cancelled");
  expect(await enroll("OLD")).toBe("cancelled");
  answer = { status: 409, body: { error: "wrong_password", reason: "wrong password" } };
  expect(await enroll("BAD")).toEqual({ wrong: "Wrong password" });
  refused("locked");
  expect(await enroll("OLD")).toEqual({ said: "Locked" });
});

test("a rekey posts the current password and the one shown; a wrong current one is the field's", async () => {
  expect(await rekey("OLD", "NEW")).toBe("ok");
  expect(posted).toEqual([{ path: "/verb/link/vault/rekey", body: { current: "OLD", password: "NEW" } }]);
  answer = { status: 409, body: { error: "wrong_password", reason: "wrong password" } };
  expect(await rekey("BAD", "NEW")).toEqual({ wrong: "Wrong password" });
  refused("locked");
  expect(await rekey("OLD", "NEW")).toEqual({ said: "Locked" });
});
