import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';

// The app's tokens, then the site's `:root`, which maps Infima's variables onto them.
const read = (url: string) => fs.readFileSync(new URL(url, import.meta.url), 'utf8');
const root = (css: string) => {
  const body = css.replace(/\/\*[\s\S]*?\*\//g, '').match(/:root\s*\{([^}]*)\}/)?.[1];
  if (body === undefined) throw new Error('no :root block');
  return [...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()] as const);
};
const tokens = new Map([...root(read('../../packages/kit/tokens.css')), ...root(read('../src/css/site.css'))]);

type Rgba = { rgb: number[]; alpha: number };

function color(name: string): Rgba {
  const value = tokens.get(name);
  if (value === undefined) throw new Error(`${name} is not set`);
  const to = value.match(/^var\((--[\w-]+)\)$/);
  if (to) return color(to[1]);
  const hex = value.match(/^#([0-9a-f]{6})$/i);
  if (hex) return { rgb: [0, 2, 4].map((i) => parseInt(hex[1].slice(i, i + 2), 16)), alpha: 1 };
  const rgb = value.match(/^rgb\((\d+)\s+(\d+)\s+(\d+)\s*\/\s*([\d.]+)%\)$/);
  if (rgb) return { rgb: rgb.slice(1, 4).map(Number), alpha: Number(rgb[4]) / 100 };
  // Mixed with transparent, a colour keeps its channels and takes the percentage as its alpha.
  const mix = value.match(/^color-mix\(in \w+,\s*var\((--[\w-]+)\)\s+([\d.]+)%,\s*transparent\)$/);
  if (mix) return { rgb: color(mix[1]).rgb, alpha: Number(mix[2]) / 100 };
  throw new Error(`${name}: cannot read ${value}`);
}

/** Layers bottom to top, each painted over the one below, as the browser does in sRGB. */
function paint(layers: string[]): number[] {
  return layers.reduce<number[]>((under, name, i) => {
    const { rgb, alpha } = color(name);
    if (i === 0 && alpha !== 1) throw new Error(`${name}: the bottom layer must be opaque`);
    return rgb.map((c, k) => alpha * c + (1 - alpha) * (under[k] ?? 0));
  }, []);
}

// WCAG 2.2 relative luminance and contrast ratio.
const luminance = (rgb: number[]) => {
  const [r, g, b] = rgb.map((c) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a: number[], b: number[]) => {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

const page = '--ifm-background-color';
const header = '--ifm-navbar-background-color';
const code = '--ifm-pre-background';
const TEXT = 4.5;
const MARK = 3;

// [foreground, background layers, minimum, where]
const PAIRS: [string, string[], number, string][] = [
  ['--ifm-font-color-base', [page], TEXT, 'body text'],
  ['--ifm-color-content-secondary', [page], TEXT, 'secondary text, breadcrumbs'],
  ['--ifm-link-color', [page], TEXT, 'links'],
  ['--ifm-toc-link-color', [page], TEXT, 'On this page'],
  ['--ifm-tabs-color', [page], TEXT, 'an unselected tab'],
  ['--ifm-font-color-base', [page, '--ifm-code-background'], TEXT, 'inline code'],
  ['--ifm-navbar-link-color', [header], TEXT, 'a header tab'],
  ['--ifm-navbar-link-active-color', [header], TEXT, 'the current header tab'],
  ['--ifm-menu-color', [page], TEXT, 'a sidebar row'],
  ['--ifm-menu-color', ['--ifm-menu-color-background-hover'], TEXT, 'a hovered sidebar row'],
  ['--ifm-menu-color-active', ['--ifm-menu-color-background-active'], TEXT, 'the current sidebar row'],
  ['--ifm-table-head-color', ['--ifm-table-head-background'], TEXT, 'a table head'],
  ['--ifm-pre-color', [code], TEXT, 'code'],
  ['--series-3', [code], TEXT, 'a keyword'],
  ['--accent', [code], TEXT, 'a string'],
  ['--series-1', [code], TEXT, 'a number'],
  ['--ink-2', [code], TEXT, 'a comment, punctuation, a code title'],
  ['--ink', ['--surface-card'], TEXT, 'callout text, a page menu label'],
  ['--ink-2', ['--surface-card'], TEXT, 'a note, a page menu hint'],
  ['--up', ['--surface-card'], TEXT, 'a tip'],
  ['--accent', ['--surface-card'], TEXT, 'an important callout'],
  ['--stale', ['--surface-card'], TEXT, 'a warning'],
  ['--down', ['--surface-card'], TEXT, 'a caution'],
  ['--ink', ['--surface-2'], TEXT, 'a hovered page menu label, Copy page hovered'],
  ['--ink-2', ['--surface-2'], TEXT, 'a hovered page menu hint'],
  ['--ink-2', [page], TEXT, 'Copy page, the copy status'],
  ['--accent', [header], MARK, 'the current header tab bar'],
  ['--accent', [page], MARK, 'the current On this page bar'],
  ['--ink-2', [page], MARK, 'the chevron'],
  ['--ink', ['--surface-2'], MARK, 'the chevron, menu open'],
  ['--focus-ring', [page], MARK, 'focus on the page'],
  ['--focus-ring', [header], MARK, 'focus in the header'],
  ['--focus-ring', ['--surface-card'], MARK, 'focus on a card'],
  ['--focus-ring', ['--surface-2'], MARK, 'focus on a page menu item'],
];

for (const [fg, bg, min, where] of PAIRS) {
  const back = paint(bg);
  const r = ratio(paint([...bg, fg]), back);
  test(`${where}: ${fg} on ${bg.join(' + ')} is ${r.toFixed(2)}:1, at least ${min}:1`, () => {
    assert.ok(r >= min, `${r.toFixed(2)} < ${min}`);
  });
}
