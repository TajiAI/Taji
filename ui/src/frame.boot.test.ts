// The outline `index.html` paints before the page's script, held to the policy the kernel serves the page under
// (`csp`, `engine/crates/taji/src/wire/mod.rs`): no inline script, no inline style.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { textOf } from "@taji/kit/test/text";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const html = new HTMLRewriter().onDocument({ comments: (one) => void one.remove() }).transform(read("../index.html"));
const root = html.slice(html.indexOf('<div id="root">'), html.indexOf("<script"));

test("the page paints the left bar's, the top row's and the card's outline before its script, with no words", () => {
  for (const part of ["boot-side", "boot-top", "boot-card"]) expect(root).toContain(`class="${part}"`);
  expect(textOf(root).trim()).toBe("");
  expect(root).toContain('aria-hidden="true"');
  expect(read("./main.tsx")).toContain('import "./boot.css"');
});

test("nothing in the page is inline that its policy refuses: no script body, handler, style element or style attribute", () => {
  const policy = read("../../engine/crates/taji/src/wire/mod.rs").match(/"default-src 'self'; script-src [^"]*"/)?.[0] ?? "";
  expect(policy).toContain("style-src 'self';");
  expect(policy).not.toContain("unsafe-inline");
  let [scripts, body] = [0, ""];
  new HTMLRewriter().on("script", { element: () => void scripts++, text: (one) => void (body += one.text) }).transform(html);
  expect([scripts, body.trim()]).toEqual([1, ""]);
  expect(html).not.toMatch(/<style\b|\sstyle=|\son\w+=|javascript:/i);
});

test("the outline is the frame's own sizes, and is not drawn where the frame is not: a phone, or a window under the main one's least width", () => {
  const css = read("./boot.css");
  for (const token of ["--frame-side", "--frame-toolbar", "--frame-gap", "--r-chrome", "--field"]) expect(css).toContain(`var(${token})`);
  expect(css).toMatch(/@media \(width < 580px\),\(pointer:coarse\)\{\.boot\{display:none\}\}/);
});
