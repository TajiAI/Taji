// A fact drawn as a note pinned beside its anchor (placed by `noteAt`): its illustrative sketch, chip and definition,
// and the comparison bars a fact row or a note carries.
import { settle } from "@taji/kit/shell/motion";
import type { components } from "@taji/wire";
import { motion } from "motion/react";
import { type CSSProperties, Fragment, type ReactNode } from "react";
import { Chip, toneStyle, Words } from "./pointing";
import type { NotePlace, Point } from "./route";
import "./note.css";

type Fact = components["schemas"]["TakeawayFact"];
type Bar = components["schemas"]["TakeawayBar"];
type Sketch = components["schemas"]["TakeawaySketch"];
/** A shaft from y `from` to y `to`, its head at `to`. */
export type Arrow = { x: number; from: number; to: number };
export type Drawn = { points: Point[]; level: number | null; base: number | null; sell: Arrow | null; buy: Arrow | null };

/** `sketch` in a 112×56 box. */
export function sketchOf({ path, level }: Sketch): Drawn {
  const all = level == null ? path : [...path, level];
  const [lo, hi] = [Math.min(...all), Math.max(...all)];
  const y = (v: number) => (hi === lo ? 28 : 44 - ((v - lo) / (hi - lo)) * 32);
  const points = path.map((v, i): Point => [4 + (i * 104) / (path.length - 1), y(v)]);
  const ly = level == null ? null : y(level);
  // An arrow at an interior extreme, pointing at it from side `d` (-1 over, 1 under); from the far side, pointing the
  // same way, when the level runs within 10.
  const arrow = (i: number, d: number): Arrow | null => {
    if (i <= 0 || i >= path.length - 1) return null;
    const [x, at] = points[i]!;
    return ly != null && Math.abs(ly - at) <= 10 ? { x, from: at - d * 3, to: at - d * 9 } : { x, from: at + d * 9, to: at + d * 3 };
  };
  return {
    points,
    level: ly,
    base: level == null ? y(path[0]!) : null,
    sell: arrow(path.indexOf(Math.max(...path)), -1),
    buy: arrow(path.indexOf(Math.min(...path)), 1),
  };
}

function Shaft({ arrow, tone }: { arrow: Arrow; tone: "up" | "down" }) {
  const { x, from, to } = arrow;
  const head = Math.sign(to - from) * 2.5;
  return (
    <g className="ta-arrow" style={toneStyle(tone)}>
      <line x1={x} y1={from} x2={x} y2={to} />
      <polyline points={`${x - 2.5},${to - head} ${x},${to} ${x + 2.5},${to - head}`} />
    </g>
  );
}

function SketchOf({ sketch }: { sketch: Sketch }) {
  const { points, level, base, sell, buy } = sketchOf(sketch);
  return (
    <svg className="ta-sketch" viewBox="0 0 112 56" aria-hidden="true">
      {base != null && <line className="ta-base" x1={4} y1={base} x2={108} y2={base} />}
      {level != null && <line className="ta-level" x1={4} y1={level} x2={108} y2={level} />}
      <polyline className="ta-path" pathLength={1} points={points.map((p) => p.join(",")).join(" ")} />
      {sell && <Shaft arrow={sell} tone="down" />}
      {buy && <Shaft arrow={buy} tone="up" />}
    </svg>
  );
}

/** A fact as a note at `place` (hidden until placed), its sketch, chip, value and bars. */
export function Note({ fact, place, onRef }: { fact: Fact; place: NotePlace | null; onRef: (el: HTMLElement | null) => void }): ReactNode {
  const style = {
    ...toneStyle(fact.tone),
    left: place?.left,
    top: place?.top,
    "--caret": `${place?.caret ?? 0}px`,
    transformOrigin: `${place?.caret ?? 0}px ${place?.edge === "top" ? "0%" : "100%"}`,
    ...(place ? {} : { visibility: "hidden" }),
  } as CSSProperties;
  return (
    <motion.div
      ref={onRef}
      role="note"
      aria-label={fact.label}
      className="ta-note"
      data-eid="agent.takeaway.note"
      data-edge={place?.edge}
      style={style}
      initial={{ opacity: 0, scale: 0.92 }}
      animate={{ opacity: 1, scale: 1 }}
      transition={settle}
    >
      {fact.sketch && <SketchOf sketch={fact.sketch} />}
      <div>
        <Chip label={fact.label} tone={fact.tone} onRef={() => {}} />
        <p>
          <Words text={fact.value} strong />
        </p>
        {fact.bars.length > 0 && <Bars bars={fact.bars} />}
      </div>
    </motion.div>
  );
}

/** Each bar: its label, a track filled `hits / of` in its tone, and `<hits> of <of>`. */
export function Bars({ bars }: { bars: Bar[] }): ReactNode {
  return (
    <div className="ta-bars">
      {bars.map((bar, i) => (
        <Fragment key={i}>
          <span>{bar.label}</span>
          <span className="ta-track" aria-hidden="true" style={toneStyle(bar.tone)}>
            <i style={{ "--share": `${(bar.hits / bar.of) * 100}%` } as CSSProperties} />
          </span>
          <span>
            {bar.hits} of {bar.of}
          </span>
        </Fragment>
      ))}
    </div>
  );
}
