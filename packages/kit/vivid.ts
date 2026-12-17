// An sRGB colour as the most saturated Display-P3 one of the same lightness and hue, for wide-gamut screens.

/** Chroma below which a colour is a grey and stays as it is. */
const GREY = 0.04;
/** Slack for a channel at the gamut's edge: float error, not colour. */
const EDGE = 1e-6;

const HEX = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i;
const RGB = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)\s*(?:[,/]\s*([\d.]+%?)\s*)?\)$/i;

const linear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);

/** Channels 0–255 (sRGB) as OKLCH: lightness 0–1, chroma, hue in degrees. */
export function srgbToOklch(r: number, g: number, b: number): [number, number, number] {
  const [lr, lg, lb] = [r, g, b].map((v) => linear(v / 255)) as [number, number, number];
  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const k = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const hue = (Math.atan2(k, a) * 180) / Math.PI;
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, Math.hypot(a, k), hue < 0 ? hue + 360 : hue];
}

/** OKLCH (hue in degrees) as linear Display-P3 channels, unclamped. */
export function oklchToLinearP3(L: number, C: number, H: number): [number, number, number] {
  const a = C * Math.cos((H * Math.PI) / 180);
  const k = C * Math.sin((H * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * k) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * k) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * k) ** 3;
  const r = 4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
  const g = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
  const b = -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s;
  return [0.8224621 * r + 0.177538 * g, 0.0331941 * r + 0.9668058 * g, 0.0170827 * r + 0.0723974 * g + 0.9105199 * b];
}

const inside = (L: number, C: number, H: number) => oklchToLinearP3(L, C, H).every((v) => v >= -EDGE && v <= 1 + EDGE);

const made = new Map<string, string>();

/** `css` (a 3- or 6-digit hex, or `rgb()`) at the largest chroma inside Display-P3 for its lightness and hue; anything else, and greys, as given. */
export function vivid(css: string): string {
  const kept = made.get(css);
  if (kept !== undefined) return kept;
  const out = edge(css);
  made.set(css, out);
  return out;
}

function edge(css: string): string {
  const value = css.trim();
  let rgb: number[];
  let alpha = "";
  const hex = HEX.exec(value)?.[1];
  if (hex) {
    const full = hex.length === 3 ? [...hex].map((c) => c + c).join("") : hex;
    rgb = [0, 2, 4].map((at) => Number.parseInt(full.slice(at, at + 2), 16));
  } else {
    const found = RGB.exec(value);
    if (!found) return css;
    rgb = [found[1]!, found[2]!, found[3]!].map(Number);
    alpha = found[4] ? ` / ${found[4]}` : "";
  }
  const [L, C, H] = srgbToOklch(rgb[0]!, rgb[1]!, rgb[2]!);
  if (C < GREY) return css;
  let [lo, hi] = [C, 0.5];
  for (let n = 0; n < 40; n++) {
    const mid = (lo + hi) / 2;
    if (inside(L, mid, H)) lo = mid;
    else hi = mid;
  }
  return `oklch(${L.toFixed(5)} ${(Math.floor(lo * 1e5) / 1e5).toFixed(5)} ${H.toFixed(3)}${alpha})`;
}

const ROOT = /^:root(?::where\((?:[^()]|\([^()]*\))*\))?$/;

export interface TokenRule {
  selector: string;
  media: readonly string[];
  declarations: Record<string, string>;
}

/** Mirrored `@media (color-gamut: p3)` CSS for every `:root` and `:root:where(...)` rule whose tokens can go vivid. */
export function mirror(rules: readonly TokenRule[]): string {
  const roots = rules.filter((r) => ROOT.test(r.selector.trim()));
  const names = new Set<string>();
  for (const rule of roots) {
    for (const [name, raw] of Object.entries(rule.declarations)) {
      const value = raw.trim();
      if (name.startsWith("--") && vivid(value) !== value) names.add(name);
    }
  }
  if (names.size === 0) return "";
  const blocks: string[] = [];
  for (const rule of roots) {
    const decls: string[] = [];
    for (const [name, raw] of Object.entries(rule.declarations)) {
      if (names.has(name)) decls.push(`${name}:${vivid(raw.trim())}`);
    }
    if (decls.length === 0) continue;
    let block = `${rule.selector.trim()}{${decls.join(";")}}`;
    for (let i = rule.media.length - 1; i >= 0; i--) {
      const cond = rule.media[i]!.trim();
      if (cond) block = `@media ${cond}{${block}}`;
    }
    blocks.push(block);
  }
  return `@media (color-gamut: p3){${blocks.join("")}}`;
}
