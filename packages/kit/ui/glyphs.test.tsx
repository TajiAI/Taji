import { expect, test } from "bun:test";
import { createElement, type ComponentType } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import * as strip from "./glyphs";
import * as bar from "../shell/tbglyphs";

const ALL: [string, ComponentType<Record<string, unknown>>][] = [
  ...Object.entries({ ...strip, ...bar }),
  ...Object.entries(bar.STYLE_GLYPHS).map(([k, g]): [string, unknown] => [`style ${k}`, g]),
]
  .filter(([, g]) => typeof g === "function")
  .map(([k, g]) => [k, g as ComponentType<Record<string, unknown>>]);

const NUM = /-?\d*\.?\d+(?:e-?\d+)?/g;
const frac = (n: number) => Math.abs(n - Math.round(n)) < 1e-6;

type Seg = { x1: number; y1: number; x2: number; y2: number; free1: boolean; free2: boolean };

/** The straight segments of path data; an end is free where nothing follows it on an open subpath (a butt cap shows there). */
function segments(d: string): Seg[] {
  const out: Seg[] = [];
  let sub: { line: boolean; seg: Seg }[] = [];
  let [x, y, sx, sy] = [0, 0, 0, 0];
  const flush = (closed: boolean) => {
    const [first, last] = [sub[0]?.seg, sub[sub.length - 1]?.seg];
    // A subpath returning to its start is closed: its first and last ends are a join, not caps.
    if (first && last && Math.hypot(first.x1 - last.x2, first.y1 - last.y2) < 1e-6) closed = true;
    if (!closed && sub.length) {
      if (sub[0]!.line) sub[0]!.seg.free1 = true;
      if (sub[sub.length - 1]!.line) sub[sub.length - 1]!.seg.free2 = true;
    }
    sub = [];
  };
  const step = (ax: number, ay: number, line: boolean) => {
    const seg = { x1: x, y1: y, x2: ax, y2: ay, free1: false, free2: false };
    sub.push({ line, seg });
    if (line) out.push(seg);
    [x, y] = [ax, ay];
  };
  for (const [, cmd, rest] of d.matchAll(/([MmLlHhVvCcSsQqTtAaZz])([^MmLlHhVvCcSsQqTtAaZz]*)/g)) {
    const n = (rest!.match(NUM) ?? []).map(Number);
    const rel = cmd === cmd!.toLowerCase();
    const to = (nx: number, ny: number, line: boolean) => step(rel ? x + nx : nx, rel ? y + ny : ny, line);
    switch (cmd!.toUpperCase()) {
      case "M":
        flush(false);
        for (let k = 0; k < n.length; k += 2) {
          if (k === 0) {
            [x, y] = rel ? [x + n[0]!, y + n[1]!] : [n[0]!, n[1]!];
            [sx, sy] = [x, y];
          } else to(n[k]!, n[k + 1]!, true);
        }
        break;
      case "L":
        for (let k = 0; k < n.length; k += 2) to(n[k]!, n[k + 1]!, true);
        break;
      case "H":
        for (const v of n) step(rel ? x + v : v, y, true);
        break;
      case "V":
        for (const v of n) step(x, rel ? y + v : v, true);
        break;
      case "Z":
        if (Math.hypot(x - sx, y - sy) > 1e-6) step(sx, sy, true);
        flush(true);
        break;
      default: {
        const size = { C: 6, S: 4, Q: 4, T: 2, A: 7 }[cmd!.toUpperCase() as "C"];
        for (let k = 0; k + size <= n.length; k += size) to(n[k + size - 2]!, n[k + size - 1]!, false);
      }
    }
  }
  flush(false);
  return out;
}

/** Each stroked path of a glyph: its data and stroke width. */
function strokes(markup: string): { d: string; w: number }[] {
  const w0 = Number(/<svg[^>]*stroke-width="([\d.]+)"/.exec(markup)?.[1] ?? 1);
  // SVG's default stroke is none: a path strokes only where it or its svg names one.
  const inherits = /<svg[^>]*\bstroke="(?!none")/.test(markup);
  return [...markup.matchAll(/<path\b[^>]*>/g)]
    .filter(([tag]) => (/\bstroke="/.test(tag) ? !tag.includes('stroke="none"') : inherits))
    .map(([tag]) => ({ d: /\bd="([^"]*)"/.exec(tag)![1]!, w: Number(/stroke-width="([\d.]+)"/.exec(tag)?.[1] ?? w0) }));
}

const near = (a: number, b: number) => Math.abs(a - b) < 1e-6;
const onSeg = (s: Seg, x: number, y: number) =>
  Math.abs((s.x2 - s.x1) * (y - s.y1) - (s.y2 - s.y1) * (x - s.x1)) < 1e-6 &&
  x >= Math.min(s.x1, s.x2) - 1e-6 && x <= Math.max(s.x1, s.x2) + 1e-6 && y >= Math.min(s.y1, s.y2) - 1e-6 && y <= Math.max(s.y1, s.y2) + 1e-6;

test("every orthogonal stroke sits on the pixel grid: its centre on a half pixel (a whole one for an even width), a free end on a whole pixel", () => {
  const bad: string[] = [];
  for (const [name, glyph] of ALL) {
    for (const on of [false, true]) {
      const markup = renderToStaticMarkup(createElement(glyph, { on, cols: 2, rows: 2, span: on }));
      const paths = strokes(markup).map(({ d, w }) => ({ w, segs: segments(d) }));
      const all = paths.flatMap((p) => p.segs);
      for (const { w, segs } of paths) {
        const centred = (n: number) => near(((n % 1) + 1) % 1, w % 2 ? 0.5 : 0) || (!(w % 2) && near(((n % 1) + 1) % 1, 1));
        // A free end butts on a whole pixel, unless another stroke runs through it (a T).
        const ends = (s: Seg, free: boolean, x: number, y: number, along: number) =>
          free && !frac(along) && !all.some((o) => o !== s && onSeg(o, x, y)) ? [`${name} end ${x},${y}`] : [];
        for (const s of segs) {
          if (near(s.x1, s.x2) && !near(s.y1, s.y2)) {
            if (!centred(s.x1)) bad.push(`${name} v ${s.x1},${s.y1}->${s.y2}`);
            bad.push(...ends(s, s.free1, s.x1, s.y1, s.y1), ...ends(s, s.free2, s.x2, s.y2, s.y2));
          }
          if (near(s.y1, s.y2) && !near(s.x1, s.x2)) {
            if (!centred(s.y1)) bad.push(`${name} h ${s.y1},${s.x1}->${s.x2}`);
            bad.push(...ends(s, s.free1, s.x1, s.y1, s.x1), ...ends(s, s.free2, s.x2, s.y2, s.x2));
          }
        }
      }
    }
  }
  expect([...new Set(bad)]).toEqual([]);
});

test("an anchor is a ring centred on a half pixel, never a solid dot", () => {
  const bad: string[] = [];
  for (const [name, glyph] of ALL) {
    const markup = renderToStaticMarkup(createElement(glyph, { on: false }));
    if (/<circle[^>]*r="1\.75"/.test(markup)) bad.push(`${name} dot`);
    for (const [, x, y] of markup.matchAll(/M(-?[\d.]+) (-?[\d.]+)a2\.5 2\.5 0 1 0 5 0/g)) {
      if (!near(((Number(x) + 2.5) % 1 + 1) % 1, 0.5) || !near(((Number(y) % 1) + 1) % 1, 0.5)) bad.push(`${name} ring ${x},${y}`);
    }
  }
  expect(bad).toEqual([]);
});
