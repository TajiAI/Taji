import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { broken, canonical, changeable, check, is, keysOf, pressed, setKeymap, setLayout, subscribeKeymap, WINDOW_KEYS } from "./keymap";
import { chords, SHORTCUTS, type ShortcutId } from "./shortcuts";

const saved = Object.getOwnPropertyDescriptor(globalThis, "navigator");
const platform = (value: string) => Object.defineProperty(globalThis, "navigator", { value: { platform: value }, configurable: true });
beforeAll(() => platform("MacIntel"));
afterAll(() => {
  if (saved) Object.defineProperty(globalThis, "navigator", saved);
});
afterEach(() => {
  setLayout(null);
  setKeymap({});
});

const event = (key: string, code: string, m: Partial<{ metaKey: boolean; ctrlKey: boolean; altKey: boolean; shiftKey: boolean }> = {}) => ({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...m });

test("pressed: a letter is the typed one, upper case, and Dvorak's O sits on QWERTY's S", () => {
  expect(pressed(event("k", "KeyK", { metaKey: true }))).toEqual({ ctrl: false, meta: true, alt: false, shift: false, key: "K" });
  setLayout(new Map([["KeyS", "o"]]));
  expect(pressed(event("ß", "KeyS", { altKey: true })).key).toBe("O");
});

test("pressed: a Mac's ⌥H (key ˙) is ⌥ H, a digit is by its place, punctuation by its key else its place, named keys as spelled", () => {
  expect(canonical(pressed(event("˙", "KeyH", { altKey: true })))).toBe("⌥ H");
  expect(pressed(event("£", "Digit3", { altKey: true })).key).toBe("3");
  expect(pressed(event("!", "Digit1", { shiftKey: true })).key).toBe("1");
  expect(pressed(event("/", "Slash")).key).toBe("/");
  expect(pressed(event("?", "Slash", { shiftKey: true })).key).toBe("/");
  expect(pressed(event("÷", "Slash", { altKey: true })).key).toBe("/");
  expect(pressed(event("\\", "Backquote")).key).toBe("\\");
  for (const key of ["ArrowLeft", "Enter", "Backspace", "Delete", "Home", "End", "Tab", "Escape", "F6", "PageUp", "PageDown"]) expect(pressed(event(key, key)).key).toBe(key);
});

test("pressed reports the physical modifiers", () => {
  expect(pressed(event("k", "KeyK", { ctrlKey: true, shiftKey: true }))).toEqual({ ctrl: true, meta: false, alt: false, shift: true, key: "K" });
});

test("canonical: the table's modifier order, the table's glyphs, and chords() reads it back", () => {
  expect(canonical({ ctrl: true, meta: true, alt: true, shift: true, key: "k" })).toBe("⌃ ⌘ ⌥ ⇧ K");
  for (const id of Object.keys(SHORTCUTS) as ShortcutId[]) {
    for (const chord of chords(SHORTCUTS[id].keys)) expect(chords(canonical(chord))[0]).toEqual(chord);
  }
  expect(canonical({ ctrl: false, meta: false, alt: false, shift: false, key: "ArrowLeft" })).toBe("←");
  expect(canonical({ ctrl: false, meta: false, alt: false, shift: false, key: "Delete" })).toBe("Del");
});

test("is: exact modifiers, ⌘ as Meta on a Mac and Ctrl elsewhere, ⌃ as Ctrl", () => {
  expect(is(event("b", "KeyB", { metaKey: true }), "bar")).toBe(true);
  expect(is(event("b", "KeyB", { metaKey: true, shiftKey: true }), "bar")).toBe(false);
  expect(is(event("b", "KeyB", { ctrlKey: true }), "bar")).toBe(false);
  expect(is(event("b", "KeyB"), "bar")).toBe(false);
  expect(is(event("˙", "KeyH", { ctrlKey: true, altKey: true }), "hideDrawings")).toBe(true);
  expect(is(event("˙", "KeyH", { metaKey: true, altKey: true }), "hideDrawings")).toBe(false);
  platform("Win32");
  expect(is(event("b", "KeyB", { ctrlKey: true }), "bar")).toBe(true);
  expect(is(event("b", "KeyB", { metaKey: true }), "bar")).toBe(false);
  platform("MacIntel");
});

test("is, lenient: Ctrl without Meta also takes a ⌘ chord, never a ⌃ chord's ⌘ twin", () => {
  const ctrlC = event("c", "KeyC", { ctrlKey: true });
  expect(is(ctrlC, "copy")).toBe(false);
  expect(is(ctrlC, "copy", true)).toBe(true);
  expect(is(event("c", "KeyC", { ctrlKey: true, metaKey: true }), "copy", true)).toBe(false);
  expect(is(event("˙", "KeyH", { metaKey: true, altKey: true }), "hideDrawings", true)).toBe(false);
});

test("is: a range row matches any key in it; a gesture and a cleared row match none", () => {
  for (const digit of "123456789") expect(is(event("£", `Digit${digit}`, { altKey: true }), "dockApp")).toBe(true);
  expect(is(event("0", "Digit0", { altKey: true }), "dockApp")).toBe(false);
  expect(is(event("x", "KeyX", { metaKey: true }), "cloneDrag")).toBe(false);
  setKeymap({ bar: null });
  expect(keysOf("bar")).toBeNull();
  expect(is(event("b", "KeyB", { metaKey: true }), "bar")).toBe(false);
});

test("changeable: command rows are true, the rest say why not", () => {
  expect(changeable("prompt")).toBe(true);
  expect(changeable("fullscreen")).toBe(true);
  expect(changeable("interval")).toBe("A digit or comma opens the interval box only on the chart");
  expect(changeable("shortcutsAsk")).toBe(true);
  expect(changeable("escape")).toBe("Esc always cancels");
  expect(changeable("settings")).toBe("The app menu names it");
  expect(changeable("shortcuts")).toBe("The app menu names it");
  expect(changeable("allowOnce")).toBe("Its list owns its keys");
  expect(changeable("cloneDrag")).toBe("A pointer gesture");
  expect(changeable("dockApp")).toBe("Each dock app has its own number");
});

test("check refuses in order: fixed row, not one chord, reserved, bare printing key, window key without ⌘", () => {
  expect(check("escape", "⌘ K")).toEqual({ refused: "Esc always cancels" });
  expect(check("prompt", "⌘ K ⌘ J")).toEqual({ refused: "Press one key with its modifiers" });
  expect(check("prompt", "1–9")).toEqual({ refused: "Press one key with its modifiers" });
  expect(check("prompt", "⌘ ⇧ Meta")).toEqual({ refused: "Press one key with its modifiers" });
  expect(check("prompt", "⌘ Q")).toEqual({ refused: "⌘ Q is the system's" });
  expect(check("prompt", "⌥ ⌘ H")).toEqual({ refused: "⌘ ⌥ H is the system's" });
  expect(check("prompt", "⇧ ⌘ W")).toEqual({ refused: "⌘ ⇧ W is the system's" });
  expect(check("prompt", "⌘ `")).toEqual({ refused: "⌘ ` is the system's" });
  expect(check("prompt", "⌘ Tab")).toEqual({ refused: "⌘ Tab is the system's" });
  expect(check("prompt", "⌘ Space")).toEqual({ refused: "⌘ Space is the system's" });
  expect(check("prompt", "Esc")).toEqual({ refused: "Esc is kept for cancel" });
  expect(check("prompt", "Tab")).toEqual({ refused: "Tab is kept for focus" });
  expect(check("prompt", "⇧ Tab")).toEqual({ refused: "⇧ Tab is kept for focus" });
  expect(check("prompt", "↵")).toEqual({ refused: "↵ is kept for enter" });
  expect(check("prompt", "K")).toEqual({ refused: "K would type" });
  expect(check("prompt", "⇧ 5")).toEqual({ refused: "⇧ 5 would type" });
  expect(check("prompt", ",")).toEqual({ refused: ", would type" });
  expect(check("prompt", "⌥ K")).toEqual({ ok: true });
  expect(check("closePane", "⌥ K")).toEqual({ refused: "Close pane needs ⌘ to act from a text field" });
  expect(check("search", "⌃ K")).toEqual({ refused: "Search desks and conversations takes ⌘, not ⌃" });
  expect(check("closePane", "⌘ K")).toEqual({ clash: "prompt" });
});

test("check: a chord a command row holds is a clash, one a fixed row holds is refused, the row's own chord is fine", () => {
  expect(check("prompt", "⌘ B")).toEqual({ clash: "bar" });
  expect(check("bar", "⌘ B")).toEqual({ ok: true });
  expect(check("bar", "⌘ Y")).toEqual({ refused: "⌘ Y is Allow" });
  expect(check("bar", "⌘ ⇧ K")).toEqual({ ok: true });
  // ⌫ is the watchlist's too, as a default: the drawing's remove may return to it.
  expect(check("remove", "⌫")).toEqual({ ok: true });
  expect(check("bar", "⌫")).toEqual({ refused: "⌫ is Remove the selected symbols" });
});

test("check follows the live keymap", () => {
  setKeymap({ prompt: "⌘ ⇧ K" });
  expect(check("bar", "⌘ K")).toEqual({ ok: true });
  expect(check("bar", "⌘ ⇧ K")).toEqual({ clash: "prompt" });
});

test("setKeymap: a valid move, then the old chord is free and keysOf names the new", () => {
  let heard = 0;
  const stop = subscribeKeymap(() => heard++);
  setKeymap({ prompt: "⌘ ⇧ K" });
  expect(heard).toBe(1);
  stop();
  setKeymap({});
  expect(heard).toBe(1);
  setKeymap({ prompt: "⌘ ⇧ K" });
  expect(keysOf("prompt")).toBe("⌘ ⇧ K");
  expect(broken()).toEqual({});
  expect(is(event("k", "KeyK", { metaKey: true, shiftKey: true }), "prompt")).toBe(true);
  expect(is(event("k", "KeyK", { metaKey: true }), "prompt")).toBe(false);
});

test("setKeymap: an unknown id, an unparsable or refused chord, a clash and a fixed row are broken and leave the default", () => {
  setKeymap({ nope: "⌘ K", prompt: "⌘⇧K", symbol: "⌘ Q", undo: "⌘ B", escape: "⌘ K", closePane: "K", bar: 5, search: "⌘ Y" });
  expect(broken()).toEqual({
    nope: "Not a command",
    prompt: "Press one key with its modifiers",
    symbol: "⌘ Q is the system's",
    undo: "⌘ B is Show or hide the sidebar",
    escape: "Esc always cancels",
    closePane: "K would type",
    bar: "Not a key",
    search: "⌘ Y is Allow",
  });
  expect(keysOf("prompt")).toBe("⌘ K");
  expect(keysOf("undo")).toBe("⌘ Z");
});

test("setKeymap: a later entry that clashes with an earlier one is broken; Reassign's null frees the chord in any key order", () => {
  setKeymap({ prompt: "⌘ ⇧ K", symbol: "⌘ ⇧ K" });
  expect(broken()).toEqual({ symbol: "⌘ ⇧ K is Ask the agent" });
  setKeymap({ bar: "⌘ K", prompt: null });
  expect(broken()).toEqual({});
  expect(keysOf("bar")).toBe("⌘ K");
  expect(keysOf("prompt")).toBeNull();
});

test("check: a window row takes no ⌃ chord, which route leaves to the system; a chart row may", () => {
  expect(check("prompt", "⌃ ⌥ K")).toEqual({ refused: "Ask the agent takes ⌘, not ⌃" });
  expect(check("trendTool", "⌃ ⌥ T")).toEqual({ ok: true });
});

test("setKeymap takes anything: a non-object leaves the defaults", () => {
  setKeymap("x");
  setKeymap(null);
  setKeymap([1]);
  expect(keysOf("prompt")).toBe("⌘ K");
  expect(broken()).toEqual({});
});

const REFERENCE = join(import.meta.dir, "../../../agent/skills/taji/references/keymap.md");

/** The agent's hotkey reference, from the table: what each command's default is and whether it can move. */
function reference(): string {
  const groups = ["Window", "Layout", "Chart", "Drawing", "Trading", "Watchlist", "Agent"];
  const ids = (Object.keys(SHORTCUTS) as ShortcutId[]).sort((a, b) => groups.indexOf(SHORTCUTS[a].group) - groups.indexOf(SHORTCUTS[b].group));
  const rows = ids.map((id) => {
    const row = SHORTCUTS[id];
    const can = changeable(id);
    return `| ${row.group} | \`${id}\` | ${row.keys} | ${row.label} | ${can === true ? "yes" : `no: ${can}`} |`;
  });
  const list = (names: readonly string[]) => names.map((id) => `\`${id}\``).join(", ");
  const routed = ids.filter((id) => changeable(id) === true && [SHORTCUTS[id].via].flat().includes("route"));
  return `# Hotkeys

Generated from \`packages/kit/shell/shortcuts.ts\` by \`packages/kit/shell/keymap.test.ts\` (\`KEYMAP_WRITE=1\` rewrites it).

The user's hotkeys are the window setting \`taji.keys\`: \`{"<id>": "<chord>" | null}\` over the defaults below. A chord is the table's glyphs, modifiers in the order \`⌃ ⌘ ⌥ ⇧\`, then the key, one space apart (\`"⌘ ⇧ K"\`, \`"⌃ ⌥ T"\`); \`null\` leaves the command no key. Change them only when the user asks:

1. \`read {route: "read/ui/settings"}\` and take \`taji.keys\` (absent is \`{}\`).
2. Post the whole map with the change merged: \`call {route: "verb/ui/settings/set", body: {key: "taji.keys", value: {...}}}\`. It is held for the user's approval in Taji's window; say so. \`value: null\` restores every default.
3. A chord another command holds: set that command to \`null\` in the same map and tell the user it lost its key.

An entry that cannot apply does nothing and shows as an error on its row in the window's shortcuts (⌘/): a row marked \`no\`, an unknown id, more than one chord, a chord a fixed row holds, Tab, ⇧ Tab, ↵, Esc, ⌘ Q, ⌘ H, ⌘ ⌥ H, ⌘ M, ⌘ ⇧ W, ⌘ \\\`, ⌘ Tab and ⌘ Space (reserved), a key that types without ⌘, ⌃ or ⌥, and a window command (${list(WINDOW_KEYS)}) without ⌘, and a ⌃ chord on a command the window routes (${list(routed)}). ⌃ is Ctrl, ⌘ is Ctrl, ⌥ is Alt and ⇧ is Shift off a Mac.

| Group | Id | Default | Does | Changeable |
|---|---|---|---|---|
${rows.join("\n")}
`;
}

test("the agent's keymap reference is the table's", () => {
  if (process.env.KEYMAP_WRITE) writeFileSync(REFERENCE, reference());
  expect(readFileSync(REFERENCE, "utf8")).toBe(reference());
});

test("the reference carries every refusal rule check makes: each window command, each route command's ⌃, each modifier's off-Mac word", () => {
  const text = reference().split("| Group")[0]!;
  const route = (Object.keys(SHORTCUTS) as ShortcutId[]).filter((id) => changeable(id) === true && [SHORTCUTS[id].via].flat().includes("route"));
  for (const id of WINDOW_KEYS) {
    expect(check(id, "⌥ K")).toHaveProperty("refused");
    expect(text).toContain(`\`${id}\``);
  }
  for (const id of route) {
    expect(check(id, "⌃ ⌥ K")).toEqual({ refused: `${SHORTCUTS[id].label} takes ⌘, not ⌃` });
    expect(text).toContain(`\`${id}\``);
  }
  expect(text).toContain("⌃ is Ctrl, ⌘ is Ctrl, ⌥ is Alt and ⇧ is Shift off a Mac");
});

test("no source reads a row's default keys: every display asks keysOf (`.label` and `.group` stay allowed)", () => {
  const root = join(import.meta.dir, "../../..");
  const files = execFileSync("git", ["ls-files", "ui/src", "plugins", "packages/plugin", "packages/kit"], { cwd: root, encoding: "utf8" })
    .split("\n")
    .filter((file) => /\.tsx?$/.test(file) && !/\.test\.tsx?$/.test(file) && !file.startsWith("packages/kit/shell/") && (!file.startsWith("plugins/") || /^plugins\/[^/]+\/ui\//.test(file)));
  expect(files.length).toBeGreaterThan(100);
  const reads = files.filter((file) => /SHORTCUTS(\[[^\]]*\]|\.\w+)\)?\.keys\b/.test(readFileSync(join(root, file), "utf8")));
  expect(reads).toEqual([]);
});
