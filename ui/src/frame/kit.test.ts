import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const TYPE = ["--fs-micro", "--fs-figure", "--lh-dense", "--lh-body"];

/** `name`'s value in the first rule of `sheet` whose selector is `selector`. */
function valueIn(sheet: string, selector: string, name: string): string | undefined {
  const css = readFileSync(join(import.meta.dir, sheet), "utf8");
  const body = css.match(new RegExp(`(?:^|[}\\n])${selector.replace(/[.#]/g, "\\$&")}\\{([^}]*)\\}`))?.[1] ?? "";
  return body.match(new RegExp(`${name}:([^;}]+)`))?.[1]?.trim();
}

test("a frame's #root sets the type a window's .pane-body sets", () => {
  const pane = TYPE.map((name) => valueIn("../shell/shell.css", ".pane-body", name));
  expect(pane.every((value) => value !== undefined)).toBe(true);
  expect(TYPE.map((name) => valueIn("kit.css", "#root", name))).toEqual(pane);
});

test("the tip's rules are the kit's base sheet's, which the window and a frame both load", () => {
  const sheet = (path: string) => readFileSync(join(import.meta.dir, path), "utf8");
  const base = sheet("../../../packages/kit/base.css");
  for (const selector of [".tip", '.tip[data-side="bottom"]::after', ".tip:has(kbd)", ".tip kbd"]) expect(base).toContain(`\n${selector}{`);
  expect(sheet("kit.css")).toContain('@import "@taji/kit/base.css";');
  expect(sheet("../sheets.ts")).toContain('import "@taji/kit/base.css";');
  for (const own of ["../shell/frame.css", "../../../plugins/chart/ui/chart.css"]) expect(sheet(own)).not.toMatch(/(^|\n)\.tip[{:[ ]/);
});
