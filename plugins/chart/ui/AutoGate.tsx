// The auto timeframe's gate: liquikit's tab bar (upstream `Tabs.Bar`, `tabs.tsx`) holding the ladder's nearby rungs,
// centred on the plot, shown while a zoom nears a switch. Its lens lifts in the detent and leans toward the next rung
// with the depth; liquikit's own spring carries it onto the rung on the crossing, or back released short. Only the gate
// moves; the bars never animate.
import { AnimatePresence, motion, useMotionValueEvent, useReducedMotion, type MotionValue } from "motion/react";
import { useEffect, useRef } from "react";
import { GlassPane, GlassSegmentedSurface, type LensProfile, type UseGlassSegmentedResult } from "@taji/kit/liquikit/glass";
import { useKeymap } from "@taji/kit/shell/keymap";
import { gateHint } from "./autozoom";
import { intervalWord } from "@taji/kit/chart/interval";
import { durOf } from "@taji/kit/shell/motion";

/** A segment's width, px. */
const SEG = 56;
/** The lens's stretch at the edge, in segments: its leading edge's reach into the next rung. */
const REACH = 0.75;
/** Upstream's `BAR_LENS` and `BAR_PRESS_SCALE`. */
const LENS: Partial<LensProfile> = { restEdgeShadow: "none", magnification: 1.12, domeLength: 0, softness: 0.3, base: 8 };
const PRESS_SCALE = 1.55;
/** How long the gate stays once the zoom rests: liquikit's spring carrying the lens back, or onto where a switch landed. */
export const GATE_HOLD_MS = 360;

/** The window's haptic (`window.taji.haptic`, the app's bridge); a no-op in a browser. */
export const haptic = (kind: "level" | "alignment") => (window as unknown as { taji?: { haptic?: (kind: string) => void } }).taji?.haptic?.(kind);

/**
 * The gate shown: its `rungs`, the one the pane is on (`from`) and the one past the edge (`to`), as indices into them;
 * `near` while the zoom is in the detent, `crossed` once past the edge, `short` once it rested without crossing.
 */
export type Gate = { rungs: string[]; from: number; to: number; phase: "near" | "crossed" | "short" };

/** The rubber band: the leading edge follows the depth with resistance, `REACH` segments at the edge. */
const stretch = (depth: number) => (REACH * (1 - 1 / (1 + 1.5 * depth))) / (1 - 1 / 2.5);

export default function AutoGate({ gate, depth }: { gate: Gate | null; depth: MotionValue<number> }) {
  return <AnimatePresence>{gate && <Bar key={gate.rungs.join()} gate={gate} depth={depth} />}</AnimatePresence>;
}

/** The lens dragged from rung `from` toward `to` at depth `d`: its width and centre, px in the row (`press.drag`, liquikit's drag). */
function lean(press: UseGlassSegmentedResult["press"] | undefined, from: number, to: number, d: number): void {
  if (!press) return;
  const reach = SEG * stretch(d);
  press.dragWidth.set(SEG + reach);
  press.drag.set(SEG * (from + 0.5) + (Math.sign(to - from) * reach) / 2);
}

function Bar({ gate, depth }: { gate: Gate; depth: MotionValue<number> }) {
  useKeymap();
  const still = useReducedMotion() ?? false;
  const controls = useRef<UseGlassSegmentedResult>(null);
  useMotionValueEvent(depth, "change", (d) => {
    if (!still && gate.phase === "near") lean(controls.current?.press, gate.from, gate.to, d);
  });
  useEffect(() => {
    const c = controls.current;
    // Under reduced motion the lens never lifts, as liquikit's own press.
    if (!c || still) return;
    if (gate.phase === "near") {
      c.setPressed(true);
      lean(c.press, gate.from, gate.to, depth.get());
      return;
    }
    if (!Number.isNaN(c.press.drag.get())) c.press.drag.set(Number.NaN);
    c.setPressed(false);
  }, [gate.phase, gate.from, gate.to]);
  const dur = { duration: durOf("--dur-2"), ease: "easeOut" } as const;
  return (
    <motion.div
      className="az-gate"
      data-eid="pane.autogate"
      aria-hidden
      style={{ x: "-50%", y: "-50%", ["--az-seg" as string]: `${SEG}px` }}
      initial={{ scale: 0.85 }}
      animate={{ scale: 1, transition: dur }}
      exit={{ scale: 0.85, transition: dur }}
    >
      <GlassPane radius="capsule" refraction="always">
        <div className="az-inner">
          <GlassSegmentedSurface
            className="az-row"
            options={gate.rungs.map((rung) => ({ value: rung, label: intervalWord(rung) }))}
            selected={[gate.phase === "crossed" ? gate.to : gate.from]}
            height={40}
            inset={0}
            pressScale={PRESS_SCALE}
            lens={LENS}
            controlsRef={controls}
          />
        </div>
      </GlassPane>
      <div className="az-hint">{gateHint()}</div>
    </motion.div>
  );
}
