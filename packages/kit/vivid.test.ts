import { expect, test } from "bun:test";
import { mirror, oklchToLinearP3, srgbToOklch, vivid } from "./vivid";

/** The L, C, H a `vivid` result names. */
function parsed(css: string): [number, number, number] {
  const found = /^oklch\(([\d.]+) ([\d.]+) ([\d.]+)/.exec(css);
  if (!found) throw new Error(`not oklch: ${css}`);
  return [Number(found[1]), Number(found[2]), Number(found[3])];
}

const chromatic = ["#089981", "#f23645", "#d8b46a", "#f2a20d", "#22ab94", "#2979ff", "#ba68c8", "#00e5ff", "#ff5252", "#81c784", "#fbc02d", "#f48fb1", "#ff0000", "#0000ff", "#00ff00"];

test("sRGB red is OKLCH 0.628 0.258 29.2", () => {
  const [L, C, H] = srgbToOklch(255, 0, 0);
  expect(L).toBeCloseTo(0.62796, 4);
  expect(C).toBeCloseTo(0.25768, 4);
  expect(H).toBeCloseTo(29.23, 1);
});

test("greys come back as given, whatever the spelling", () => {
  for (const grey of ["#0f0f0f", "#dbdbdb", "#fff", "#000000", "#14120f", "rgb(15 15 15 / 48%)", "rgb(255, 255, 255)"]) expect(vivid(grey)).toBe(grey);
});

test("anything but a 3/6-digit hex or rgb() comes back as given", () => {
  for (const other of ["oklch(70% 0.2 150)", "color(display-p3 0 1 0)", "color-mix(in oklch, #089981 50%, transparent)", "var(--up)", "red", "#08998110", "transparent"])
    expect(vivid(other)).toBe(other);
});

test("lightness and hue are kept within 1e-3, chroma only grows", () => {
  for (const hex of chromatic) {
    const n = Number.parseInt(hex.length === 4 ? [...hex.slice(1)].map((c) => c + c).join("") : hex.slice(1), 16);
    const [L, C, H] = srgbToOklch(n >> 16, (n >> 8) & 255, n & 255);
    const [l, c, h] = parsed(vivid(hex));
    expect(Math.abs(l - L)).toBeLessThan(1e-3);
    expect(Math.min(Math.abs(h - H), 360 - Math.abs(h - H))).toBeLessThan(1e-3);
    expect(c).toBeGreaterThanOrEqual(C - 1e-5);
  }
});

test("rgb() is read as sRGB and keeps its alpha", () => {
  expect(parsed(vivid("rgb(8 153 129)"))).toEqual(parsed(vivid("#089981")));
  expect(parsed(vivid("rgb(8, 153, 129)"))).toEqual(parsed(vivid("#089981")));
  expect(vivid("rgb(34 171 148 / 20%)")).toMatch(/ \/ 20%\)$/);
  expect(parsed(vivid("rgb(34 171 148 / 20%)"))).toEqual(parsed(vivid("#22ab94")));
});

test("the output is inside Display-P3", () => {
  for (const hex of chromatic) for (const v of oklchToLinearP3(...parsed(vivid(hex)))) {
    expect(v).toBeGreaterThanOrEqual(-1e-4);
    expect(v).toBeLessThanOrEqual(1 + 1e-4);
  }
});

test("a channel is on P3's edge: a hair more chroma leaves the gamut", () => {
  for (const hex of chromatic) {
    const [L, C, H] = parsed(vivid(hex));
    const edge = oklchToLinearP3(L, C, H).some((v) => v < 1e-3 || v > 1 - 1e-3);
    const past = oklchToLinearP3(L, C + 1e-3, H).some((v) => v < -1e-6 || v > 1 + 1e-6);
    expect([hex, edge, past]).toEqual([hex, true, true]);
  }
});

test("mirror emits :root and :root:where(...) rules for every token that goes vivid in any root rule", () => {
  const css = mirror([
    {
      selector: ":root",
      media: [],
      declarations: {
        "color-scheme": "dark",
        "--accent": "#d8b46a",
        "--ground": "#0f0f0f",
        "--soft": "color-mix(in oklch, var(--accent) 14%, transparent)",
      },
    },
    {
      selector: ':root:where([data-accent="sky"])',
      media: [],
      declarations: {
        "--accent": "#8f6f1b",
        "--ground": "#ffffff",
      },
    },
    {
      selector: ".warm",
      media: [],
      declarations: { "--down": "#f23645" },
    },
    {
      selector: ":root .btn",
      media: [],
      declarations: { "--up": "#089981" },
    },
    {
      selector: ":where(:root)",
      media: [],
      declarations: { "--up": "#089981" },
    },
    {
      selector: ':root:where([data-accent="sky"]) .child',
      media: [],
      declarations: { "--up": "#089981" },
    },
  ]);
  expect(css).toBe(
    `@media (color-gamut: p3){:root{--accent:${vivid("#d8b46a")}}:root:where([data-accent="sky"]){--accent:${vivid("#8f6f1b")}}}`,
  );
});

test("mirror keeps grey and var() overrides for tokens in N and wraps media conditions", () => {
  const css = mirror([
    {
      selector: ":root",
      media: [],
      declarations: { "--up": " #34e8c6 ", "--ink": "#eceef8", "--ground": "#0f0f0f" },
    },
    {
      selector: ':root:where([data-accent="sky"])',
      media: [],
      declarations: { "--up": "#555555", "--ink": "#16162c", "--ground": "#ffffff" },
    },
    {
      selector: ":root",
      media: ["(prefers-contrast: more)"],
      declarations: { "--up": "var(--ink)", "--ink-3": "#8c8c8c" },
    },
    {
      selector: ':root:where([data-accent="sky"])',
      media: ["(prefers-contrast: more)", "(prefers-reduced-transparency: reduce)"],
      declarations: { "--up": "#007f6a" },
    },
  ]);
  expect(css).toBe(
    `@media (color-gamut: p3){` +
      `:root{--up:${vivid("#34e8c6")};--ink:#eceef8}` +
      `:root:where([data-accent="sky"]){--up:#555555;--ink:${vivid("#16162c")}}` +
      `@media (prefers-contrast: more){:root{--up:var(--ink)}}` +
      `@media (prefers-contrast: more){@media (prefers-reduced-transparency: reduce){:root:where([data-accent="sky"]){--up:${vivid("#007f6a")}}}}` +
      `}`,
  );
});

test("mirror omits accent pointer rules whose values stay var() everywhere", () => {
  const css = mirror([
    {
      selector: ":root",
      media: [],
      declarations: { "--accent-gold": "#d8b46a", "--accent-sky": "#8ec5e8", "--accent": "var(--accent-gold)" },
    },
    {
      selector: ':root:where([data-accent="sky"])',
      media: [],
      declarations: { "--accent-gold": "#8f6f1b", "--accent-sky": "#1f6fa8" },
    },
    {
      selector: ':root:where([data-accent="sky"])',
      media: [],
      declarations: { "--accent": "var(--accent-sky)" },
    },
  ]);
  expect(css).toBe(
    `@media (color-gamut: p3){` +
      `:root{--accent-gold:${vivid("#d8b46a")};--accent-sky:${vivid("#8ec5e8")}}` +
      `:root:where([data-accent="sky"]){--accent-gold:${vivid("#8f6f1b")};--accent-sky:${vivid("#1f6fa8")}}` +
      `}`,
  );
});

test("mirror returns empty CSS when no root token changes under vivid", () => {
  expect(
    mirror([
      { selector: ":root", media: [], declarations: { "--ground": "#0f0f0f", "--focus": "var(--accent)" } },
      { selector: ".warm", media: [], declarations: { "--down": "#f23645" } },
    ]),
  ).toBe("");
});
