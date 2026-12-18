import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { HATCH_ALPHA } from "@taji/plugin/layer/stock/ramp";

const tokens = readFileSync(new URL(import.meta.resolve("@taji/kit/tokens.css")), "utf8");
const base = readFileSync(new URL(import.meta.resolve("@taji/kit/base.css")), "utf8");
const liquikit = readFileSync(new URL(import.meta.resolve("@taji/kit/liquikit/liquikit.css")), "utf8");
const chart = readFileSync(new URL("../../plugins/chart/ui/chart.css", import.meta.url), "utf8");
const alert = readFileSync(new URL("../../plugins/chart/ui/alert.css", import.meta.url), "utf8");
const frame = readFileSync(new URL("./shell/frame.css", import.meta.url), "utf8");
const table = readFileSync(new URL(import.meta.resolve("@taji/kit/table/table.css")), "utf8");
const confirm = readFileSync(new URL(import.meta.resolve("@taji/kit/trade/confirm.css")), "utf8");

/** The body of the first `selector{…}` in `css`, nested blocks kept. */
function rule(css: string, selector: string): string {
  const open = css.indexOf(`${selector}{`) + selector.length;
  if (open < selector.length) throw new Error(`no ${selector}{…}`);
  for (let i = open, depth = 0; i < css.length; i++) {
    if (css[i] === "{") depth++;
    else if (css[i] === "}" && --depth === 0) return css.slice(open + 1, i);
  }
  throw new Error(`${selector}{ is not closed`);
}

const decls = (body: string) => new Map([...body.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1]!, m[2]!.trim()]));

// The tokens at rest, and prefers-contrast: more's rule over them.
const root = decls(rule(tokens, ":root"));
const moreOwn = decls(rule(rule(tokens, "@media (prefers-contrast: more)"), ":root"));
const more = new Map([...root, ...moreOwn]);

// The four accents: gold is `:root`'s pointers, each other repoints them in its own `data-accent` rule.
const ACCENTS = ["gold", "sky", "iris", "graphite"] as const;
type Accent = (typeof ACCENTS)[number];
const accentOwn = Object.fromEntries(
  ACCENTS.map((accent) => [accent, accent === "gold" ? new Map<string, string>() : decls(rule(tokens, `:root:where([data-accent="${accent}"])`))]),
) as Record<Accent, Map<string, string>>;
const looks = (accent: Accent) => new Map([...root, ...accentOwn[accent]]);

/** A token's value, a bare `var()` followed one level. */
function value(name: string, tokens = root): string {
  const raw = tokens.get(name);
  if (raw === undefined) throw new Error(`${name} is not a token`);
  const to = raw.match(/^var\((--[\w-]+)\)$/)?.[1];
  return to ? (tokens.get(to) ?? raw) : raw;
}

/** A rule's property in `css` (chart.css unless named), as the token it names. */
function token(selector: string, prop: string, css = chart): string {
  const body = css.match(new RegExp(`(?:^|\\})\\s*${selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{([^}]*)\\}`, "m"))?.[1] ?? "";
  const name = body.match(new RegExp(`(?:^|[;\\s])${prop}:var\\((--[\\w-]+)\\)`))?.[1];
  if (!name) throw new Error(`${selector} has no ${prop}:var(...)`);
  return name;
}

function luminance(color: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(color.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}

function hexOf(name: string, tokens = root): string {
  const v = value(name, tokens);
  if (!/^#[0-9a-f]{6}$/i.test(v)) throw new Error(`${name} is not a hex token: ${v}`);
  return v;
}

const rgbHex = (r: number, g: number, b: number) => `#${[r, g, b].map((c) => c.toString(16).padStart(2, "0")).join("")}`;

/** An `rgb(r g b / a%)` token's colour and alpha. */
function alphaOf(name: string): { color: string; alpha: number } {
  const m = value(name).match(/^rgb\((\d+)\s+(\d+)\s+(\d+)\s*\/\s*(\d+(?:\.\d+)?)%\)$/);
  if (!m) throw new Error(`${name} is not rgb(r g b / a%)`);
  return { color: rgbHex(Number(m[1]), Number(m[2]), Number(m[3])), alpha: Number(m[4]) / 100 };
}

function ratio(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

const contrast = (ink: string, fill: string) => ratio(hexOf(ink), hexOf(fill));

// A fact is --ink-2, held where it rests (the panels, Taji glass, menus) and on the hover and pressed fills under it; a
// hint, --ink-3, where it rests: the page's grounds, the cards and Taji glass.
const pairs: [string, string][] = [
  ...["--ground", "--surface-1", "--surface-2", "--surface-3", "--surface-card", "--menu-bg", "--composer"].map((fill): [string, string] => ["--ink", fill]),
  ...["--ground", "--surface-1", "--surface-2", "--surface-3", "--surface-card", "--menu-bg", "--glass-tint", "--composer"].map((fill): [string, string] => ["--ink-2", fill]),
  ...["--ground", "--gutter", "--surface-1", "--surface-2", "--surface-3", "--surface-card", "--menu-bg", "--composer", "--glass-tint"].map((fill): [string, string] => ["--ink-3", fill]),
  ["--up", "--surface-1"],
  ["--down", "--surface-1"],
  ...["--surface-1", "--menu-bg", "--glass-tint"].map((fill): [string, string] => ["--money", fill]),
  [token(".xtag", "color"), token(".xtag", "background")],
  [token(".lasttag.u", "color"), token(".lasttag.u", "background")],
  [token(".lasttag.d", "color"), token(".lasttag.d", "background")],
  [token(".al-menu .al-row[data-checked] .al-sub", "color", alert), token(".al-menu .al-row[data-checked]", "background", alert)],
  [token(".tip", "color", base), token(".tip", "background", base)],
  [token(".tip kbd", "color", base), token(".tip kbd", "background", base)],
  [token(".sr-scale", "color"), token(".sr-scale", "background")],
  [token('.gd-day[data-mark="within"]', "color", frame), token('.gd-day[data-mark="within"]', "background", frame)],
];

for (const [ink, fill] of pairs) {
  test(`${ink} on ${fill} reads at WCAG 4.5:1`, () => {
    const value = contrast(ink, fill);
    console.log(`${ink} on ${fill}: ${value.toFixed(2)}`);
    expect(value).toBeGreaterThanOrEqual(4.5);
  });
}

test("each accent points --accent at its own", () => {
  expect(root.get("--accent")).toBe("var(--accent-gold)");
  for (const accent of ACCENTS.filter((a) => a !== "gold")) expect([...accentOwn[accent]]).toEqual([["--accent", `var(--accent-${accent})`]]);
});

// Per accent: its label on its fill, its line as the focus ring on every ground and as a link's words.
for (const accent of ACCENTS) {
  const tokens = looks(accent);
  const floors: [string, string, number][] = [
    ["--on-accent", "--accent", 4.5],
    ["--accent", "--surface-1", 4.5],
  ];
  for (const [ink, fill, floor] of floors) {
    test(`${accent}: ${ink} on ${fill} reads at ${floor}:1`, () => {
      const value = ratio(hexOf(ink, tokens), hexOf(fill, tokens));
      console.log(`${accent}: ${ink} on ${fill}: ${value.toFixed(2)}`);
      expect(value).toBeGreaterThanOrEqual(floor);
    });
  }
  // The ring as drawn: `--focus-ring` is the accent, at the alpha its color-mix gives it, over each ground.
  const ringAlpha = Number(tokens.get("--focus-ring")!.match(/(\d+)%,\s*transparent/)?.[1] ?? 100) / 100;
  for (const fill of ["--ground", "--surface-1", "--surface-2", "--surface-3", "--gutter", "--menu-bg", "--glass-tint", "--composer"]) {
    test(`${accent}: --focus-ring on ${fill} reads at 3:1`, () => {
      const under = hexOf(fill, tokens);
      expect(ratio(over(hexOf("--accent", tokens), under, ringAlpha), under)).toBeGreaterThanOrEqual(3);
    });
  }
}

test("no chart tag wears the accent", () => {
  expect(token(".xtag", "background")).not.toBe("--accent");
});

test("order-line labels and their axis tags are the axis tags' size", () => {
  for (const selector of [".orderline .lb", ".alertline .tag", ".orders .tag"]) expect(token(selector, "font-size")).toBe(token(".xtag", "font-size"));
});

/** `top` at `alpha` over `under`, composited in sRGB as the browser does. */
function over(top: string, under: string, alpha: number): string {
  const channel = (color: string, i: number) => parseInt(color.slice(i, i + 2), 16);
  return `#${[1, 3, 5].map((i) => Math.round(alpha * channel(top, i) + (1 - alpha) * channel(under, i)).toString(16).padStart(2, "0")).join("")}`;
}

/** CSS Color 4 OKLCH (`L` 0–1, `C`, `H` deg) to sRGB hex. */
function oklchToHex(L: number, C: number, H: number): string {
  const a = C * Math.cos((H * Math.PI) / 180);
  const b = C * Math.sin((H * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.2914855480 * b) ** 3;
  const linear = [
    +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
  ];
  const byte = (v: number) => Math.round(Math.max(0, Math.min(1, v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055)) * 255);
  return `#${linear.map((v) => byte(v).toString(16).padStart(2, "0")).join("")}`;
}

/** The field's corner stops, each held on its own: an oklch() stop as drawn, an rgb(r g b / a%) one over --gutter. */
function fieldStops(): string[] {
  const field = value("--field");
  const stops = [
    ...[...field.matchAll(/oklch\(([\d.]+)\s+([\d.]+)\s+([\d.]+)\)/g)].map((m) => oklchToHex(Number(m[1]), Number(m[2]), Number(m[3]))),
    ...[...field.matchAll(/rgb\((\d+)\s+(\d+)\s+(\d+)\s*\/\s*(\d+(?:\.\d+)?)%\)/g)].map((m) =>
      over(rgbHex(Number(m[1]), Number(m[2]), Number(m[3])), hexOf("--gutter"), Number(m[4]) / 100)),
  ];
  if (stops.length === 0) throw new Error("--field has no corner stops");
  return stops;
}

// A float (packages/kit/ui/Float.tsx, and the link sheet's `SHEET_GLASS`): its --float-body over the blurred plot and
// over each of the field's corners. The blur spreads a mark: the plot's brightest backdrop is a mark at COVER over the
// plot's ground (the README shot's #1e4d4f, about 30% --up). The worst mark is the one farthest from the ground, white.
// An Alert's destructive act and a confirm's Sell are --down-ink on the pill (alert.css: --wash at PILL over the body),
// held at rest, not at the hover's 13%. Over a solid mark the ratio is logged, not held.
const COVER = 0.3;
const PILL = 0.08;
const body = alphaOf("--float-body");
const floatMarks: [string, string][] = [
  ...["--up", "--down", "--ink-white"].map((name): [string, string] => [name, hexOf(name)]),
  ...ACCENTS.map((accent): [string, string] => [`--accent (${accent})`, hexOf("--accent", looks(accent))]),
];
const floatUnder: [string, string][] = [
  ...floatMarks.map(([mark, color]): [string, string] => [`${mark} at ${COVER} over the plot`, over(color, hexOf("--ground"), COVER)]),
  ...fieldStops().map((stop): [string, string] => [`the field's corner ${stop}`, stop]),
];
for (const ink of ["--ink", "--ink-2"]) {
  for (const [label, color] of floatUnder) {
    test(`${ink} on a float over ${label} reads at 4.5:1`, () => {
      const value = ratio(hexOf(ink), over(body.color, color, body.alpha));
      console.log(`${ink} on a float over ${label}: ${value.toFixed(2)}`);
      expect(value).toBeGreaterThanOrEqual(4.5);
    });
  }
  test(`${ink} on a float over a solid mark (logged)`, () => {
    for (const [mark, color] of floatMarks) console.log(`${ink} on a float over solid ${mark}: ${ratio(hexOf(ink), over(body.color, color, body.alpha)).toFixed(2)}`);
  });
}
for (const [label, color] of floatUnder) {
  test(`--down-ink on an Alert's pill over ${label} reads at 4.5:1`, () => {
    const pill = over(alphaOf("--wash").color, over(body.color, color, body.alpha), PILL);
    const value = ratio(hexOf("--down-ink"), pill);
    console.log(`--down-ink on an Alert's pill over ${label}: ${value.toFixed(2)}`);
    expect(value).toBeGreaterThanOrEqual(4.5);
  });
}

// Frame glass (`--panel-glass` on .fr-top, .tl-dock, .agent:not(.float)) composited over each of the field's corners.
const glass = alphaOf("--panel-glass");
for (const ink of ["--ink", "--ink-2"]) {
  for (const stop of fieldStops()) {
    test(`${ink} on frame glass (--panel-glass) over the field's corner ${stop} reads at 4.5:1`, () => {
      const composited = over(glass.color, stop, glass.alpha);
      const value = ratio(hexOf(ink), composited);
      console.log(`${ink} on frame glass (${glass.color} @ ${glass.alpha}) over ${stop} -> ${composited}: ${value.toFixed(2)}`);
      expect(value).toBeGreaterThanOrEqual(4.5);
    });
  }
}

// Frame glass that can lie over a pane's marks (.tl-dock over the plot, the narrow drawer's .side): --panel-dim's
// tint under the wash, both over a solid --up, --down, --accent.
const dim = Number(tokens.match(/--panel-dim:\s*color-mix\(in srgb, var\(--glass-tint\) (\d+)%, transparent\)/)![1]) / 100;
const paneMarks: [string, string][] = [
  ...["--up", "--down"].map((name): [string, string] => [name, hexOf(name)]),
  ...ACCENTS.map((accent): [string, string] => [`--accent (${accent})`, hexOf("--accent", looks(accent))]),
];
for (const ink of ["--ink", "--ink-2"]) {
  for (const [mark, color] of paneMarks) {
    test(`${ink} on frame glass dimmed by --panel-dim over ${mark} reads at 4.5:1`, () => {
      const composited = over(glass.color, over(hexOf("--glass-tint"), color, dim), glass.alpha);
      const value = ratio(hexOf(ink), composited);
      console.log(`${ink} on dimmed frame glass over ${mark}: ${value.toFixed(2)}`);
      expect(value).toBeGreaterThanOrEqual(4.5);
    });
  }
}

// .confirm-go's label is liquikit's danger ink, and .act--danger's (a Sell's too) is --down (--down-ink in an Alert), never white:
// white on --down fails 4.5:1.
const dangerInk = liquikit.match(/\[data-glass-theme="dark"\][\s\S]*?--glass-ui-danger-ink:\s*(#[0-9a-f]{6})/i)?.[1];
test("white on --down fails 4.5:1", () => {
  const whiteOnDown = contrast("--ink-white", "--down");
  console.log(`--ink-white on --down: ${whiteOnDown.toFixed(2)}`);
  expect(whiteOnDown).toBeLessThan(4.5);
});
test(".confirm-go uses --glass-ui-danger-ink at 4.5:1 on --glass-tint and .act--danger stays off white-on-down", () => {
  expect(token(".confirm-go .glass-ui-button__label", "color", base)).toBe("--glass-ui-danger-ink");
  expect(dangerInk).toBeDefined();
  const ratioOnTint = ratio(dangerInk!, hexOf("--glass-tint"));
  console.log(`--glass-ui-danger-ink (${dangerInk}) on --glass-tint: ${ratioOnTint.toFixed(2)}`);
  expect(ratioOnTint).toBeGreaterThanOrEqual(4.5);
  expect(base).not.toMatch(/\.act--danger\b[^}]*--ink-white/);
});

// --ink-2 on fills no hex token holds: a lit menu row (`--wash` over Taji glass or a menu).
const wash = alphaOf("--wash");
for (const [where, fill] of [["a lit menu row on Taji glass", "--glass-tint"], ["a lit menu row on a menu", "--menu-bg"]] as const) {
  test(`--ink-2 on ${where} reads at WCAG 4.5:1`, () => {
    const lit = over(wash.color, hexOf(fill), wash.alpha);
    const value = ratio(hexOf("--ink-2"), lit);
    console.log(`--ink-2 on ${where} (${lit}): ${value.toFixed(2)}`);
    expect(value).toBeGreaterThanOrEqual(4.5);
  });
}

// The frame's own grounds under words: the floating conversation's footer, Taji glass's body made solid so the
// transcript does not read through the composer, and a pane seen through the drop preview's accent tint. The composer's
// box is --composer, held with the pairs above: its field's words in --ink, its placeholder and resting Send in --ink-2.
const grip = Number(tokens.match(/--accent-grip:\s*color-mix\(in srgb, var\(--accent\) (\d+)%, transparent\)/)![1]) / 100;
const grounds: [string, string][] = [
  ["the floating conversation's footer", hexOf("--glass-tint")],
  ...ACCENTS.map((accent): [string, string] => [`a pane under the ${accent} drop preview`, over(hexOf("--accent", looks(accent)), hexOf("--surface-1"), grip)]),
];
for (const ink of ["--ink", "--ink-2"]) {
  for (const [where, fill] of grounds) {
    test(`${ink} on ${where} (${fill}) reads at WCAG 4.5:1`, () => {
      const value = ratio(hexOf(ink), fill);
      console.log(`${ink} on ${where}: ${value.toFixed(2)}`);
      expect(value).toBeGreaterThanOrEqual(4.5);
    });
  }
}

// A scrollbar's thumb is a graphic: 3:1 on the panels, Taji glass and the menus it scrolls.
for (const fill of ["--surface-1", "--glass-tint", "--menu-bg"]) {
  test(`--scrollbar-thumb on ${fill} reads at 3:1`, () => {
    const value = contrast("--scrollbar-thumb", fill);
    console.log(`--scrollbar-thumb on ${fill}: ${value.toFixed(2)}`);
    expect(value).toBeGreaterThanOrEqual(3);
  });
}

// prefers-contrast: more raises the hint ink to a fact's 4.5:1 and the thumb with it; --ink-2 meets it at rest.
const raised: [string, string, number][] = [
  ...["--surface-1", "--glass-tint", "--menu-bg"].map((fill): [string, string, number] => ["--ink-3", fill, 4.5]),
  ...["--surface-1", "--glass-tint", "--menu-bg", "--surface-2"].map((fill): [string, string, number] => ["--scrollbar-thumb", fill, 3]),
];
for (const [ink, fill, floor] of raised) {
  test(`under prefers-contrast: more, ${ink} on ${fill} reads at ${floor}:1`, () => {
    const value = ratio(hexOf(ink, more), hexOf(fill, more));
    console.log(`more: ${ink} on ${fill}: ${value.toFixed(2)}`);
    expect(value).toBeGreaterThanOrEqual(floor);
  });
}

test("each colour prefers-contrast: more sets raises its ratio on --surface-1", () => {
  const names = [...moreOwn.keys()].filter((name) => /^#[0-9a-f]{6}$/i.test(value(name, more)));
  expect(names.length).toBeGreaterThan(0);
  const ground = hexOf("--surface-1");
  for (const name of names) expect(ratio(hexOf(name, more), ground)).toBeGreaterThan(ratio(hexOf(name), ground));
});

test("prefers-contrast: more strengthens the hairlines and the well's rim", () => {
  expect(moreOwn.get("--line")).toBe("var(--line-strong)");
  expect(moreOwn.has("--rim-well")).toBe(true);
});

// The warm pages (packages/kit/warm.css) redeclare the quiet inks and the hairline, so they raise them on their own.
const warm = readFileSync(new URL(import.meta.resolve("@taji/kit/warm.css")), "utf8");
const warmAt = (block: string) => new Map([...block.matchAll(/(--[\w-]+):\s*(#[0-9a-f]{6})\b/gi)].map((m) => [m[1]!, m[2]!]));
const warmRest = warmAt(warm.replace(/@media[\s\S]*$/, ""));
const warmMore = warmAt(warm.match(/@media \(prefers-contrast: more\)\{ \.warm\{([^}]*)\} \}/)?.[1] ?? "");
for (const ink of ["--ink-2", "--ink-3"]) {
  test(`under prefers-contrast: more, the warm pages' ${ink} reads higher on their ground`, () => {
    const [rest, raised] = [warmRest, warmMore].map((at) => ratio(at.get(ink) ?? "#000000", warmRest.get("--ground")!));
    console.log(`warm ${ink} on --ground: ${rest.toFixed(2)} at rest, ${raised.toFixed(2)} under more`);
    expect(raised).toBeGreaterThan(rest);
    expect(raised).toBeGreaterThanOrEqual(7);
  });
}
test("under prefers-contrast: more, the warm pages' hairline is their strong one", () => {
  expect(warm).toMatch(/@media \(prefers-contrast: more\)\{ \.warm\{[^}]*--line: var\(--line-strong\)/);
});

test("base.css holds no .glass-ui-segmented rules and tokens.css drops --seg-thumb, --seg-thumb-lit and --seg-thumb-live", () => {
  const base = readFileSync(new URL(import.meta.resolve("@taji/kit/base.css")), "utf8");
  expect(base).not.toContain(".glass-ui-segmented");
  expect(tokens).not.toContain("--seg-thumb:");
  expect(tokens).not.toContain("--seg-thumb-lit:");
  expect(tokens).not.toContain("--seg-thumb-live:");
});

// An order's axis tag: its words take the line's `--c-ink` on the line's `--c`, each hue's pair at 4.5:1 in every accent.
test("an order's axis tag reads its hue's ink at 4.5:1 in every accent", () => {
  expect(token(".orders .tag", "color")).toBe("--c-ink");
  const hues = [...chart.matchAll(/\.orders \.o-[^{}]*\{--c:var\((--[\w-]+)\);--c-ink:var\((--[\w-]+)\)\}/g)].map((m) => [m[2]!, m[1]!] as const);
  expect(new Set(hues.map(([, fill]) => fill))).toEqual(new Set(["--accent", "--up", "--down"]));
  for (const accent of ACCENTS) for (const [ink, fill] of hues) expect(`${accent} ${ink} on ${fill} ${ratio(hexOf(ink, looks(accent)), hexOf(fill, looks(accent))) >= 4.5}`).toBe(`${accent} ${ink} on ${fill} true`);
});

// --up and --down are bright: words on a solid fill of either are --ink-on-mark, in every sheet.
test("a solid --up or --down fill carries --ink-on-mark", () => {
  const { Glob } = Bun;
  const root = fileURLToPath(new URL("../../", import.meta.url));
  const sheets = ["packages/kit/**/*.css", "plugins/*/ui/**/*.css", "ui/src/**/*.css"].flatMap((pattern) => [...new Glob(pattern).scanSync(root)]);
  const rules = sheets.flatMap((path) => [...readFileSync(join(root, path), "utf8").matchAll(/([^{}]+)\{([^{}]*background:var\(--(?:up|down)\)[^{}]*)\}/g)].map((m) => ({ path, selector: m[1]!.trim(), body: m[2]! })));
  expect(rules.length).toBeGreaterThan(4);
  for (const { path, selector, body } of rules) {
    const ink = body.match(/(?:^|;)color:var\((--[\w-]+)\)/)?.[1];
    if (ink) expect(`${path} ${selector} ${ink}`).toBe(`${path} ${selector} --ink-on-mark`);
  }
  for (const mark of ["--up", "--down"]) expect(contrast("--ink-on-mark", mark)).toBeGreaterThanOrEqual(4.5);
});

// The forming bar's countdown under a last-price tag is its ink faded by its opacity, over the tag's --up or --down.
test("a last-price tag's countdown reads at 4.5:1 on --up and --down", () => {
  const faded = Number(chart.match(/\.lasttag \.left\{[^}]*opacity:([\d.]+)/)?.[1] ?? 1);
  for (const mark of ["--up", "--down"]) expect(ratio(over(hexOf("--ink-on-mark"), hexOf(mark), faded), hexOf(mark)), mark).toBeGreaterThanOrEqual(4.5);
});

// Over a raster layer the legend's rows sit on --ground mixed with the heatmap, whose brightest cell is white.
test("over a raster, the legend's inks read at 4.5:1 on their backing over a white cell", () => {
  const backing = Number(chart.match(/\.chart\[data-raster\] \.legend [^{]*\{[^}]*background:color-mix\(in srgb,var\(--ground\) (\d+)%,transparent\)/)?.[1] ?? 0) / 100;
  for (const ink of ["--up", "--down", "--ink", "--ink-2"]) expect(ratio(hexOf(ink), over(hexOf("--ground"), "#ffffff", backing)), ink).toBeGreaterThanOrEqual(4.5);
});

// The phone's confirm sheet (--menu-bg) draws its danger act's words over --control.
test("the phone confirm's danger act reads at 4.5:1 on its control over the sheet", () => {
  const { color, alpha } = alphaOf("--control");
  expect(ratio(hexOf(token(".cf-foot .act--danger", "--lit", confirm)), over(color, hexOf("--menu-bg"), alpha))).toBeGreaterThanOrEqual(4.5);
});

// A fact is --ink-2: base.css's classes and key hint, which carry words everywhere, never wear --ink-3.
test("base.css sets no text colour to --ink-3", () => {
  const stripped = base.replace(/\/\*[\s\S]*?\*\//g, "");
  expect(stripped.match(/[^{}]+\{[^{}]*(?:^|[;{\s])color:\s*var\(--ink-3\)[^{}]*\}/g) ?? []).toEqual([]);
});

// A row's detail line is the only place its counts are said: a fact, dense or not, on every ground a table rests on.
test("a table row's detail line reads at 4.5:1", () => {
  for (const selector of [".tbl:not(.dense) tr.detail td", ".tbl.dense tr.detail td"])
    for (const fill of ["--ground", "--surface-1", "--surface-2", "--surface-card"]) expect(`${selector} on ${fill} ${contrast(token(selector, "color", table), fill) >= 4.5}`).toBe(`${selector} on ${fill} true`);
});

// A menu row's keyboard focus is the ring, drawn inside the row (3:1 on --menu-bg and Taji glass, held per accent above), not a 1.3:1 wash.
test("a menu row shows keyboard focus as an inset ring", () => {
  expect(rule(base, ".tb-item")).not.toMatch(/outline:\s*none/);
  expect(rule(base, ".tb-item:focus-visible")).toMatch(/outline:[^;]*var\(--focus-ring\)/);
});

// Small marks and words in the quiet inks: the ? disc and the off switch's track are graphics (3:1), a panel row's act is words (4.5:1).
const small: [string, string, number][] = [
  ...["--menu-bg", "--surface-1", "--surface-2"].flatMap((fill): [string, string, number][] => [["--help-disc", fill, 3], ["--ink-hint", fill, 3], ["--ink-act", fill, 4.5]]),
];
for (const [ink, fill, floor] of small) {
  test(`${ink} on ${fill} reads at ${floor}:1`, () => {
    const value = contrast(ink, fill);
    console.log(`${ink} on ${fill}: ${value.toFixed(2)}`);
    expect(value).toBeGreaterThanOrEqual(floor);
  });
}

// prefers-contrast: more draws a focused field's rim in --ink-2: 2px for a well, the same colour for liquikit's field outline.
test("under prefers-contrast: more, a focused field's rim is --ink-2 at 3:1", () => {
  expect(moreOwn.get("--field-focus")).toBe("var(--ink-2)");
  expect(more.get("--rim-focus")).toMatch(/var\(--field-focus\)/);
  expect(base).toMatch(/\.glass-ui-search:has\(:focus-visible\)>\.glass-pane\)\{outline:1px solid var\(--field-focus\)/);
  for (const fill of ["--surface-1", "--surface-2", "--menu-bg", "--glass-tint"]) expect(ratio(hexOf("--field-focus", more), hexOf(fill, more))).toBeGreaterThanOrEqual(3);
});

test("a Cancelled order reads --ink-2 and --order-cancelled is gone (amber is not Cancelled)", () => {
  const trading = readFileSync(new URL("../../plugins/book/ui/trading.css", import.meta.url), "utf8");
  expect(trading).toContain('.tp-status[data-status="cancelled"]{color:var(--ink-2)}');
  expect(root.has("--order-cancelled")).toBe(false);
});

// The not-recorded hatch is --ink-3 at HATCH_ALPHA (render.ts's rasterMaterial): a mark the plot's reader must tell from empty.
test("the heatmap's not-recorded hatch reads at 3:1 on --ground", () => {
  const value = ratio(over(hexOf("--ink-3"), hexOf("--ground"), HATCH_ALPHA), hexOf("--ground"));
  console.log(`the hatch (--ink-3 at ${HATCH_ALPHA}) on --ground: ${value.toFixed(2)}`);
  expect(value).toBeGreaterThanOrEqual(3);
});
