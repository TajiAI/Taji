// The stock `taji.levels` builder, for a `values` product.
import { defineLayer, type Shapes, type Tokens } from "../index";
import { toneOf } from "../rows";

type Values = { ts_utc: number } & Record<string, number>;

// The emphasised level is `accent`; the others take these in turn, then `ink`. Never `muted`: it fails 4.5:1, so it carries no fact.
const OTHERS = ["up", "down"] as const satisfies readonly (keyof Tokens)[];
const DASH: [number, number] = [6, 4];
const withAlpha = (rgba: number, a: number) => ((rgba & 0xffffff00) | a) >>> 0;
// The `inside` box: the mock pill's 92×17 px, 7 px under the last band's top, right-aligned at the last row.
const BOX = { w: 92, h: 17, gap: 7 };
// The `move` bracket: its offset past its row's bar, its caps' width, its boxes' gap from the line and their widths, each fitting its text at 12 px.
const BRACKET = { past: 16, cap: 8, gap: 6, move: 140, used: 84, dot: 3 };

export const levels = defineLayer<Values>({
  build({ rows, units, view, lod, tokens, style }) {
    const named = typeof style.columns === "string" ? style.columns.split(",").map((c) => c.trim()).filter(Boolean) : [];
    const columnsOf = (list: boolean) => Object.keys(units).filter((c) => units[c] === "price" && rows[c] !== undefined && Array.isArray(rows[c]) === list);
    const names = columnsOf(false).filter((c) => named.length === 0 || named.includes(c));
    // A list column draws only when named: one line an entry, a fan.
    const fans = columnsOf(true).filter((c) => named.includes(c));
    // `names` holds `column=Words` pairs: a level's words in place of its column's (`call_wall=0DTE wall`).
    const namePairs = typeof style.names === "string" ? style.names.split(",") : [];
    const called = new Map(namePairs.map((pair) => pair.split("=").map((w) => w.trim())).filter((p): p is [string, string] => p.length === 2 && p[0] !== "" && p[1] !== ""));
    const emphasis = typeof style.emphasis === "string" ? style.emphasis : names[0];
    const path = style.path ?? "flat";
    if (path !== "flat" && path !== "step") throw new Error(`taji.levels path \`${String(path)}\` is not flat or step`);
    const step = path === "step";
    // `tone = "one"`: every column in ink but the emphasised one, so no column reads as up or down (a distribution's bands).
    const one = style.tone === "one";
    // `labels = false`: bare lines, no label at a line's end and so no price-axis tag (a best bid and ask under other levels' tags).
    const shown = style.labels !== false;
    const ts = rows.ts_utc;
    const n = rows.length;
    // `count` names the column of how many cases stand behind the level: the last row's is each label's suffix and the legend's note.
    const counts = typeof style.count === "string" ? (rows[style.count] as Float64Array | undefined) : undefined;
    const cases = counts && n > 0 && !Number.isNaN(counts[n - 1]!) ? counts[n - 1]! : undefined;
    const segments: NonNullable<Shapes["segments"]> = [];
    const labels: NonNullable<Shapes["labels"]> = [];

    // The emphasised column last, so it draws over the others. A step path emphasises none, but in one tone.
    let others = 0;
    const sets = names.map((name) => {
      const col = rows[name] as Float64Array;
      const solid = (!step || one) && name === emphasis;
      const rgba = solid ? tokens.accent : one ? tokens.ink : toneOf(style, tokens, OTHERS[others++] ?? "ink");
      const at: number[] = [];
      for (let i = 0; i < n; i++) if (!Number.isNaN(col[i]!)) at.push(i);
      if (shown && n > 0 && !Number.isNaN(col[n - 1]!)) labels.push({ x: Float64Array.of(view.x1), y: Float64Array.of(col[n - 1]!), row: Uint32Array.of(n - 1), column: name, ...(called.get(name) && { name: called.get(name) }), ...(cases !== undefined && { suffix: ` · ${cases}` }) });
      const x0 = at.map((i) => ts[i]! * 1000);
      const y0 = at.map((i) => col[i]!);
      const x1 = at.map((i) => (i + 1 < n ? ts[i + 1]! * 1000 : view.x1));
      const y1 = [...y0];
      const row = [...at];
      if (step) {
        // A riser joins row i to row i + 1 where the value changes; a NaN on either side joins nothing.
        for (const i of at) {
          if (i + 1 >= n || Number.isNaN(col[i + 1]!) || col[i + 1] === col[i]) continue;
          x0.push(ts[i + 1]! * 1000);
          x1.push(ts[i + 1]! * 1000);
          y0.push(col[i]!);
          y1.push(col[i + 1]!);
          row.push(i + 1);
        }
      }
      return {
        x0: Float64Array.from(x0),
        y0: Float64Array.from(y0),
        x1: Float64Array.from(x1),
        y1: Float64Array.from(y1),
        rgba: new Uint32Array(x0.length).fill(rgba),
        row: Uint32Array.from(row),
        widthPx: solid ? (2 as const) : (1 as const),
        ...(solid || step ? {} : { dash: DASH }),
      };
    });
    segments.push(...sets.filter((s) => s.widthPx === 1), ...sets.filter((s) => s.widthPx === 2));

    // `lit` names an int column: its last row's k lights entries below k in ink at 2px over the rest, faint; with none lit every entry is one middling accent.
    const litCol = typeof style.lit === "string" && style.lit !== "" ? (rows[style.lit] as Float64Array | undefined) : undefined;
    const lit = litCol && n > 0 && litCol[n - 1]! > 0 ? litCol[n - 1]! : 0;
    const fan = (bright: boolean) => ({ x0: [] as number[], y0: [] as number[], x1: [] as number[], y1: [] as number[], row: [] as number[], cell: [] as number[], bright });
    const [dim, bright] = [fan(false), fan(true)];
    for (const name of fans) {
      const col = rows[name] as unknown as Float64Array[];
      for (let i = 0; i + 1 < n; i++) {
        const [a, b] = [col[i]!, col[i + 1]!];
        for (let j = 0; j < Math.min(a.length, b.length); j++) {
          if (Number.isNaN(a[j]!) || Number.isNaN(b[j]!)) continue;
          const into = j < lit ? bright : dim;
          into.x0.push(ts[i]! * 1000);
          into.y0.push(a[j]!);
          into.x1.push(ts[i + 1]! * 1000);
          into.y1.push(b[j]!);
          into.row.push(i);
          into.cell.push(j);
        }
      }
    }
    for (const f of [dim, bright].filter((f) => f.x0.length > 0))
      segments.push({
        x0: Float64Array.from(f.x0),
        y0: Float64Array.from(f.y0),
        x1: Float64Array.from(f.x1),
        y1: Float64Array.from(f.y1),
        rgba: new Uint32Array(f.x0.length).fill(f.bright ? tokens.ink : withAlpha(tokens.accent, lit > 0 ? 0x1f : 0x80)),
        row: Uint32Array.from(f.row),
        cell: Uint32Array.from(f.cell),
        widthPx: f.bright ? 2 : 1,
      });

    // `fill` holds `lo:hi` pairs, each a faint accent band per row, held to the next row; an inner pair over an outer one deepens.
    const pairs = typeof style.fill === "string" ? style.fill.split(",").map((p) => p.trim()).filter(Boolean) : [];
    const bands = pairs.map((pair) => {
      const [lo, hi] = pair.split(":").map((c) => c.trim());
      if (units[lo!] !== "price" || units[hi!] !== "price") throw new Error(`taji.levels fill \`${pair}\` names no price column`);
      return [rows[lo!] as Float64Array | undefined, rows[hi!] as Float64Array | undefined] as const;
    });
    const fill = { x0: [] as number[], x1: [] as number[], y0: [] as number[], y1: [] as number[], row: [] as number[] };
    for (const [lo, hi] of bands) {
      if (!lo || !hi) continue;
      for (let i = 0; i < n; i++) {
        if (Number.isNaN(lo[i]!) || Number.isNaN(hi[i]!)) continue;
        fill.x0.push(ts[i]! * 1000);
        fill.x1.push(i + 1 < n ? ts[i + 1]! * 1000 : view.x1);
        fill.y0.push(lo[i]!);
        fill.y1.push(hi[i]!);
        fill.row.push(i);
      }
    }
    const rects = fill.x0.length > 0 && {
      rects: {
        x0: Float64Array.from(fill.x0),
        x1: Float64Array.from(fill.x1),
        y0: Float64Array.from(fill.y0),
        y1: Float64Array.from(fill.y1),
        rgba: new Uint32Array(fill.x0.length).fill(withAlpha(tokens.accent, 0x1f)),
        row: Uint32Array.from(fill.row),
      },
    };

    // `inside` names an int column: its last row's count, a box in the last band at the fan's end.
    const insideCol = typeof style.inside === "string" && style.inside !== "" ? (rows[style.inside] as Float64Array | undefined) : undefined;
    const top = bands.at(-1)?.[1];
    if (insideCol && top && n > 0 && !Number.isNaN(insideCol[n - 1]!) && !Number.isNaN(top[n - 1]!)) {
      const x1 = ts[n - 1]! * 1000;
      const y1 = top[n - 1]! - BOX.gap * lod.pricePerPx;
      labels.push({
        x: Float64Array.of(x1 - BOX.w * lod.msPerPx),
        y: Float64Array.of(y1 - BOX.h * lod.pricePerPx),
        x1: Float64Array.of(x1),
        y1: Float64Array.of(y1),
        row: Uint32Array.of(n - 1),
        column: style.inside as string,
        ...(cases !== undefined && { suffix: ` of ${cases}` }),
      });
    }
    // `move` holds one `lo:hi` pair: at the last row with both, a bracket from lo to hi 16 px past that row's time, in the room past the last bar, capped, a bar
    // from its middle to `spot` ending in a dot, all in ink; boxes right of it, a box under the top cap and under the dot (clear of the levels' labels at the cap and the last price's line), print the `move` column (the half-width) and the `used` column.
    let circles: Shapes["circles"];
    if (typeof style.move === "string" && style.move !== "") {
      const [lo, hi] = style.move.split(":").map((c) => c.trim());
      const [los, his] = [rows[lo!] as Float64Array | undefined, rows[hi!] as Float64Array | undefined];
      if (!los || !his || units[lo!] !== "price" || units[hi!] !== "price") throw new Error(`taji.levels move \`${style.move}\` names no served price column`);
      let r = n - 1;
      while (r >= 0 && (Number.isNaN(los[r]!) || Number.isNaN(his[r]!))) r--;
      if (r >= 0) {
        const [ms, pp] = [lod.msPerPx, lod.pricePerPx];
        const [x, a, b] = [ts[r]! * 1000 + BRACKET.past * ms, los[r]!, his[r]!];
        const half = (BRACKET.cap / 2) * ms;
        const faint = withAlpha(tokens.ink, 0x80);
        segments.push({
          x0: Float64Array.of(x, x - half, x - half),
          y0: Float64Array.of(a, a, b),
          x1: Float64Array.of(x, x + half, x + half),
          y1: Float64Array.of(b, a, b),
          rgba: new Uint32Array(3).fill(faint),
          row: new Uint32Array(3).fill(r),
          widthPx: 1,
        });
        const box = (column: string, w: number, y: number, more: { name?: string; suffix?: string }) =>
          labels.push({ x: Float64Array.of(x + BRACKET.gap * ms), y: Float64Array.of(y - (BOX.h / 2) * pp), x1: Float64Array.of(x + (BRACKET.gap + w) * ms), y1: Float64Array.of(y + (BOX.h / 2) * pp), row: Uint32Array.of(r), column, ...more });
        if (rows.move !== undefined) box("move", BRACKET.move, b - BOX.h * pp, { name: "Expected move ±" });
        const spot = (rows.spot as Float64Array | undefined)?.[r];
        if (spot !== undefined && !Number.isNaN(spot)) {
          segments.push({ x0: Float64Array.of(x), y0: Float64Array.of((a + b) / 2), x1: Float64Array.of(x), y1: Float64Array.of(spot), rgba: Uint32Array.of(tokens.ink), row: Uint32Array.of(r), widthPx: 3 });
          circles = { x: Float64Array.of(x), y: Float64Array.of(spot), rPx: Float32Array.of(BRACKET.dot), rgba: Uint32Array.of(tokens.ink), row: Uint32Array.of(r) };
          if (typeof style.used === "string" && rows[style.used] !== undefined) box(style.used, BRACKET.used, spot - BOX.h * pp, { suffix: "% used" });
        }
      }
    }
    return { segments, labels, ...rects, ...(circles && { circles }), ...(cases !== undefined && { note: `n = ${cases}` }) };
  },
});
