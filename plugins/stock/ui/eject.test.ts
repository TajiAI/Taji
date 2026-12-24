// Ejecting a view: its props as TSX, which `tsc` takes against a pane's own declarations with the kernel's
// checks on, and which the kernel's bundler (`pane.js`) turns into one module.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ejectViewToTsx, labelOf, readsOf, tradesOf, viewId } from "./eject";
import type { ViewNode, ViewProps } from "./spec";
import { CONDOR, EARNINGS, EVERYTHING, GAMMA, HIGH, LIKE_THIS, VALUATION } from "./view.fake";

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
  text: { type: "text", text: "It is {c}.", figures: { c: { value: { product: "a.b", column: "c" } } } },
  candles: { type: "candles", source: { product: "bars", words: { symbols: "equity:SPY" } } },
  repeat: { type: "repeat", source: { product: "a.b" }, template: { type: "tick", value: { column: "c" } } },
};
/** A sum of a param, and one beside a symbol's details. */
const SUMS: ViewProps = {
  params: { risk: { type: "number", min: 0.25, max: 3, step: 0.25, default: 1 } },
  root: {
    type: "stack",
    children: [
      { type: "slider", param: "risk", label: "Risk %" },
      { type: "stat", label: "Shares", value: { product: "calc", words: { calc: "risk = 50000 * $risk%; size = floor(risk / (quotes[symbols=equity:NVDA].last - 170))" }, column: "size" } },
      { type: "table", source: { product: "details", words: { symbols: "equity:NVDA,equity:AMD", calc: "off_high = quotes.last / high_52w - 1" } }, columns: [{ column: "off_high", format: "fraction" }] },
    ],
  },
};
const VIEWS: Record<string, ViewProps> = { UC1: GAMMA, UC5: EARNINGS, UC6: VALUATION, UC9: CONDOR, UC11: LIKE_THIS, everything: EVERYTHING, sums: SUMS, high: HIGH, ...Object.fromEntries(Object.entries(PARTS).map(([name, root]) => [name, { root }])) };

let dir: string;
beforeAll(() => {
  dir = mkdtempSync(join(tmpdir(), "eject-"));
});
afterAll(() => rmSync(dir, { recursive: true, force: true }));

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

test("a sentence, a symbol the trader picks and candles are the kit's parts, each word that follows the pick read as it stands", () => {
  expect(ejectViewToTsx(HIGH)).toBe(`import { definePlugin, textOf, usePaneState } from "@taji/plugin";
import { Candles, Stack, SymbolInput, Words } from "@taji/plugin/kit";

function View() {
  const [sym, setSym] = usePaneState<string>("sym", "equity:NVDA");
  const quotes = { product: "quotes", words: { symbols: \`\${sym}\` } };
  const bars = { product: "bars", words: { symbols: \`\${sym}\`, timeframe: "D", limit: "120" } };
  const details = { product: "details", words: { symbols: \`\${sym}\` } };
  return (
    <Stack>
      <SymbolInput label="Symbol" value={sym} eid="view.param.sym" onValueChange={setSym} />
      <Words text={\`\${textOf(sym)} last traded at {last}. The day's change is {chg}.\`} figures={{
          last: { value: { ...quotes, column: "last" }, format: "price" },
          chg: { value: { ...quotes, column: "change_pct" }, format: "percent" },
        }} />
      <Candles of={bars} levels={[
          { label: "52-week high", tone: "accent", value: { ...details, column: "high_52w" } },
        ]} />
    </Stack>
  );
}

export default definePlugin({
  id: "view-against-its-high",
  panes: [{ kind: "view-against-its-high.pane", label: "Against its high", Body: View }],
});
`);
});

test("a sum is written as any other word is, a param in it read as it stands", () => {
  const tsx = ejectViewToTsx(SUMS, "view-size");
  expect(tsx).toContain('const calc = { product: "calc", words: { calc: `risk = 50000 * ${risk}%; size = floor(risk / (quotes[symbols=equity:NVDA].last - 170))` } };');
  expect(tsx).toContain('<Figure label="Shares" value={{ ...calc, column: "size" }} />');
  expect(tsx).toContain('words: { symbols: "equity:NVDA,equity:AMD", calc: "off_high = quotes.last / high_52w - 1" }');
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
  expect(readsOf(CONDOR)).toEqual(["quotes"]);
  expect(readsOf(HIGH)).toEqual(["bars", "details", "quotes"]);
  expect([tradesOf(GAMMA), tradesOf({ root: { type: "stack", children: [{ type: "card", children: [], action: { type: "stage_draft", symbol: "equity:ZLM", side: "buy" } }] } })]).toEqual([false, true]);
  expect(readsOf(LIKE_THIS)).toEqual(["acme.flow", "movers", "quotes", "taji.sessions"]);
});

test("a part that follows a symbol's price asks for its quote, and one that follows none does not", () => {
  const table = (product: string, words?: Record<string, string>) => readsOf({ root: { type: "table", source: { product, words } } });
  const SPY = { symbols: "equity:SPY" };
  expect([table("bars", SPY), table("a.b", SPY), table("chains", { symbols: "$pick" })]).toEqual([["bars", "quotes"], ["a.b", "quotes"], ["chains", "quotes"]]);
  expect([table("bars", { ...SPY, to: "2026-09-18" }), table("news", SPY), table("a.b")]).toEqual([["bars"], ["news"], ["a.b"]]);
});

test("a sum over quotes asks for them, wherever it is asked, and one over none does not", () => {
  const stat = (words: Record<string, string>, product = "calc") => readsOf({ root: { type: "stat", label: "Sum", value: { product, words, column: "x" } } });
  expect(readsOf(SUMS)).toEqual(["calc", "details", "quotes"]);
  expect([stat({ calc: "x = 2 * quotes[symbols=equity:SPY].last" }), stat({ calc: "x = abs( quotes.last )" }, "details")]).toEqual([["calc", "quotes"], ["details", "quotes"]]);
  expect([stat({ calc: "x = 50000 * 1%" }), stat({ calc: "x = old_quotes / my.quotes.last" }, "details")]).toEqual([["calc"], ["details", "my.quotes"]]);
  const sum = { product: "calc", words: { calc: "x = 2 * details[symbols=equity:SPY].high_52w" }, column: "x" };
  const day = { product: "bars", words: { symbols: "equity:SPY", to: "2026-09-18" } };
  expect([readsOf({ root: { type: "text", text: "{x}", figures: { x: { value: sum } } } }), readsOf({ root: { type: "candles", source: day, levels: [{ label: "x", value: sum }] } })]).toEqual([["calc", "details"], ["bars", "calc", "details"]]);
});

test("a sum asks for each product it reads, in a bracket or in a bracket's sum, and for none of its words", () => {
  const reads = (calc: string) => readsOf({ root: { type: "stat", label: "Sum", value: { product: "calc", words: { calc }, column: "x" } } });
  expect(reads("x = bars[symbols=equity:SPY&timeframe=D&limit=20].close * 1.5")).toEqual(["bars", "calc"]);
  expect(reads("x = stdev(bars[symbols=equity:BRK.B&calc=r = ln(close / quotes.last)&limit=60].r); y = x - details[symbols=equity:SPY].high_52w")).toEqual(["bars", "calc", "details", "quotes"]);
  expect(reads("x = taji-gex.levels[symbols=index:SPX].flip-taji.sessions.gap - 2e-3")).toEqual(["calc", "taji-gex.levels", "taji.sessions"]);
});

test("words in a view stay words in its code: none runs, and none makes an element", () => {
  const evil = "\"'`}{pwned()}${pwned()}</Section><img src=x onerror=pwned()>\\";
  const source = { product: "a.b", words: { symbols: evil } };
  const tsx = ejectViewToTsx({
    title: evil,
    params: { pick: { type: "select", default: evil, options: [{ value: evil, label: evil }] } },
    root: {
      type: "section",
      title: evil,
      children: [
        { type: "segmented", param: "pick", label: evil },
        { type: "stat", label: evil, value: { ...source, column: evil }, action: { type: "ask_draft", text: evil } },
        { type: "stat", label: evil, value: { ...source, column: evil }, action: { type: "set_param", param: "pick", value: evil } },
        { type: "table", source, columns: [{ column: evil, label: evil }] },
        { type: "repeat", source, template: { type: "card", title: evil, children: [{ type: "tick", value: { column: evil } }] } },
      ],
    },
  });
  const js = new Bun.Transpiler({ loader: "tsx", tsconfig: { compilerOptions: { jsx: "react", jsxFactory: "h" } } }).transformSync(tsx);
  let ran = 0;
  const made = new Set<unknown>();
  const parts = new Proxy({} as Record<string, unknown>, { get: (_, name) => String(name) });
  const h = (type: unknown, _props: unknown, ...children: unknown[]) => {
    made.add(type);
    for (const child of children) if (typeof child === "function") child({});
  };
  const body = js.replace(/import \{([^}]*)\} from "@taji\/plugin\/kit";/, "const {$1} = parts;").replace(/import .*;/, "").replace("export default", "return");
  const view = new Function("h", "parts", "pwned", "usePaneState", "definePlugin", body)(h, parts, () => ran++, (_: string, first: unknown) => [first, () => {}], (one: unknown) => one) as { panes: { Body: () => unknown }[] };
  view.panes[0]!.Body();
  expect([ran, [...made].filter((type) => /^[a-z]/.test(String(type)))]).toEqual([0, []]);
  expect(made).toContain("Section");
  expect(made.size).toBeGreaterThan(4);
});

// `engine/crates/taji-host/src/lint.rs`'s config for a pane: its declarations in the repo in place of the laid copies.
async function checked(files: string[]): Promise<string> {
  const pane = (name: string) => [join(REPO, `packages/plugin/pane/${name}.d.ts`)];
  const react = join(REPO, "plugins/node_modules/@types/react");
  const compilerOptions = {
    strict: true, noEmit: true, target: "es2024", lib: ["es2024", "dom", "dom.iterable"], types: [], jsx: "react-jsx", module: "preserve", moduleResolution: "bundler",
    noUnusedLocals: true, noUnusedParameters: true, skipLibCheck: true,
    paths: { "@taji/plugin": pane("plugin"), "@taji/plugin/kit": pane("kit"), "@taji/plugin/chart": pane("chart"), react: [join(react, "index.d.ts")], "react/jsx-runtime": [join(react, "jsx-runtime.d.ts")] },
  };
  writeFileSync(join(dir, "tsconfig.json"), JSON.stringify({ compilerOptions, files }));
  const run = Bun.spawn([join(REPO, "plugins/node_modules/.bin/tsc"), "-p", dir], { stdout: "pipe" });
  const [said, code] = await Promise.all([new Response(run.stdout).text(), run.exited]);
  return `${said}exit ${code}`;
}

test("tsc takes every ejected view as the kernel checks a pane", async () => {
  const files = Object.entries(VIEWS).map(([name, props]) => {
    writeFileSync(join(dir, `${name}.tsx`), ejectViewToTsx(props));
    return `${name}.tsx`;
  });
  expect(await checked(files)).toBe("exit 0");
}, 60_000);

test("tsc takes every release's pane", async () => {
  const made = join(REPO, "engine/crates/taji/tests/fixtures/made");
  const panes = readdirSync(made).map((release) => join(made, release, "pane/ui/plugin.tsx"));
  expect(panes.length).toBeGreaterThan(0);
  expect(await checked(panes)).toBe("exit 0");
}, 60_000);

test("the kernel's bundler makes one module of each reference view", async () => {
  const helper = readFileSync(join(REPO, "engine/crates/taji-host/src/pane.js"), "utf8");
  const runtime = ["react", "react/jsx-runtime", "react-dom", "@taji/plugin", "@taji/plugin/chart", "@taji/plugin/kit"];
  for (const name of ["UC1", "UC5", "UC6", "UC9", "UC11", "everything", "high"]) {
    const stdin = JSON.stringify({ files: { "ui/plugin.tsx": ejectViewToTsx(VIEWS[name]!) }, env: null, runtime });
    const run = Bun.spawn([process.execPath, "-e", helper], { stdin: new Blob([stdin]), stdout: "pipe" });
    const out = (await new Response(run.stdout).json()) as { bundle: { code: string } | null; errors: unknown[] };
    expect([name, out.errors]).toEqual([name, []]);
    expect(out.bundle!.code).toContain("definePlugin(");
  }
}, 30_000);

test("a figure or a word of any name is handed on as itself", () => {
  const words = Object.fromEntries([["__proto__", "x"], ['"x"', "x"]]);
  const tsx = ejectViewToTsx({ root: { type: "text", text: "{__proto__}", figures: Object.fromEntries([["__proto__", { value: { product: "a.b", words, column: "c" } }]]) } });
  expect(tsx).toContain('words: { ["__proto__"]: "x", "\\"x\\"": "x" }');
  expect(tsx).toContain('["__proto__"]: { value:');
  expect(() => new Bun.Transpiler({ loader: "tsx" }).transformSync(tsx)).not.toThrow();
});

test("a pane's pin is a word of each read it reaches that names no provider", () => {
  const read = (product: string, words?: Record<string, string>): ViewNode => ({ type: "table", source: { product, words } });
  const pinned = (...children: ViewNode[]) => ejectViewToTsx({ root: { type: "stack", children } }, "view", "yahoo").match(/\{ product: .*(?=;)/g);
  expect(pinned(read("bars", { symbols: "equity:SPY" }), read("news"), { type: "payoff", source: { product: "options/payoff" } })).toEqual([
    '{ product: "bars", words: { symbols: "equity:SPY", provider: "yahoo" } }',
    '{ product: "news", words: { provider: "yahoo" } }',
    '{ product: "options/payoff", words: { provider: "yahoo" } }',
  ]);
  expect(pinned(read("news", { provider: "fred" }), read("calc", { calc: "x = 1" }), read("a.b"))).toEqual(['{ product: "news", words: { provider: "fred" } }', '{ product: "calc", words: { calc: "x = 1" } }', '{ product: "a.b" }']);
});
