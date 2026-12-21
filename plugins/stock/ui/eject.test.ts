// Ejecting a view: the same props give the same TSX, which `tsc` takes against a pane's own declarations with the kernel's
// checks on, and which the kernel's bundler (`pane.js`) turns into one module within 50 ms.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ejectViewToTsx, labelOf, readsOf, viewId } from "./eject";
import type { ViewNode, ViewProps } from "./spec";
import { CONDOR, EARNINGS, EVERYTHING, GAMMA, LIKE_THIS, VALUATION } from "./view.fake";

const REPO = join(import.meta.dir, "../../..");
const PARTS: Record<string, ViewNode> = {
  stat: { type: "stat", label: "Net", value: { product: "a.b", column: "c" } },
  tick: { type: "tick", value: { product: "a.b", column: "c" } },
  table: { type: "table", source: { product: "a.b" }, columns: [] },
  payoff: { type: "payoff", source: { product: "options/payoff" } },
  smile: { type: "smile", source: { product: "options/surface" } },
  paths: { type: "paths", source: { product: "a.b" }, columns: [{ column: "c" }] },
  histogram: { type: "histogram", source: { product: "a.b" }, column: "c" },
  profile: { type: "profile", source: { product: "a.b" }, columns: ["c"] },
  levels: { type: "levels", price: { product: "a.b", column: "c" }, levels: [{ label: "Wall", tone: "up", value: { product: "a.b", column: "d" } }] },
  repeat: { type: "repeat", source: { product: "a.b" }, template: { type: "tick", value: { column: "c" } } },
};
const VIEWS: Record<string, ViewProps> = { UC1: GAMMA, UC5: EARNINGS, UC6: VALUATION, UC9: CONDOR, UC11: LIKE_THIS, everything: EVERYTHING, ...Object.fromEntries(Object.entries(PARTS).map(([name, root]) => [name, { root }])) };

let dir: string;
beforeAll(() => {
  dir = mkdtempSync(join(tmpdir(), "eject-"));
});
afterAll(() => rmSync(dir, { recursive: true, force: true }));

test("the same props give the same text", () => {
  for (const props of Object.values(VIEWS)) expect(ejectViewToTsx(structuredClone(props))).toBe(ejectViewToTsx(props));
});

test("a view's tree is JSX over its params as state and its reads as constants", () => {
  const tsx = ejectViewToTsx(VALUATION, "view-dcf");
  expect(tsx).toBe(`import { definePlugin, usePaneState } from "@taji/plugin";
import { Figure, Lines, NumberInput, Section, Slider } from "@taji/plugin/kit";

function View() {
  const [growth, setGrowth] = usePaneState<number>("growth", 12);
  const [margin, setMargin] = usePaneState<number>("margin", 20);
  const [discount, setDiscount] = usePaneState<number>("discount", 9.5);
  const dcf = { product: "mine.dcf", words: { symbols: "equity:RKLB", growth: \`\${growth}\`, margin: \`\${margin}\`, discount: \`\${discount}\` } };
  return (
    <Section title="What it is worth">
      <Slider label="Growth %" value={growth} min={0} max={40} step={0.5} eid="view.param.growth" onCommit={setGrowth} />
      <Slider label="margin" value={margin} min={0} max={40} step={0.5} eid="view.param.margin" onCommit={setMargin} />
      <NumberInput label="discount" value={discount} min={0} max={40} step={0.5} eid="view.param.discount" onCommit={setDiscount} />
      <Figure label="Fair value" value={{ ...dcf, column: "fair" }} delta={{ ...dcf, column: "upside" }} deltaFormat="percent" />
      <Lines of={dcf} columns={[{ column: "fair", label: "Fair" }]} />
    </Section>
  );
}

export default definePlugin({
  id: "view-dcf",
  panes: [{ kind: "view-dcf.pane", label: "View", Body: View }],
});
`);
});

test("it writes no part out, imports what a pane may, and never places an order", () => {
  for (const [name, props] of Object.entries(VIEWS)) {
    const tsx = ejectViewToTsx(props);
    expect([name, [...tsx.matchAll(/^import .* from "(.*)";$/gm)].map(([, module]) => module)]).toEqual([name, ["@taji/plugin", "@taji/plugin/kit"]]);
    expect([name, tsx.match(/^(?:async )?(?:function|const|type) \w+/gm)]).toEqual([name, ["function View"]]);
    expect(tsx).not.toContain('"place"');
  }
  expect(ejectViewToTsx({ root: PARTS.levels! })).toContain('{ label: "Wall", tone: "up", value: { ...b, column: "d" } }');
});

test("a param named as nothing a pane declares or imports may be is renamed", () => {
  const named = (name: string) => ejectViewToTsx({ params: { [name]: { type: "toggle", default: true } }, root: { type: "switch", param: name } }).match(/const \[(\w+), (\w+)\]/)!.slice(1);
  expect(["_switch", "class", "define_plugin", "_view"].map(named)).toEqual([["switch2", "setSwitch2"], ["class2", "setClass2"], ["definePlugin2", "setDefinePlugin2"], ["view", "setView"]]);
});

test("its id is a manifest's, its label at most 40 characters, its reads each product once and no route", () => {
  expect([viewId(GAMMA), viewId(EARNINGS), viewId({ ...GAMMA, title: "Größe & the very long title of a view of mine" })]).toEqual(["view-spx-gamma", "view", "view-gr-e-the-very-long-title-of"]);
  expect([labelOf(EARNINGS), labelOf({ ...GAMMA, title: "x".repeat(60) }).length]).toEqual(["View", 40]);
  expect(readsOf(GAMMA)).toEqual(["quotes", "taji-gex.levels", "taji-gex.strikes"]);
  expect(readsOf(CONDOR)).toEqual([]);
  expect(readsOf(LIKE_THIS)).toEqual(["acme.flow", "movers", "quotes", "taji.sessions"]);
});

// `engine/crates/taji-host/src/lint.rs`'s config for a pane: its declarations in the repo in place of the laid copies.
test("tsc takes every ejected view as the kernel checks a pane", async () => {
  const pane = (name: string) => [join(REPO, `packages/plugin/pane/${name}.d.ts`)];
  const react = join(REPO, "plugins/node_modules/@types/react");
  const files = Object.entries(VIEWS).map(([name, props]) => {
    writeFileSync(join(dir, `${name}.tsx`), ejectViewToTsx(props));
    return `${name}.tsx`;
  });
  const compilerOptions = {
    strict: true, noEmit: true, target: "es2024", lib: ["es2024", "dom", "dom.iterable"], types: [], jsx: "react-jsx", module: "preserve", moduleResolution: "bundler",
    noUnusedLocals: true, noUnusedParameters: true, skipLibCheck: true,
    paths: { "@taji/plugin": pane("plugin"), "@taji/plugin/kit": pane("kit"), "@taji/plugin/chart": pane("chart"), react: [join(react, "index.d.ts")], "react/jsx-runtime": [join(react, "jsx-runtime.d.ts")] },
  };
  writeFileSync(join(dir, "tsconfig.json"), JSON.stringify({ compilerOptions, files }));
  const run = Bun.spawn([join(REPO, "plugins/node_modules/.bin/tsc"), "-p", dir], { stdout: "pipe" });
  expect(await new Response(run.stdout).text()).toBe("");
  expect(await run.exited).toBe(0);
}, 60_000);

test("the kernel's bundler makes one module of each reference view in under 50 ms", async () => {
  const helper = readFileSync(join(REPO, "engine/crates/taji-host/src/pane.js"), "utf8");
  const runtime = ["react", "react/jsx-runtime", "react-dom", "@taji/plugin", "@taji/plugin/chart", "@taji/plugin/kit"];
  for (const name of ["UC1", "UC5", "UC6", "UC9", "UC11", "everything"]) {
    const stdin = JSON.stringify({ files: { "ui/plugin.tsx": ejectViewToTsx(VIEWS[name]!) }, env: null, runtime });
    // The fastest of five: what the bundle costs, not what else the machine is doing.
    let best = Infinity;
    for (let i = 0; i < 5; i++) {
      const start = performance.now();
      const run = Bun.spawn([process.execPath, "-e", helper], { stdin: new Blob([stdin]), stdout: "pipe" });
      const out = (await new Response(run.stdout).json()) as { bundle: { code: string } | null; errors: unknown[] };
      best = Math.min(best, performance.now() - start);
      expect([name, out.errors]).toEqual([name, []]);
      expect(out.bundle!.code).toContain("definePlugin(");
    }
    console.log(`eject ${name}: bundled in ${best.toFixed(1)} ms`);
    expect(best).toBeLessThan(50);
  }
}, 30_000);
