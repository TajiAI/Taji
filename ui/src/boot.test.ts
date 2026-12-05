import { expect, test } from "bun:test";
import { globSync, readFileSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("the page fetches the seat and the app together, so the phone's blank wait is one round trip, not two", () => {
  const main = read("./main.tsx");
  expect(main).toMatch(/Promise\.all\(\[\s*import\("\.\/agent\/seat"\),\s*import\("\.\/app"\)\s*\]\)/);
  expect(main).not.toMatch(/^import .*\.\/(app|agent\/seat)"/m);
});

test("the page preloads its Latin faces, so the font request does not wait for the stylesheet", () => {
  const html = read("../index.html");
  for (const face of ["geist", "geist-mono"]) {
    expect(html).toMatch(new RegExp(`<link rel="preload"[^>]*as="font"[^>]*crossorigin[^>]*${face}-latin-wght-normal\\.woff2`));
  }
});

test("Latin Extended faces reach the page, not the frame kit, which inlines every font as a data URI", () => {
  expect(read("./main.tsx")).toContain('import "@taji/kit/fonts-ext.css"');
  expect(read("./frame/kit.css")).not.toContain("fonts-ext");
});

const REPO = resolve(import.meta.dir, "../..");
const scanners = { ts: new Bun.Transpiler({ loader: "ts" }), tsx: new Bun.Transpiler({ loader: "tsx" }) };
const ASSET = /\.(css|svg|png|wav|woff2?|json)(\?.*)?$/;

/** What each file `entry` loads before it runs imports, by static `import` alone: an `import()` is a later load. `virtual:taji-plugins` is each `plugin.tsx`. */
function staticImports(entry: string): Map<string, string[]> {
  const imports = new Map<string, string[]>();
  const todo = [entry];
  for (let file = todo.pop(); file !== undefined; file = todo.pop()) {
    if (imports.has(file)) continue;
    const specs = scanners[file.endsWith("x") ? "tsx" : "ts"].scanImports(readFileSync(file, "utf8")).filter((one) => one.kind === "import-statement").map((one) => one.path);
    imports.set(file, specs);
    for (const spec of specs) {
      if (spec === "virtual:taji-plugins") todo.push(...globSync("plugins/*/ui/plugin.tsx", { cwd: REPO }).map((plugin) => resolve(REPO, plugin)));
      else if (!ASSET.test(spec) && !/^three(\/|$)/.test(spec)) {
        const at = Bun.resolveSync(spec, dirname(file));
        if (/\.tsx?$/.test(at) && !at.includes("node_modules")) todo.push(at);
      }
    }
  }
  return imports;
}

test("the page's first load carries no three: the chart, the morph and the hero import it when they first draw", () => {
  const loaded = [...staticImports(resolve(import.meta.dir, "app.tsx"))];
  expect(loaded.flatMap(([file, specs]) => specs.filter((spec) => /^three(\/|$)/.test(spec)).map((spec) => `${relative(REPO, file)} imports ${spec}`))).toEqual([]);
});

// The book chip, and the reference panes News and Financials, stay: the toolbar and the details pane draw them from the first load.
const LATE = [
  ...["options/ui/Options", "book/ui/Trading", "ladder/ui/Ladder", "calendar/ui/Calendar", "screener/ui/Screener", "reference/ui/filings/FilingsPage"].map((body) => `plugins/${body}.tsx`),
  ...["options", "book", "ladder", "calendar", "screener", "reference"].map((id) => `plugins/${id}/ui/Preview.tsx`),
  "ui/src/connections/Page.tsx",
];

test("the small panes' bodies and previews, and the connections page, load when first shown, not with the page", () => {
  const loaded = [...staticImports(resolve(import.meta.dir, "app.tsx")).keys()].map((file) => relative(REPO, file));
  expect(LATE.filter((file) => loaded.includes(file))).toEqual([]);
});

test("a body loaded on first use reads the opening query from openedQuery(), as boot() has dropped it from the address by then", () => {
  expect(LATE.filter((file) => readFileSync(resolve(REPO, file), "utf8").includes("location.search"))).toEqual([]);
});
