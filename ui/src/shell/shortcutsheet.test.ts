import { expect, test } from "bun:test";
import { SHORTCUTS } from "@taji/kit/shell/shortcuts";
import { sections } from "./ShortcutSheet";

test("every row is on the sheet once, in its group, an action's rows together", () => {
  const all = sections("");
  const shown = all.flatMap(({ group, rows }) => rows.flatMap(([label, keys]) => keys.map(([id, keys]) => `${id}|${group}|${label}|${keys}`)));
  expect(shown.sort()).toEqual(Object.entries(SHORTCUTS).map(([id, row]) => `${id}|${row.group}|${row.label}|${row.keys}`).sort());
  const window = all.find(({ group }) => group === "Window")!.rows;
  expect(window.find(([label]) => label === "Keyboard shortcuts")).toEqual(["Keyboard shortcuts", [["shortcuts", SHORTCUTS.shortcuts.keys], ["shortcutsAsk", SHORTCUTS.shortcutsAsk.keys]]]);
});

test("given a test, only the actions one of whose rows passes it stay, every row of each", () => {
  expect(sections("", (id) => id === "redoY")).toEqual([{ group: "Chart", rows: [["Redo", [["redo", SHORTCUTS.redo.keys], ["redoY", SHORTCUTS.redoY.keys]]]] }]);
});

test("a search keeps the actions whose words hold it, whatever its case, and drops the groups left empty", () => {
  expect(sections(" LAYOUT ").map(({ group, rows }) => [group, rows.map(([label]) => label)])).toEqual([["Layout", ["Next layout", "Previous layout", "New layout"]]]);
  expect(sections("no such words")).toEqual([]);
});
