// Connections' "Open Taji at login": the key it keeps, and the windows that do not offer it.
import { afterEach, expect, mock, test } from "bun:test";
import { press, registerDom } from "@taji/kit/test/dom";

registerDom();
const kept: { key: string; value: unknown }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (String(url).endsWith("/verb/ui/settings/set")) {
    kept.push(JSON.parse(String(init!.body)));
    return Promise.resolve(Response.json({}));
  }
  return new Promise<Response>(() => {});
}) as unknown as typeof fetch;
mock.module("../agent/voiceSamples", () => ({ samples: () => [] }));

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { hold } = await import("@taji/plugin/state/settings");
const { default: OpenAtLogin } = await import("./OpenAtLogin");

const KEY = "taji.open_at_login";
const bridge = window as unknown as { taji?: { openAtLogin?: boolean } };
let unmount = async () => {};
afterEach(async () => {
  await unmount();
  await act(async () => hold(KEY, null));
  delete bridge.taji;
  kept.length = 0;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
async function shown() {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<OpenAtLogin />));
  unmount = async () => {
    await act(async () => root.unmount());
    host.remove();
    unmount = async () => {};
  };
}

test("off until kept; each press keeps the other", async () => {
  bridge.taji = { openAtLogin: true };
  await shown();
  expect(find("login")!.textContent).toContain("Starts Taji with no window");
  expect(find("login.switch")!.getAttribute("aria-checked")).toBe("false");
  await press(find("login.switch")!);
  expect(kept).toEqual([{ key: KEY, value: true }]);
  expect(find("login.switch")!.getAttribute("aria-checked")).toBe("true");
  await press(find("login.switch")!);
  expect(kept.at(-1)).toEqual({ key: KEY, value: false });
});

test("a browser tab, a phone and a checkout's window show nothing", async () => {
  await shown();
  expect(find("login.settings")).toBeNull();
  await unmount();
  bridge.taji = { openAtLogin: false };
  await shown();
  expect(find("login.settings")).toBeNull();
});
