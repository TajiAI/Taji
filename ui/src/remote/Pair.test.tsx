import { registerDom } from "@taji/kit/test/dom";
import { afterEach, expect, test } from "bun:test";

registerDom("https://taji.tail-test.ts.net/app/");
globalThis.fetch = (async () => Response.json({ error: "code" }, { status: 401 })) as unknown as typeof fetch;
(globalThis as { PublicKeyCredential?: unknown }).PublicKeyCredential = { parseCreationOptionsFromJSON: (options: unknown) => options };

const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { default: Pair } = await import("./Pair");
const { default: Unlock } = await import("./Unlock");

let root: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
});

test("Pair states that it saves a passkey and keeps keys on the user's device", async () => {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement(Pair, { code: "hjkmnpqr", entered: () => {} })));
  expect(document.querySelector(".ph-line")?.textContent).toBe("Saves a passkey. Your keys stay on your device.");
});

// A paired phone on the host's bare address opens on Unlock, which keeps a way to pair.
test("Unlock offers Pair a new phone, but not to a phone Pair found already paired", async () => {
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement(Unlock, { entered: () => {} })));
  expect(document.querySelector('[data-eid="phone.unlock.pair"]')?.getAttribute("href")).toBe("/app/pair");
  await act(async () => root!.render(createElement(Unlock, { entered: () => {}, first: "paired", key: "paired" })));
  expect(document.querySelector('[data-eid="phone.unlock.pair"]')).toBeNull();
});
