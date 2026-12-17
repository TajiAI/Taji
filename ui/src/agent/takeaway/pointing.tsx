// What a fact points with: its chip, a ring on each thing it names, and a connector from its row to the first ring.
// Chips and rings enter on kit `settle`; the connector travels to its ring behind a spark, a thin dashed line whose tail
// fades as it goes and is gone once it arrives (CSS keyframes), so it crosses the panes between and leaves nothing over them.
import { settle } from "@taji/kit/shell/motion";
import type { components } from "@taji/wire";
import { motion } from "motion/react";
import { type CSSProperties, Fragment, type ReactNode, type RefObject, useId, useLayoutEffect, useState } from "react";
import { RING_OUT } from "./anchor";
import { type Box, type Point, route } from "./route";
import "./pointing.css";

export type Tone = components["schemas"]["TakeawayTone"];

export const toneStyle = (tone: Tone) => ({ "--c": `var(--tone-${tone})` }) as CSSProperties;

/** What a ring goes round: the box, `RING_OUT` px out; a 0×0 spot, 16 px across. */
export const ringed = ([x, y, w, h]: Box): Box => (w || h ? [x - RING_OUT, y - RING_OUT, w + 2 * RING_OUT, h + 2 * RING_OUT] : [x - 8, y - 8, 16, 16]);

/** `el`'s box in window px from its offsets within `layer`, so an element mid-entrance (scaled) measures at rest. */
export function within(el: HTMLElement, layer: HTMLElement): Box {
  const at = layer.getBoundingClientRect();
  let [x, y] = [at.left, at.top];
  for (let e: HTMLElement | null = el; e && e !== layer; e = e.offsetParent as HTMLElement | null) {
    x += e.offsetLeft;
    y += e.offsetTop;
  }
  return [x, y, el.offsetWidth, el.offsetHeight];
}

/** `text` with each `**x**` as <em>, or as <strong> with `strong`. */
export function Words({ text, strong }: { text: string; strong?: boolean }): ReactNode {
  const Mark = strong ? "strong" : "em";
  return text
    .split(/(\*\*[^*]+\*\*)/)
    .filter(Boolean)
    .map((part, i) => (part.startsWith("**") ? <Mark key={i}>{part.slice(2, -2)}</Mark> : <Fragment key={i}>{part}</Fragment>));
}

export function Chip({ label, tone, onRef }: { label: string; tone: Tone; onRef: (el: HTMLElement | null) => void }) {
  return (
    <motion.span className="pt-chip" style={toneStyle(tone)} ref={onRef} initial={{ opacity: 0, scale: 0.6 }} animate={{ opacity: 1, scale: 1 }} transition={settle}>
      <i />
      {label}
    </motion.span>
  );
}

/** A ring on each box, after the connector has drawn, drawing in from 12 px out (`--out`) as `pt-pulse` grows: a scale would
 *  carry a wide ring far past its box. A level's glow along its line, from its pane's left edge to the ring. */
export function Rings({ tone, boxes, glows, eid }: { tone: Tone; boxes: (Box | null)[]; glows: (Box | null)[]; eid: string }): ReactNode {
  return boxes.map((at, i) => {
    if (!at) return null;
    const [x, y, w, h] = ringed(at);
    const pane = glows[i];
    return (
      <Fragment key={i}>
        {pane && (
          <motion.div
            className="pt-glow"
            aria-hidden="true"
            style={{ ...toneStyle(tone), left: pane[0], top: at[1] + at[3] / 2 - 6, width: at[0] - pane[0] }}
            initial={{ opacity: 0, clipPath: "inset(0% 0% 0% 100%)" }}
            animate={{ opacity: 0.55, clipPath: "inset(0% 0% 0% 0%)" }}
            transition={{ ...settle, delay: 0.9 }}
          />
        )}
        <motion.div
          className="pt-ring"
          aria-hidden="true"
          data-eid={eid}
          style={{ ...toneStyle(tone), "--i": i, left: `calc(${x}px - var(--out))`, top: `calc(${y}px - var(--out))`, width: `calc(${w}px + 2 * var(--out))`, height: `calc(${h}px + 2 * var(--out))` } as CSSProperties}
          initial={{ opacity: 0, "--out": "12px" }}
          animate={{ opacity: 1, "--out": "0px" }}
          transition={{ ...settle, delay: 0.9 + i * 0.15 }}
        />
      </Fragment>
    );
  });
}

type WireProps = { tone: Tone; row: () => HTMLElement | undefined; ring: Box; avoid: Box[]; layer: RefObject<HTMLElement | null>; done: boolean; eid: string };

/** A connector from `layer`'s edge, level with `row`, to `ring`, clear of `avoid`; re-routed in place when either moves. */
export function Wire({ tone, row, ring, avoid, layer, done, eid }: WireProps) {
  const [path, setPath] = useState<{ start: Point; d: string } | null>(null);
  const mask = `pt-trail-${useId().replace(/[^\w-]/g, "")}`;
  useLayoutEffect(() => {
    const el = row();
    if (!el || !layer.current) return;
    const at = within(el, layer.current);
    const next = route(at[1] + at[3] / 2, within(layer.current, layer.current), ring, avoid);
    setPath((was) => (was?.d === next.d ? was : next));
  });
  if (!path) return null;
  return (
    <div className="pt-wire" style={toneStyle(tone)} data-done={done || undefined} aria-hidden="true">
      <svg data-eid={eid}>
        {/* The trail: windows travelling the path, the shortest brightest, so the tail fades behind the head. */}
        <mask id={mask} maskUnits="userSpaceOnUse" x="0" y="0" width="100%" height="100%">
          {["pt-head", "pt-mid", "pt-tail"].map((part) => (
            <path key={part} className={`pt-trail ${part}`} pathLength={1} d={path.d} />
          ))}
        </mask>
        <path d={path.d} mask={`url(#${mask})`} />
      </svg>
      <i className="pt-spark" style={{ offsetPath: `path("${path.d}")` }} />
      <i className="pt-dot" style={{ left: path.start[0] - 2, top: path.start[1] - 2 }} />
    </div>
  );
}
