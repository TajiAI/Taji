// `watchInput` and base.css's pointer rule: the rule keys on what is focused, so a switch between pointer and keys
// restyles that element, not the whole document (a desk's every pane, on each click then key).
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { watchInput } = await import("./realm");

test("a pointer press marks what is focused and what it focuses next, and a key unmarks it", () => {
  watchInput();
  const [one, two] = ["one", "two"].map((id) => document.body.appendChild(Object.assign(document.createElement("button"), { id })));
  const marked = () => [one!, two!].filter((el) => el.hasAttribute("data-pointer-focus")).map((el) => el.id);
  one!.focus();
  expect(marked()).toEqual([]);
  dispatchEvent(new Event("pointerdown"));
  expect(document.documentElement.dataset.input).toBe("pointer");
  expect(marked()).toEqual(["one"]);
  // The focus a closing menu hands back after a click.
  two!.focus();
  expect(marked()).toEqual(["two"]);
  dispatchEvent(new KeyboardEvent("keydown", { key: "Tab" }));
  expect(document.documentElement.dataset.input).toBeUndefined();
  expect(marked()).toEqual([]);
  one!.focus();
  expect(marked()).toEqual([]);
});

test("base.css's pointer rule keys on the focused element, never on html's attribute over every descendant", () => {
  const css = readFileSync(join(import.meta.dir, "../kit/base.css"), "utf8");
  expect(css.split("\n").filter((line) => line.includes(":focus-visible:not(.float)"))).toEqual(["[data-pointer-focus]:focus-visible:not(.float){outline:none!important}"]);
});
