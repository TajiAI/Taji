import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Bot } from "lucide-react";
import { motion } from "motion/react";
import { useEffect, useState } from "react";
import { settle } from "@taji/kit/shell/motion";
import { useNode } from "@taji/plugin";
import "./agent-point.css";

/** `ui/point`: the agent's last point, as the kernel holds it; every field null while none stands. */
export type PointNode =
  | { desk: string; pane: number; time: number; price: number; label: string | null; at_utc: number }
  | { desk: null; pane: null; time: null; price: null; label: null; at_utc: null };

/** How long a point stands after the kernel stamped it. */
const POINT_S = 30;

/** The agent's point on this pane while it stands; a timer re-renders it away at `at_utc + 30 s`. */
export function usePoint(deskId: string, paneId: number): Extract<PointNode, { desk: string }> | null {
  const read = useNode<PointNode>("ui/point").data;
  const point = read && read.desk !== null ? read : null;
  const [, expire] = useState(0);
  useEffect(() => {
    const left = point ? (point.at_utc + POINT_S) * 1000 - Date.now() : 0;
    if (left <= 0) return;
    const timer = setTimeout(() => expire((n) => n + 1), left);
    return () => clearTimeout(timer);
  }, [point]);
  return point && point.desk === deskId && point.pane === paneId && Date.now() / 1000 - point.at_utc < POINT_S ? point : null;
}

/** `ui/takeaway`, as much of it as the chart reads: its Desk and each fact's anchors. */
export type TakeawayNode = { desk: string | null; facts: { to: { pane: number; price?: number | null }[] }[] };

/** The distinct prices (`price != null`) of the takeaway's level anchors on this desk's pane, in fact order. */
export function levelsOf(takeaway: TakeawayNode | undefined, deskId: string, paneId: number): number[] {
  if (takeaway?.desk !== deskId) return [];
  const prices = takeaway.facts.flatMap((fact) => fact.to.filter((a) => a.pane === paneId && a.price != null).map((a) => a.price!));
  return [...new Set(prices)];
}

const ARROW = { left: ArrowLeft, right: ArrowRight, up: ArrowUp, down: ArrowDown };
const ICON = { size: 14, strokeWidth: 1.75 };

/** Where the mark for `px`, `py` sits on a `w` px wide plot whose price pane is `band`: at the point, or off the pane inside its nearest edge. */
export function placement(px: number, py: number, w: number, band: { top: number; h: number }) {
  const [top, bottom] = [band.top, band.top + band.h];
  const edge = px < 0 ? "left" : px > w ? "right" : py < top ? "up" : py > bottom ? "down" : null;
  const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo + 12), hi - 12);
  const at =
    edge === null
      ? { left: px, top: py }
      : edge === "left" || edge === "right"
        ? { left: edge === "left" ? 4 : w - 4, top: clamp(py, top, bottom) }
        : { left: clamp(px, 0, w), top: edge === "up" ? top + 4 : bottom - 4 };
  return { edge, at } as const;
}

/**
 * The mark at `px`, `py` in the price's pane `band` of a `w` px wide plot: a
 * ring, a tick and the chip. Off the pane the chip alone sits inside the
 * nearest edge, an arrow toward the point.
 */
export default function AgentPoint({ px, py, w, band, label }: { px: number; py: number; w: number; band: { top: number; h: number }; label: string | null }) {
  const { edge, at } = placement(px, py, w, band);
  const enter = { initial: { opacity: 0, scale: 0.6 }, animate: { opacity: 1, scale: 1 }, exit: { opacity: 0, scale: 0.6 }, transition: settle };
  const Arrow = edge && ARROW[edge];
  const chip = (
    <span className="ap-chip">
      {Arrow && edge !== "right" && <Arrow {...ICON} />}
      <Bot {...ICON} />
      {label ?? "agent"}
      {Arrow && edge === "right" && <Arrow {...ICON} />}
    </span>
  );
  if (edge === null)
    return (
      <div className="agent-point" data-eid="pane.point" style={at}>
        <motion.div className="ap" {...enter}>
          <i className="ap-ring" />
          <i className="ap-tick" />
          {chip}
        </motion.div>
      </div>
    );
  return (
    <div className="agent-point" data-eid="pane.point" data-edge={edge} style={at}>
      <motion.div className="ap" {...enter}>
        {chip}
      </motion.div>
    </div>
  );
}
