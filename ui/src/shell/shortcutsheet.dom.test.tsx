// The shortcuts sheet's editing in a DOM: a recording on "Ask the agent" saved, refused, clashing, cancelled and
// restored, Reset all, and no key reaching the window while it records. The kernel answers every post.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");
globalThis.fetch = (async () => new Response("{}", { status: 200, headers: { "content-type": "application/json" } })) as unknown as typeof fetch;
const { act, createElement } = await import("react");
const { createRoot } = await import("react-dom/client");
const { setting } = await import("@taji/plugin");
const { hold } = await import("@taji/plugin/window");
const { keyText, mac } = await import("@taji/kit/shell/keymap");
const { default: ShortcutSheet, toggleShortcuts } = await import("./ShortcutSheet");

const KEYS = "taji.keys";
const at = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const cmd = { metaKey: mac(), ctrlKey: !mac() };
/** A keydown on what has focus, as the keyboard sends it. */
const press = (key: string, code: string, mods: KeyboardEventInit = {}) =>
  act(async () => void (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key, code, bubbles: true, cancelable: true, ...mods })));
const click = (eid: string) =>
  act(async () => {
    at(eid)!.focus();
    at(eid)!.click();
  });
const prompt = () => at("shortcuts.key.prompt")!;

let root: ReturnType<typeof createRoot> | null = null;
beforeEach(async () => {
  await act(async () => hold(KEYS, null));
  root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root!.render(createElement(ShortcutSheet)));
  await act(async () => toggleShortcuts());
});
afterEach(async () => {
  await act(async () => toggleShortcuts());
  await act(async () => root?.unmount());
  document.body.innerHTML = "";
});

test("⌘⇧J recorded on Ask the agent is kept, and the row says so", async () => {
  await click("shortcuts.key.prompt");
  expect(prompt().textContent).toBe("Press keys…");
  await press("Shift", "ShiftLeft", { shiftKey: true });
  expect(prompt().textContent).toBe("Press keys…");
  await press("J", "KeyJ", { ...cmd, shiftKey: true });
  expect(setting<unknown>(KEYS, null)).toEqual({ prompt: "⌘ ⇧ J" });
  expect(prompt().textContent).not.toContain("Press keys");
  expect(document.activeElement).toBe(prompt());
  expect(at("shortcuts.key.prompt.reset")).not.toBeNull();
  expect(document.querySelector('[aria-live="polite"]')!.textContent).toBe("Saved");
});

test("⌘B names the sidebar's key, and Reassign takes it, leaving the sidebar none", async () => {
  await click("shortcuts.key.prompt");
  await press("b", "KeyB", cmd);
  expect(at("shortcuts.key.prompt.clash")!.textContent).toContain(`${keyText("⌘ B")} is Show or hide the sidebar`);
  expect(document.activeElement).toBe(at("shortcuts.reassign"));
  expect(setting<unknown>(KEYS, null)).toBeNull();
  await click("shortcuts.reassign");
  expect(setting<unknown>(KEYS, null)).toEqual({ prompt: "⌘ B", bar: null });
  expect(at("shortcuts.key.bar")!.textContent).toBe("None");
});

test("a refused chord shows its reason, keeps nothing and records on", async () => {
  await click("shortcuts.key.prompt");
  await press("q", "KeyQ", cmd);
  expect(at("shortcuts.key.prompt.note")!.textContent).toBe(`${keyText("⌘ Q")} is the system's`);
  expect(setting<unknown>(KEYS, null)).toBeNull();
  expect(prompt().textContent).toBe("Press keys…");
});

test("Esc cancels the recording", async () => {
  await click("shortcuts.key.prompt");
  await press("Escape", "Escape");
  expect(prompt().textContent).not.toContain("Press keys");
  expect(setting<unknown>(KEYS, null)).toBeNull();
  expect(at("shortcuts")).not.toBeNull();
});

test("recording the default back removes the entry", async () => {
  await act(async () => hold(KEYS, { prompt: "⌘ ⇧ J" }));
  await click("shortcuts.key.prompt");
  await press("k", "KeyK", cmd);
  expect(setting<unknown>(KEYS, null)).toBeNull();
});

test("Reset all keeps no entries, and shows only once something is changed", async () => {
  expect(at("shortcuts.reset")).toBeNull();
  await act(async () => hold(KEYS, { prompt: "⌘ ⇧ J", bar: null }));
  await click("shortcuts.reset");
  expect(setting<unknown>(KEYS, null)).toBeNull();
  expect(at("shortcuts.reset")).toBeNull();
});

test("a key pressed while recording reaches no window listener, even one there before it", async () => {
  const heard: string[] = [];
  const listener = (event: KeyboardEvent) => heard.push(event.key);
  window.addEventListener("keydown", listener);
  await click("shortcuts.key.prompt");
  await press("b", "KeyB", cmd);
  window.removeEventListener("keydown", listener);
  expect(heard).toEqual([]);
});

test("the sheet opens on the common keys, and Show all lists the rest", async () => {
  expect(at("shortcuts.key.prompt")).not.toBeNull();
  expect(at("shortcuts.key.panLeftFar")).toBeNull();
  await click("shortcuts.all");
  expect(at("shortcuts.key.panLeftFar")).not.toBeNull();
  expect(at("shortcuts.all")).toBeNull();
});
