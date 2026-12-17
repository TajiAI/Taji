// No stylesheet roots a `:has()` on `.grid` that styles the panes under it, or whose argument reaches past one child: Chromium
// then re-checks it on every insertion anywhere in a pane and restyles all of `.grid`'s subtree, so a ticket open's order
// lines paid for every pane on the desk (M8 task F). Two or more panes beside each other is Canvas.tsx's `data-several`.
import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { toPosix } from "../sources";

const REPO = resolve(import.meta.dir, "../../..");

const sheets = (dir: string, deep: boolean): string[] =>
  existsSync(dir) ? readdirSync(dir, { recursive: deep, encoding: "utf8" }).filter((file) => file.endsWith(".css") && !toPosix(file).split("/").includes("node_modules")).map((file) => join(dir, file)) : [];

/** Every selector prelude in `css`, comments and at-rule preludes left out. */
function selectors(css: string): string[] {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  return [...text.matchAll(/([^{};]+)\{/g)].map((m) => m[1]!.trim()).filter((prelude) => prelude && !prelude.startsWith("@"));
}

/** The text from `at` to the end of its compound: the next combinator or whitespace, comma or close paren at its depth. */
function compoundAt(selector: string, at: number): { compound: string; end: number } {
  let depth = 0;
  let i = at;
  for (; i < selector.length; i++) {
    const c = selector[i]!;
    if (c === "(") depth++;
    else if (c === ")") {
      if (depth === 0) break;
      depth--;
    } else if (depth === 0 && /[\s,>+~]/.test(c)) break;
  }
  return { compound: selector.slice(at, i), end: i };
}

/** The arguments of each `:has(` in `compound`, split on their top-level commas. */
function hasArguments(compound: string): string[] {
  const out: string[] = [];
  for (const m of compound.matchAll(/:has\(/g)) {
    let depth = 1;
    let start = m.index! + 5;
    for (let i = start; i < compound.length && depth > 0; i++) {
      const c = compound[i]!;
      if (c === "(") depth++;
      else if (c === ")") depth--;
      if ((c === "," && depth === 1) || depth === 0) {
        out.push(compound.slice(start, i).trim());
        start = i + 1;
      }
    }
  }
  return out;
}

/** Why `selector` makes an insertion in a pane restyle `.grid`'s subtree, or null. */
export function gridHas(selector: string): string | null {
  for (const m of selector.matchAll(/\.grid(?![\w-])/g)) {
    const { compound, end } = compoundAt(selector, m.index!);
    if (!compound.includes(":has(")) continue;
    const rest = selector.slice(end).trimStart();
    if (rest !== "" && rest[0] !== "," && rest[0] !== ")") return "styles what lies under .grid";
    if (hasArguments(compound).some((arg) => !arg.startsWith(">") || compoundAt(arg, 1 + arg.slice(1).search(/\S/)).end < arg.length)) return "looks past .grid's children";
  }
  return null;
}

test("gridHas names a .grid :has() that styles its subtree or looks past its children, and passes one on .grid itself over its children", () => {
  expect(gridHas('.grid:has(>.pane:not([inert]) ~ .pane:not([inert])) .pane:not([data-popup])')).toBe("styles what lies under .grid");
  expect(gridHas(':is(.lg-id:hover,.grid:has(.pane:not([data-active="true"])) .pane[data-active="true"] .lg-id) .lg-acts')).toBe("styles what lies under .grid");
  expect(gridHas(".grid:has(.pane)")).toBe("looks past .grid's children");
  expect(gridHas(".grid:has(>.pane:not([inert]) ~ .pane:not([inert]))")).toBe("looks past .grid's children");
  expect(gridHas('.grid:is([data-pending],:has(>[data-eid="grid.refused"],>[data-eid="canvas.empty"]))')).toBeNull();
  expect(gridHas(".grid[data-several] .pane:not([data-popup])")).toBeNull();
  expect(gridHas(".grid-col:has(.pane) .x")).toBeNull();
});

test("no stylesheet of the window or a plugin roots such a :has() on .grid", () => {
  const files = [...sheets(join(REPO, "ui/src"), true), ...readdirSync(join(REPO, "plugins")).flatMap((id) => sheets(join(REPO, "plugins", id, "ui"), false))];
  expect(files.length).toBeGreaterThan(10);
  const found = files.flatMap((file) =>
    selectors(readFileSync(file, "utf8")).flatMap((selector) => {
      const why = gridHas(selector);
      return why ? [`${toPosix(relative(REPO, file))}: ${selector.replace(/\s+/g, " ")}: ${why}`] : [];
    }),
  );
  expect(found).toEqual([]);
});
