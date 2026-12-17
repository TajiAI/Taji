// The computed `:root` of every scene, the kit's zero-diff gate: on a production build in Chrome at
// 1440×900, each scene once settled (fonts ready, document loaded and still, two frames, then the same dump twice 500 ms apart),
// every standard property by index of `getComputedStyle(document.documentElement)` and every `--*` name declared in
// any stylesheet rule (nested and `@property` rules included) or the root's inline style, each read by
// `getPropertyValue`. Rows `scene property value` after that header: `connections` in full, every other scene only
// where it differs from it, and `<scene> !scene settled` for each scene (`!error <first line>` for one that throws or
// never settles). A tab or newline in a value is written `\t`, `\n`.
//
//   bun run mock/app/rootdump.ts <out.tsv>
import { writeFileSync } from "node:fs";
import { chromium, type Browser } from "playwright-core";
import { HANG_MS, loaded, quiet } from "./play";
import { serveProd } from "./prod";
import { SCENES } from "./scenes";

const out = process.argv[2];
if (!out) throw new Error("usage: bun run mock/app/rootdump.ts <out.tsv>");
const BASE = "connections";
const PAGES = 4;
const TRIES = 20;
const GAP_MS = 500;

type Root = Map<string, string> | { error: string };

async function dump(browser: Browser, base: string, id: string): Promise<Root> {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.setDefaultTimeout(HANG_MS);
  try {
    await page.goto(`${base}?scene=${id}`, { waitUntil: "load" });
    await loaded(page);
    await quiet(page);
    const props = await page.evaluate(async ({ tries, gap }) => {
      await document.fonts.ready;
      const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const read = () => {
        const root = document.documentElement;
        const computed = getComputedStyle(root);
        const names = new Set<string>();
        for (let i = 0; i < computed.length; i++) names.add(computed[i]!);
        const custom = (style: CSSStyleDeclaration) => {
          for (let i = 0; i < style.length; i++) if (style[i]!.startsWith("--")) names.add(style[i]!);
        };
        const walk = (rules: CSSRuleList) => {
          for (const rule of rules) {
            if (rule instanceof CSSPropertyRule) names.add(rule.name);
            if ("style" in rule) custom((rule as CSSStyleRule).style);
            if ("cssRules" in rule) walk((rule as CSSGroupingRule).cssRules);
          }
        };
        for (const sheet of document.styleSheets) walk(sheet.cssRules);
        custom(root.style);
        return [...names].sort().map((name) => [name, computed.getPropertyValue(name)] as [string, string]);
      };
      await frames();
      // The sleep stays: stability over GAP is what it measures. Settled is also the same dump twice, GAP apart: a lazy stylesheet or a measured inline property lands late.
      let last = JSON.stringify(read());
      for (let i = 0; i < tries; i++) {
        await new Promise((done) => setTimeout(done, gap));
        await frames();
        const now = JSON.stringify(read());
        if (now === last) return JSON.parse(now) as [string, string][];
        last = now;
      }
      throw new Error(`no two dumps ${gap} ms apart agreed in ${tries} tries`);
    }, { tries: TRIES, gap: GAP_MS });
    return new Map(props);
  } catch (e) {
    return { error: String(e instanceof Error ? e.message : e).split("\n")[0]! };
  } finally {
    await page.close();
  }
}

const clean = (value: string) => value.replaceAll("\\", "\\\\").replaceAll("\t", "\\t").replaceAll("\n", "\\n");

const { base, close } = await serveProd();
const browser = await chromium.launch({ channel: "chrome", headless: true });
const roots = new Map<string, Root>();
try {
  const queue = SCENES.map((scene) => scene.id);
  await Promise.all(
    Array.from({ length: PAGES }, async () => {
      for (let id = queue.shift(); id !== undefined; id = queue.shift()) roots.set(id, await dump(browser, base, id));
    }),
  );
} finally {
  await browser.close();
  await close();
}
const full = roots.get(BASE);
if (!(full instanceof Map)) throw new Error(`${BASE} did not settle: ${JSON.stringify(full)}`);
const rows = ["scene\tproperty\tvalue"];
for (const { id } of SCENES) {
  const root = roots.get(id)!;
  if (!(root instanceof Map)) {
    rows.push(`${id}\t!error\t${clean(root.error)}`);
    continue;
  }
  rows.push(`${id}\t!scene\tsettled`);
  const names = [...new Set([...full.keys(), ...root.keys()])].sort();
  for (const name of names) {
    const value = root.get(name) ?? "";
    if (id === BASE || value !== (full.get(name) ?? "")) rows.push(`${id}\t${name}\t${clean(value)}`);
  }
}
writeFileSync(out, `${rows.join("\n")}\n`);
console.log(`${SCENES.length} scenes, ${rows.length} rows, ${[...roots.values()].filter((r) => !(r instanceof Map)).length} errors: ${out}`);
