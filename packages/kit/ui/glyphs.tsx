// The drawing strip's glyphs, our own construction: a 28×28 box at 28px, 1px butt-capped strokes placed on the pixel grid
// (an orthogonal stroke centred on .5, its free ends on whole pixels; glyphs.test.tsx holds the rule), and a drawing's
// anchors as rings its lines stop at. Box, stroke and ink weight are matched across the strip; the paths are ours.
import type { ReactElement } from "react";

/** A lucide icon's props; `strokeWidth` is in the 28-unit box. */
export type GlyphProps = { size?: number; strokeWidth?: number; className?: string };
export type Glyph = (props: GlyphProps) => ReactElement;
type P = readonly [number, number];

const r2 = (n: number) => Math.round(n * 100) / 100;
const gap = (a: P, b: P) => Math.hypot(a[0] - b[0], a[1] - b[1]);
/** An open curve's end keeps a round cap. */
const ROUND = { strokeLinecap: "round", strokeLinejoin: "round" } as const;

/** A polyline through `pts`. */
const line = (...pts: P[]) => pts.map(([x, y], k) => `${k ? "L" : "M"}${r2(x)} ${r2(y)}`).join("");
/** The point `r` from `(cx, cy)` at `deg` (counter-clockwise from east, y down). */
const polar = (cx: number, cy: number, r: number, deg: number): P => [r2(cx + r * Math.cos((deg * Math.PI) / 180)), r2(cy - r * Math.sin((deg * Math.PI) / 180))];
/** An elliptical arc as points, `n` steps from `from` to `to` degrees. */
const arc = (cx: number, cy: number, rx: number, ry: number, from: number, to: number, n = 48): P[] =>
  Array.from({ length: n + 1 }, (_, k) => {
    const a = ((from + ((to - from) * k) / n) * Math.PI) / 180;
    return [cx + rx * Math.cos(a), cy - ry * Math.sin(a)];
  });
/** A cubic Bézier as points. */
const bez = (p0: P, p1: P, p2: P, p3: P, n = 24): P[] =>
  Array.from({ length: n + 1 }, (_, k) => {
    const [t, u] = [k / n, 1 - k / n];
    const at = (i: 0 | 1): number => u ** 3 * p0[i] + 3 * u * u * t * p1[i] + 3 * u * t * t * p2[i] + t ** 3 * p3[i];
    return [at(0), at(1)];
  });

/** An anchor: a ring of outer radius 2.5 and inner 1.5 centred on a half pixel, a donut. */
const ring = ([x, y]: P) => `M${r2(x - 2.5)} ${y}a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0-5 0zM${r2(x - 1.5)} ${y}a1.5 1.5 0 1 1 3 0a1.5 1.5 0 1 1-3 0z`;
const rings = (...at: P[]) => <path d={at.map(ring).join("")} fill="currentColor" fillRule="evenodd" stroke="none" />;

/** `pts` less `from` of its length at the start. */
function shave(pts: P[], from: number): P[] {
  const out = pts.slice();
  for (let left = from; left > 0 && out.length > 1; ) {
    const len = gap(out[0]!, out[1]!);
    if (len > left) {
      const t = left / len;
      out[0] = [out[0]![0] + (out[1]![0] - out[0]![0]) * t, out[0]![1] + (out[1]![1] - out[0]![1]) * t];
      break;
    }
    left -= len;
    out.shift();
  }
  return out;
}

/** `d`'s polylines (`M…L…` runs) with a ring's hole cut out at each anchor: a line stops at the ring's inner edge, an anchor
 *  on a line splits it. Other path data passes through. */
function cut(d: string, at: P[]): string {
  const hit = (p: P) => at.some((a) => gap(a, p) < 0.05);
  return d.replace(/M[^M]*/g, (sub) => {
    if (!/^M[-\d. ]+(L[-\d. ]+)*$/.test(sub)) return sub;
    let pts = sub.slice(1).split("L").map((s) => s.trim().split(" ").map(Number) as unknown as P);
    // A closed run starts at an anchor, so the corners that are not anchors keep their joins.
    if (pts.length > 2 && gap(pts[0]!, pts[pts.length - 1]!) < 0.05) {
      const i = pts.findIndex(hit);
      if (i > 0) pts = [...pts.slice(i, -1), ...pts.slice(0, i + 1)];
    }
    const along: P[] = [pts[0]!];
    for (let i = 1; i < pts.length; i++) {
      const [a, b] = [pts[i - 1]!, pts[i]!];
      const len = gap(a, b);
      const on = at
        .map((q) => ({ q, t: ((q[0] - a[0]) * (b[0] - a[0]) + (q[1] - a[1]) * (b[1] - a[1])) / (len * len) }))
        .filter(({ q, t }) => t > 0 && t < 1 && gap(a, q) > 0.05 && gap(b, q) > 0.05 && Math.abs((b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])) / len < 0.05)
        .sort((x, y) => x.t - y.t);
      along.push(...on.map(({ q }) => q), b);
    }
    const runs: P[][] = [];
    let cur: P[] = [along[0]!];
    for (let i = 1; i < along.length; i++) {
      cur.push(along[i]!);
      if (hit(along[i]!) && i < along.length - 1) {
        runs.push(cur);
        cur = [along[i]!];
      }
    }
    runs.push(cur);
    return runs
      .map((run) => {
        const head = hit(run[0]!) ? shave(run, 1.5) : run;
        const both = hit(run[run.length - 1]!) ? shave([...head].reverse(), 1.5).reverse() : head;
        return both.length > 1 && gap(both[0]!, both[both.length - 1]!) > 0.1 ? line(...both) : "";
      })
      .join("");
  });
}

/** `d` with its anchors: its lines cut at the rings, the rings over them. */
const marked = (d: string, ...at: P[]) => (
  <>
    <path d={cut(d, at)} />
    {rings(...at)}
  </>
);

function glyph(body: ReactElement): Glyph {
  return ({ size = 28, strokeWidth = 1, className }) => (
    <svg width={size} height={size} viewBox="0 0 28 28" fill="none" stroke="currentColor" strokeWidth={strokeWidth} strokeLinecap="butt" strokeLinejoin="miter" className={className} aria-hidden>
      {body}
    </svg>
  );
}
const lines = (d: string, ...at: P[]) => glyph(marked(d, ...at));

/** A paintbrush's bristles: a teardrop resting on its point, the handle rising from it. */
const BRUSH = "M2.5 23.5c1-5 3.5-8 7-8a3.5 3.5 0 0 1 0 7c-2.5 0-4.5 1-7 1zM12 16l13.5-13.5M10.5 14.5l3 3";

// Lines
export const Trendline = lines(line([5.5, 23.5], [23.5, 5.5]), [5.5, 23.5], [23.5, 5.5]);
export const Ray = lines(line([5.5, 23.5], [24.5, 4.5]), [5.5, 23.5], [12.5, 16.5]);
export const InfoLine = lines(line([4.5, 18.5], [17.5, 5.5]) + "M15.5 17.5h9v7h-9zM17 20.5h6M17 22.5h4", [4.5, 18.5], [17.5, 5.5]);
export const ExtendedLine = lines(line([3.5, 24.5], [24.5, 3.5]), [10.5, 17.5], [17.5, 10.5]);
export const TrendAngle = glyph(
  <>
    {marked(line([25, 21.5], [4.5, 21.5], [21.5, 6.5]), [4.5, 21.5], [21.5, 6.5])}
    <path d={`M13.5 21.5A9 9 0 0 0 ${polar(4.5, 21.5, 9, 41).join(" ")}`} />
  </>,
);
export const HorizontalLine = lines(line([3, 14.5], [25, 14.5]), [14.5, 14.5]);
export const HorizontalRay = lines(line([5.5, 14.5], [25, 14.5]), [5.5, 14.5]);
export const VerticalLine = lines(line([14.5, 3], [14.5, 25]), [14.5, 14.5]);
export const Crossline = lines(line([3, 14.5], [25, 14.5]) + line([14.5, 3], [14.5, 25]), [14.5, 14.5]);

// Channels
export const ParallelChannel = lines(line([4.5, 13.5], [22.5, 4.5]) + line([4.5, 23.5], [22.5, 14.5]), [4.5, 13.5], [22.5, 4.5], [4.5, 23.5]);
export const RegressionTrend = lines(line([4.5, 18.5], [24.5, 9.5]) + line([4.5, 12.5], [24.5, 3.5]) + line([4.5, 24.5], [24.5, 15.5]), [4.5, 18.5], [24.5, 9.5]);
export const FlatTopBottom = lines(line([3, 5.5], [25, 5.5]) + line([4.5, 22.5], [22.5, 14.5]), [22.5, 5.5], [4.5, 22.5], [22.5, 14.5]);
export const DisjointChannel = lines(line([4.5, 11.5], [22.5, 3.5]) + line([4.5, 17.5], [22.5, 24.5]), [4.5, 11.5], [22.5, 3.5], [4.5, 17.5], [22.5, 24.5]);

// Fibonacci
export const FibRetracement = lines(
  line([1, 5.5], [27, 5.5]) + line([1, 10.5], [27, 10.5]) + line([1, 16.5], [27, 16.5]) + line([1, 21.5], [27, 21.5]) + line([4.5, 21.5], [23.5, 5.5]),
  [4.5, 21.5],
  [23.5, 5.5],
);
export const FibExtension = lines(
  line([2.5, 24.5], [8.5, 11.5], [14.5, 19.5]) + "M11 2.5h14M11 6.5h14M11 10.5h14M17 14.5h8M17 18.5h8",
  [2.5, 24.5],
  [8.5, 11.5],
  [14.5, 19.5],
);
export const FibChannel = lines(
  line([3.5, 11.5], [23.5, 2.5]) + line([3.5, 17.5], [23.5, 8.5]) + line([3.5, 21.5], [23.5, 12.5]) + line([3.5, 25.5], [23.5, 16.5]),
  [3.5, 11.5],
  [23.5, 2.5],
  [3.5, 17.5],
);

// Forecasting
/** A position's target and stop zones under its entry, the side's arrow at the left. */
export const LongPosition = glyph(<path d="M10.5 5.5h14v8h-14zM10.5 13.5v9h14v-9M3.5 23V7M1.5 9.5l2-2 2 2" />);
export const ShortPosition = glyph(<path d="M10.5 5.5h14v9h-14zM10.5 14.5v8h14v-8M3.5 5v16M1.5 18.5l2 2 2-2" />);

// Measurers
export const PriceRange = glyph(<path d="M5 3.5h19M5 25.5h19M14.5 6v17M11.5 9l3-3 3 3M11.5 20l3 3 3-3" />);
export const DateRange = glyph(<path d="M3.5 5v18M25.5 5v18M6 14.5h17M9 11.5l-3 3 3 3M20 11.5l3 3-3 3" />);
export const DatePriceRange = glyph(<path d="M3.5 3.5h22v22h-22zM8 14.5h13M14.5 8v13M10.5 12L8 14.5l2.5 2.5M12 10.5l2.5-2.5 2.5 2.5" />);

// Shapes and notes
export const Rectangle = lines(line([4.5, 6.5], [23.5, 6.5], [23.5, 21.5], [4.5, 21.5], [4.5, 6.5]), [4.5, 6.5], [23.5, 21.5], [4.5, 21.5], [23.5, 6.5]);
export const Text = glyph(<path d="M7.5 9V5.5h14V9M14.5 5v18M11 22.5h7" />);

// Cursors
export const Cross = glyph(<path d="M14.5 3v9M14.5 17v9M3 14.5h9M17 14.5h9" />);
export const Dot = glyph(<circle cx={14} cy={14} r={3} fill="currentColor" stroke="none" />);
export const Arrow = glyph(<path d="M8.5 6v17l4.5-4.5 3 5.5 2.5-1-3-5.5h6z" />);
export const Eraser = glyph(<path d="M9 23.5L4.5 19a1.5 1.5 0 0 1 0-2.1L15.5 6a1.5 1.5 0 0 1 2.1 0l5.9 5.9a1.5 1.5 0 0 1 0 2.1L13.9 23.5zM9.5 12l8 8M13.9 23.5H24" />);

// The strip's acts
/** A ruler on the diagonal, its ticks along the upper edge, longer every other. */
export const Ruler = glyph(<path d="M2.5 21.5L21.5 2.5l4 4-19 19zM7 17l3 3M10 14l2 2M13 11l3 3M16 8l2 2M19 5l3 3" />);
export const ZoomIn = glyph(<><circle cx={12.5} cy={12.5} r={7.5} /><path d="M18 18l5 5M9 12.5h7M12.5 9v7" /></>);
export const ZoomOut = glyph(<><circle cx={12.5} cy={12.5} r={7.5} /><path d="M18 18l5 5M9 12.5h7" /></>);
/** A U magnet on its back, the poles' caps marked across. */
const MAGNET = "M6.5 4.5h5v9.5a2.5 2.5 0 0 0 5 0V4.5h5V14a7.5 7.5 0 0 1-15 0zM6.5 9.5h5M16.5 9.5h5";
export const MagnetWeak = glyph(<path d={MAGNET} />);
export const MagnetStrong = glyph(<><path d={MAGNET} /><path d="M6.5 4.5h5v5h-5zM16.5 4.5h5v5h-5z" fill="currentColor" /></>);
const PENCIL = "M4.5 20l12-12 3.5 3.5L8 23.5H4.5zM14 10l3.5 3.5";
/** A small closed padlock at the lower right: Keep drawing's badge. */
const BADGE = "M17.5 20.5h7v4h-7zM19.5 20.5v-1a2 2 0 0 1 4 0v1";
export const KeepDrawing = glyph(<path d={PENCIL + BADGE} />);
const BODY = "M6.5 12.5h16v11h-16z";
export const Lock = glyph(<path d={`${BODY}M10.5 12.5V9a4 4 0 0 1 8 0v3.5M14.5 16v4`} />);
/** The open padlock: its shackle lifted off the right post. */
export const Unlock = glyph(<path d={`${BODY}M10.5 12.5V8a4 4 0 0 1 7.8-1.2M14.5 16v4`} />);
const EYE = "M2.5 11c3-5 6.5-7.5 10.5-7.5S20.5 6 23.5 11c-3 5-6.5 7.5-10.5 7.5S5.5 16 2.5 11z";
const IRIS = <circle cx={13} cy={11} r={3.5} />;
export const Eye = glyph(<><path d={EYE} />{IRIS}</>);
/** The eye with a small pencil at its lower right: Hide all drawings. */
export const HideDrawings = glyph(<><path d={EYE} />{IRIS}<path d="M17.5 25.5l6-6 2 2-6 6h-2z" /></>);
export const EyeOff = glyph(<><path d={EYE} />{IRIS}<path d="M3.5 22.5l20-20" /></>);
/** An open bin, plain inside, its lid on a rounded handle. */
export const Trash = glyph(<path d="M4 7.5h20M10.5 7.5V6A1.5 1.5 0 0 1 12 4.5h4A1.5 1.5 0 0 1 17.5 6v1.5M6.5 7.5l1.5 14q.2 2 2.2 2h7.6q2 0 2.2-2l1.5-14" />);

// Cursors, the last two
export const Demonstration = glyph(<><circle cx={14} cy={14} r={10.5} strokeDasharray="3 2" /><path d="M11.5 8.5v11l3-3 2 4 2-1-2-4h4z" /></>);
export const Magic = glyph(<path d="M3.5 24.5l13-13 2.5 2.5-13 13zM14 14l2.5 2.5M21.5 2v7M18 5.5h7M24.5 11v5M22 13.5h5M11.5 3v5M9 5.5h5" />);

// Pitchforks: the median from its start through the chord's middle, a tine through each end of the chord
function forkGlyph(start: P, handle: P | null) {
  const [a, b]: P[] = [[10.5, 10.5], [18.5, 18.5]];
  const m: P = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  const d: P = [m[0] - start[0], m[1] - start[1]];
  const k = 10.5 / Math.hypot(d[0], d[1]);
  const far = (p: P): P => [p[0] + d[0] * k, p[1] + d[1] * k];
  const at: P[] = [handle ?? start, a, b];
  return glyph(
    <>
      <path d={cut(line(start, far(m)) + line(a, far(a)) + line(b, far(b)) + line(a, b), at)} />
      {handle && <path d={cut(line(handle, start), at)} strokeDasharray="2 2" />}
      {rings(...at)}
    </>,
  );
}
export const Pitchfork = forkGlyph([3.5, 24.5], null);
export const SchiffPitchfork = forkGlyph([5.5, 19.5], [3.5, 24.5]);
export const ModifiedSchiffPitchfork = forkGlyph([6.5, 17.5], [3.5, 24.5]);
export const InsidePitchfork = forkGlyph([9.5, 19.5], [3.5, 24.5]);

// Fibonacci, the rest
export const FibTimeZone = lines(
  line([3.5, 3], [3.5, 25]) + line([7.5, 3], [7.5, 25]) + line([12.5, 3], [12.5, 25]) + line([19.5, 3], [19.5, 25]) + line([3.5, 20.5], [7.5, 8.5]),
  [3.5, 20.5],
  [7.5, 8.5],
);
export const FibSpeedFan = lines(
  line([3, 24.5], [25, 24.5]) + line([3.5, 3], [3.5, 25]) + line([3, 10.5], [25, 10.5]) + line([3, 17.5], [25, 17.5]) + line([10.5, 3], [10.5, 25]) + line([17.5, 3], [17.5, 25]) + line([3.5, 24.5], [24.5, 10.5]) + line([3.5, 24.5], [17.5, 3.5]),
  [3.5, 24.5],
  [24.5, 3.5],
);
export const TrendFibTime = lines(line([3.5, 5.5], [8.5, 22.5], [13.5, 22.5]) + "M16.5 3v22M20.5 3v22M24.5 3v22", [3.5, 5.5], [8.5, 22.5], [13.5, 22.5]);
export const FibCircles = glyph(
  <>
    <circle cx={14.5} cy={14.5} r={11} />
    <circle cx={14.5} cy={14.5} r={7.5} />
    <circle cx={14.5} cy={14.5} r={4} />
    {marked(line([14.5, 14.5], [21.5, 7.5]), [14.5, 14.5], [21.5, 7.5])}
  </>,
);
export const FibSpiral = glyph(
  <>
    <path
      d={line(
        ...Array.from({ length: 31 }, (_, k): P => {
          const t = k * 0.33;
          return polar(14.5, 15.5, 1.3 * 1.6 ** ((t * 2) / Math.PI), 90 + (t * 180) / Math.PI);
        }).filter((p) => gap(p, [14.5, 15.5]) >= 2.5),
      )}
    />
    {marked(line([14.5, 15.5], [24.5, 5.5]), [14.5, 15.5], [24.5, 5.5])}
  </>,
);
export const FibSpeedArcs = glyph(
  <>
    <path d="M3 23.5a11.5 11.5 0 0 1 23 0M7 23.5a7.5 7.5 0 0 1 15 0M11 23.5a3.5 3.5 0 0 1 7 0" />
    {marked(line([2, 23.5], [27, 23.5]), [14.5, 23.5])}
  </>,
);
export const FibWedge = lines(
  line([24.5, 4.5], [4.5, 23.5], [24.5, 23.5]) + "M24.5 9.5a20 20 0 0 0-4.6-1.2M16 23.5a12 12 0 0 0-3.3-8.2",
  [4.5, 23.5],
  [24.5, 4.5],
  [24.5, 23.5],
);
export const Pitchfan = lines(
  line([3.5, 24.5], [24.5, 3.5]) + line([3.5, 24.5], [24.5, 12.5]) + line([3.5, 24.5], [16.5, 3.5]) + line([10.5, 7.5], [21.5, 18.5]),
  [3.5, 24.5],
  [10.5, 7.5],
  [21.5, 18.5],
);

// Gann
export const GannBox = lines(
  line([2.5, 2.5], [25.5, 2.5], [25.5, 25.5], [2.5, 25.5], [2.5, 2.5]) + "M8.5 2.5v23M14.5 2.5v23M19.5 2.5v23M2.5 8.5h23M2.5 14.5h23M2.5 19.5h23",
  [2.5, 25.5],
  [25.5, 2.5],
);
export const GannSquareFixed = lines(
  line([2.5, 3.5], [24.5, 3.5], [24.5, 25.5], [2.5, 25.5], [2.5, 3.5]) + "M2.5 11.5h22M2.5 18.5h22M9.5 3.5v22M17.5 3.5v22" + line([2.5, 25.5], [24.5, 3.5]) + line([2.5, 25.5], [24.5, 14.5]),
  [2.5, 25.5],
);
export const GannSquare = lines(
  line([2.5, 2.5], [25.5, 2.5], [25.5, 25.5], [2.5, 25.5], [2.5, 2.5]) + "M2.5 10.5h23M2.5 18.5h23M10.5 2.5v23M18.5 2.5v23" + line([2.5, 25.5], [25.5, 2.5]) + line([2.5, 25.5], [14.5, 2.5]),
  [2.5, 25.5],
  [25.5, 2.5],
);
export const GannFan = lines(
  line([3.5, 24.5], [24.5, 3.5]) + line([3.5, 24.5], [24.5, 14.5]) + line([3.5, 24.5], [24.5, 20.5]) + line([3.5, 24.5], [14.5, 3.5]) + line([3.5, 24.5], [8.5, 3.5]),
  [3.5, 24.5],
  [24.5, 3.5],
);

// Patterns
export const XabcdPattern = lines(
  line([3.5, 22.5], [8.5, 4.5], [13.5, 13.5], [20.5, 5.5], [24.5, 20.5], [13.5, 13.5], [3.5, 22.5]),
  [3.5, 22.5],
  [8.5, 4.5],
  [13.5, 13.5],
  [20.5, 5.5],
  [24.5, 20.5],
);
export const CypherPattern = lines(
  line([3.5, 21.5], [8.5, 4.5], [13.5, 15.5], [20.5, 3.5], [24.5, 18.5]) + line([3.5, 21.5], [13.5, 15.5]) + line([13.5, 15.5], [24.5, 18.5]),
  [3.5, 21.5],
  [8.5, 4.5],
  [13.5, 15.5],
  [20.5, 3.5],
  [24.5, 18.5],
);
export const HeadShoulders = lines(
  line([1.5, 24.5], [6.5, 13.5], [9.5, 19.5], [14.5, 3.5], [18.5, 19.5], [22.5, 13.5], [26.5, 24.5]) + line([1, 19.5], [27, 19.5]),
  [6.5, 13.5],
  [9.5, 19.5],
  [14.5, 3.5],
  [18.5, 19.5],
  [22.5, 13.5],
);
export const AbcdPattern = lines(
  line([3.5, 22.5], [9.5, 5.5], [17.5, 19.5], [25.5, 3.5]) + line([3.5, 22.5], [17.5, 19.5]) + line([9.5, 5.5], [25.5, 3.5]),
  [3.5, 22.5],
  [9.5, 5.5],
  [17.5, 19.5],
  [25.5, 3.5],
);
export const TrianglePattern = lines(
  line([2.5, 3.5], [8.5, 24.5], [14.5, 9.5], [19.5, 18.5], [23, 12]) + line([2.5, 3.5], [26, 14]) + line([8.5, 24.5], [26, 14]),
  [2.5, 3.5],
  [8.5, 24.5],
  [14.5, 9.5],
  [19.5, 18.5],
);
const DRIVES: P[] = [[1.5, 25.5], [6.5, 17.5], [9.5, 21.5], [14.5, 11.5], [17.5, 15.5], [22.5, 2.5], [26.5, 8.5]];
export const ThreeDrives = lines(line(...DRIVES) + line(DRIVES[1]!, DRIVES[3]!, DRIVES[5]!) + line(DRIVES[2]!, DRIVES[4]!, DRIVES[6]!), ...DRIVES);
/** A wave's label as strokes in a 5×5 box from its top-left, so the glyph adds no text to its row's words. */
const MARK: Record<string, string> = {
  "1": "M2.5 0v5M.5 2l2-2",
  "5": "M4 .5H.5V2.5H3a1 1 0 0 1 0 2H0",
  A: "M0 5L2 0l2 5M1 3.5h2",
  C: "M4 .5A2.5 2.5 0 1 0 4 4.5",
  E: "M0 .5h4M.5 0v5M0 2.5h3M0 4.5h4",
  W: "M0 0l1 5 1-3 1 3 1-5",
  Y: "M0 0l2.5 2.5L5 0M2.5 2.5V5",
  Z: "M0 .5h4L0 4.5h4",
};
function elliott(top: [string, string]) {
  const wave: P[] = [[2.5, 21.5], [8.5, 14.5], [13.5, 19.5], [19.5, 11.5], [25.5, 18.5]];
  return glyph(
    <>
      {marked(line(...wave), ...wave)}
      <path transform="translate(6 2)" d={MARK[top[0]]} />
      <path transform="translate(17 2)" d={MARK[top[1]]} />
    </>,
  );
}
export const ElliottImpulse = elliott(["1", "5"]);
export const ElliottCorrection = elliott(["A", "C"]);
export const ElliottTriangle = elliott(["A", "E"]);
export const ElliottDouble = elliott(["W", "Y"]);
export const ElliottTriple = elliott(["W", "Z"]);
export const CyclicLines = lines(
  line([4.5, 3], [4.5, 25]) + line([10.5, 3], [10.5, 25]) + line([16.5, 3], [16.5, 25]) + line([22.5, 3], [22.5, 25]) + line([4.5, 14.5], [10.5, 14.5]),
  [4.5, 14.5],
  [10.5, 14.5],
);
export const TimeCycles = lines(
  line(...arc(9, 19.5, 5.5, 5.5, 180, 0, 24)) + line(...arc(20, 19.5, 5.5, 5.5, 180, 0, 24)) + line([1, 19.5], [27, 19.5]),
  [3.5, 19.5],
  [14.5, 19.5],
  [25.5, 19.5],
);
export const SineLine = lines(
  line(...bez([4.5, 14.5], [7.5, 2.5], [11.5, 2.5], [14.5, 14.5]), ...bez([14.5, 14.5], [17.5, 26.5], [21.5, 26.5], [24.5, 14.5]).slice(1)),
  [4.5, 14.5],
  [9.5, 5.5],
);

// Forecasting and volume
const candle = (x: number, top: number, body: [number, number], low: number) => `M${x} ${top}V${body[0]}M${x - 2} ${body[0]}h4v${body[1] - body[0]}h-4zM${x} ${body[1]}V${low}`;
export const PositionForecast = glyph(
  <>
    <path d={candle(7.5, 6, [10.5, 19.5], 23)} />
    <path d={cut(line([7.5, 14.5], [22.5, 6.5]), [[7.5, 14.5], [22.5, 6.5]])} strokeDasharray="2 2" />
    {rings([7.5, 14.5], [22.5, 6.5])}
  </>,
);
export const BarsPattern = glyph(<path d={candle(6.5, 5, [8.5, 16.5], 22) + candle(14.5, 7, [10.5, 20.5], 24) + candle(21.5, 4, [6.5, 13.5], 18)} />);
export const GhostFeed = glyph(
  <>
    <path d={candle(3.5, 12, [15.5, 21.5], 24) + candle(10.5, 9, [12.5, 19.5], 23)} />
    <path d={candle(17.5, 6, [9.5, 16.5], 19) + candle(24.5, 3, [6.5, 12.5], 16)} strokeDasharray="2 1.5" />
  </>,
);
export const Sector = lines(line([24.5, 21.5], [4.5, 21.5], [19.5, 6.5]) + "M17 21.5a12.5 12.5 0 0 0-3.6-8.8", [4.5, 21.5], [24.5, 21.5], [19.5, 6.5]);
export const AnchoredVwap = glyph(
  <>
    <path d={candle(10.5, 7, [10.5, 18.5], 23) + candle(18.5, 4, [7.5, 14.5], 18)} />
    {marked(line(...bez([3.5, 19.5], [9.5, 18.5], [12.5, 16.5], [15.5, 13.5]), ...bez([15.5, 13.5], [18.5, 10.5], [21.5, 7.5], [25.5, 6.5]).slice(1)), [3.5, 19.5])}
  </>,
);
export const FixedRangeVp = lines(
  line([3.5, 4.5], [3.5, 24]) + line([24.5, 4], [24.5, 23.5]) + "M3.5 6.5h7v4h-7M3.5 10.5h11v4h-11M3.5 14.5h6v4h-6M3.5 18.5h8v4h-8",
  [3.5, 4.5],
  [24.5, 23.5],
);
export const AnchoredVp = lines("M14.5 4v20M14.5 6.5h7v4h-7M14.5 10.5h10v4h-10M14.5 14.5h5v4h-5M14.5 18.5h8v4h-8" + line([3.5, 12.5], [14.5, 12.5]), [3.5, 12.5]);

// Brushes and arrows
export const Brush = glyph(<path d={BRUSH} />);
export const Highlighter = glyph(<path d="M3 17.5h22M7.5 15.5l9-9.5 4 4-9.5 9zM7.5 15.5L5 17.5M16.5 6l2-2 4 4-2 2M5 21.5h18" />);
export const ArrowMarker = glyph(<path d="M4 24l10-10M11 8l12-4-4 12-2.5-2.5-4.5 4.5-3-3 4.5-4.5z" />);
export const ArrowLine = lines(line([4.5, 23.5], [23.5, 4.5]) + "M15 4.5h8.5V12", [4.5, 23.5]);
export const ArrowMarkUp = glyph(<path d="M14.5 5.5l-9 9h5v9h8v-9h5z" />);
export const ArrowMarkDown = glyph(<path d="M14.5 22.5l-9-9h5v-9h8v9h5z" />);

// Shapes, the rest
const ROTATED: P[] = [[1.5, 15.5], [11.5, 4.5], [26.5, 13.5], [16.5, 24.5]];
export const RotatedRectangle = lines(line(...ROTATED, ROTATED[0]!), ...ROTATED);
export const PathTool = lines(line([1.5, 20.5], [8.5, 12.5], [14.5, 18.5], [25.5, 7.5]) + "M19 7.5h6.5V13", [1.5, 20.5], [8.5, 12.5], [14.5, 18.5]);
export const CircleTool = lines(line(...arc(14.5, 14.5, 10, 10, 0, 360)), [14.5, 14.5], [24.5, 14.5]);
export const EllipseTool = lines(line(...arc(14.5, 14.5, 11, 7, 0, 360)), [3.5, 14.5], [25.5, 14.5], [14.5, 7.5]);
const POLY: P[] = [[4.5, 21.5], [9.5, 6.5], [16.5, 12.5], [23.5, 4.5], [24.5, 22.5]];
export const Polyline = lines(line(...POLY, POLY[0]!), ...POLY);
const TRI: P[] = [[4.5, 22.5], [14.5, 4.5], [23.5, 22.5]];
export const TriangleTool = lines(line(...TRI, TRI[0]!), ...TRI);
export const ArcTool = glyph(
  <>
    {marked(line(...arc(23.5, 24.5, 19, 19, 180, 90, 36)), [4.5, 24.5], [23.5, 5.5])}
    <path d={cut(line([4.5, 24.5], [23.5, 5.5]), [[4.5, 24.5], [23.5, 5.5]])} strokeDasharray="2 2" />
    {rings([10.5, 10.5])}
  </>,
);
export const Curve = lines(line(...bez([4.5, 23.5], [6.5, 12.5], [13.5, 5.5], [24.5, 4.5])), [4.5, 23.5], [24.5, 4.5]);
export const DoubleCurve = glyph(
  (() => {
    const at: P[] = [[3.5, 24.5], [14.5, 14.5], [25.5, 4.5]];
    return (
      <>
        <path d={cut(line(...bez([3.5, 24.5], [6.5, 16.5], [10.5, 14.5], [14.5, 14.5]), ...bez([14.5, 14.5], [18.5, 14.5], [22.5, 12.5], [25.5, 4.5]).slice(1)), at)} />
        <path d={cut(line([3, 14.5], [25, 14.5]), at)} strokeDasharray="2 2" />
        {rings(...at)}
      </>
    );
  })(),
);

// Text and notes
export const Note = glyph(<path d="M4.5 3.5h19v14h-11l-4 4v-4h-4zM9 8.5h10M9 12.5h7" />);
export const PriceNote = glyph(<><path d="M4.5 3.5h19v14h-11l-4 4v-4h-4z" /><path d="M17 7.5a2.5 2 0 0 0-5 .5c0 2.5 5 1 5 3.5a2.5 2 0 0 1-5 .5M14.5 5v2M14.5 14v2" /></>);
export const Pin = glyph(<path d="M14 25c-4-5-7.5-9-7.5-13.5a7.5 7.5 0 0 1 15 0C21.5 16 18 20 14 25zM14 8.5a3 3 0 1 1 0 6 3 3 0 0 1 0-6z" />);
export const Table = glyph(<path d="M3.5 5.5h21v18h-21zM3.5 11.5h21M3.5 17.5h21M10.5 5.5v18M17.5 5.5v18" />);
export const Callout = glyph(<path d="M6.5 5.5h17v12h-9l-8 6 3-6h-3z" />);
export const Comment = glyph(<path d="M14 6.5c5.5 0 9.5 3 9.5 6.5s-4 6.5-9.5 6.5c-1.2 0-2.3-.1-3.3-.4L5 21.5l1.5-4c-1.3-1.2-2-2.7-2-4.5 0-3.5 4-6.5 9.5-6.5z" />);
export const PriceLabel = glyph(<><path d="M10.5 5.5h14v11h-14l-4.5-5.5z" />{marked(line([4.5, 23.5], [8.5, 14.5]), [4.5, 23.5])}</>);
export const Signpost = glyph(<path d="M13.5 2v24M13.5 5.5h9l2.5 3-2.5 3h-9M13.5 13.5h-8l-2.5 3 2.5 3h8M10 25.5h7" />);
export const FlagMark = glyph(<path d="M6.5 25V4M6.5 5.5c4-2 7 2 11 0s5-1 5-1v11s-1-1-5 1-7-2-11 0" />);

// Icons
/** A legend row's Settings: a hexagon lying flat round a circle, 14×12 px at 18. */
export const Gear = glyph(<path d="M4 14.5l5-8h10l5 8-5 8H9zM17 14.5a3 3 0 1 1-6 0 3 3 0 0 1 6 0z" />);
/** The price axis's Settings: the gear's hexagon lying flat, points left and right, 15×13 px with a 5 px ring. */
export const AxisGear = glyph(<path d="M7 14.5l3.5-6h7l3.5 6-3.5 6h-7zM16 14.5a2 2 0 1 1-4 0 2 2 0 0 1 4 0z" />);
/** All tools: the catalogue as four tiles. */
export const AllTools = glyph(<path d="M5.5 5.5h7v7h-7zM15.5 5.5h7v7h-7zM5.5 15.5h7v7h-7zM15.5 15.5h7v7h-7z" />);
/** A legend row's More, and the strip's: three hollow rings. */
export const More = glyph(<path d="M7.5 14a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM16.5 14a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM25.5 14a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z" />);
/** The mouth's curve keeps its round ends. */
export const Smiley = glyph(<><circle cx={14} cy={14} r={10.5} /><path d="M10.5 10v3M17.5 10v3" /><path d="M9.5 16.5c1.5 2.5 7.5 2.5 9 0" {...ROUND} /></>);

// Series and indicator glyphs: two candles, a wave.
export const Candles = glyph(<path d={candle(10.5, 5, [8.5, 19.5], 23) + candle(18.5, 7, [10.5, 16.5], 21)} />);
export const Study = glyph(<path d="M4 17c3-6 5-6 7-2s4 4 6 0 4-5 7-2" />);

// Chart Settings' rail, the concept of each tab drawn: Symbol is
// `Candles`; status lines, corner axes, a pencil, a zigzag pair, an alarm clock, a calendar.
export const StatusLines = glyph(<path d="M5 6.5h17M5 10.5h17M5 14.5h13M5 18.5h17M5 22.5h10" />);
export const Axes = glyph(<><path d="M6.5 5v15M3.5 8l3-3 3 3M9 22.5h15M21 19.5l3 3-3 3" /><circle cx={6.5} cy={22.5} r={2.5} /></>);
export const Pencil = glyph(<path d="M5.5 22.5l1-5 12-12 4 4-12 12zM16.5 7.5l4 4" />);
/** Chart Settings' Sounds: a speaker and two waves, the waves' ends round. */
export const Speaker = glyph(<><path d="M4.5 11.5h4l6-5v15l-6-5h-4z" /><path d="M18.5 10.5a5 5 0 0 1 0 7M21.5 7.5a9 9 0 0 1 0 13" {...ROUND} /></>);
export const Zigzag = glyph(<path d="M2.5 15.5l6 5 9-9 4 3 4-4M2.5 10.5l6 5 9-9 4 3 4-4" />);
export const AlarmClock = glyph(<><circle cx={14.5} cy={15.5} r={8.5} /><path d="M14.5 11v4.5H18M5 8l4-4M24 8l-4-4" /></>);
export const Calendar = glyph(<path d="M5.5 7.5h17v16h-17zM5.5 12.5h17M9.5 4v6M18.5 4v6" />);
/** The time axis's Go to: a calendar, its lower left open to an arrow coming in; drawn on a 20 px grid at 20 px (1.4 units a pixel), stroke 1. */
export const GoToDate = glyph(
  <g transform="scale(1.4)">
    <path
      d="M2.5 10V5A1.5 1.5 0 0 1 4 3.5h13A1.5 1.5 0 0 1 18.5 5v12a1.5 1.5 0 0 1-1.5 1.5h-6M2.5 7.5h16M7.5 1v5M13.5 1v5M1 15.5h8M5.5 12L9 15.5 5.5 19"
      strokeWidth={1}
    />
  </g>,
);

// The pane's Maximize: a square, open at the middle of its sides.
export const MaximizePane = glyph(<path d="M4.5 11V8a3.5 3.5 0 0 1 3.5-3.5h12A3.5 3.5 0 0 1 23.5 8v3M4.5 17v3a3.5 3.5 0 0 0 3.5 3.5h12a3.5 3.5 0 0 0 3.5-3.5v-3" />);

// The chart's context menu rows: Reset chart view's arrow round a circle, the order rows' open double chevrons (a 14×9
// box, 14.1×8.8), Add order's framed chart, rounded, a caret and a vee in it and a plus over its open lower
// right.
export const ResetView = glyph(<><path d="M6 10.5a8.5 8.5 0 1 1-.5 6" {...ROUND} /><path d="M5.5 5v5.5H11" /></>);
export const SellRow = glyph(<path d="M7 9l7 4.5 7-4.5M7 13.5l7 4.5 7-4.5" />);
export const BuyRow = glyph(<path d="M7 18l7-4.5 7 4.5M7 13.5l7-4.5 7 4.5" />);
export const OrderAdd = glyph(<path d="M15 22.5H6a1.5 1.5 0 0 1-1.5-1.5V7A1.5 1.5 0 0 1 6 5.5h16A1.5 1.5 0 0 1 23.5 7v7M21.5 17v7M18 20.5h7M8.5 17l3.5-2.5 3.5 2.5M12 10.5l3.5 3.25 3.5-3.25" />);
/** The legend status chip's moon: a filled crescent opening right, a disc less an offset disc. */
export const Moon = glyph(<path d="M18 6.4A8 8 0 1 0 21.6 18 6.5 6.5 0 0 1 18 6.4z" fill="currentColor" stroke="none" />);
/** Its pre-market sunrise: a filled dome on the horizon under four rays. */
export const Sunrise = glyph(
  <>
    <path d="M8 18.5a6 6 0 0 1 12 0q-6-1.5-12 0z" fill="currentColor" stroke="none" />
    <path d="M9.2 7.5l1 2.3M18.8 7.5l-1 2.3M3.6 14.1l2.3 1M24.4 14.1l-2.3 1" strokeWidth={2} />
  </>,
);
