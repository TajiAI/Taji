import { ChevronsUpDown } from "lucide-react";
import { motion } from "motion/react";
import { useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import "./flip.css";

type Face<T extends string> = { id: T; label: string };

const SLOTS = [0, 1, 2, 3];

/**
 * A two- to four-way switch that is its own word: a block turning on its X
 * axis, a word on each of its four sides; a click shows the next. The turn only
 * grows, so the block always rolls the same way, and each side shows the face
 * it is that many quarter turns from the front. `disabled` is why it cannot turn.
 */
export default function Flip<T extends string>({ faces, value, onValueChange, eid, cue = 16, disabled }: {
  faces: readonly Face<T>[];
  value: T;
  onValueChange: (next: T) => void;
  eid: string;
  cue?: number;
  disabled?: string;
}) {
  const n = faces.length;
  const index = Math.max(0, faces.findIndex((face) => face.id === value));
  const turned = useRef(index);
  turned.current += (index - (turned.current % n) + n) % n;
  const turn = turned.current;
  const front = turn % 4;
  const next = faces[(index + 1) % n]!;
  // the block is as wide as the word facing out, so the cue sits beside it, and follows that word when it changes
  const sides = useRef<(HTMLSpanElement | null)[]>([]);
  const [width, setWidth] = useState<number>();
  useLayoutEffect(() => {
    const face = sides.current[front];
    if (!face) return;
    const fit = () => setWidth(face.offsetWidth);
    fit();
    const watch = new ResizeObserver(fit);
    watch.observe(face);
    return () => watch.disconnect();
  }, [front]);
  const spring = { type: "spring", stiffness: 260, damping: 24 } as const;
  return (
    <button
      type="button"
      className="flip"
      // a flip inside a pickable row turns itself, not the row
      onClick={(event) => {
        event.stopPropagation();
        onValueChange(next.id);
      }}
      data-tip={disabled ?? `Show ${next.label}`}
      disabled={disabled !== undefined}
      data-eid={eid}
      data-value={value}
    >
      <motion.span className="flip-stage" initial={false} animate={{ width }} transition={spring}>
        <motion.span className="flip-block" initial={false} animate={{ rotateX: 90 * turn }} transition={spring}>
          {SLOTS.map((slot) => {
            // quarter turns from the front: the side behind it (3) holds the face before
            const ahead = (slot - front + 4) % 4;
            const face = faces[(index + (ahead === 3 ? -1 : ahead) + 2 * n) % n]!;
            return (
              <span
                key={slot}
                ref={(el) => {
                  sides.current[slot] = el;
                }}
                className="flip-face"
                style={{ "--i": slot } as CSSProperties}
                aria-hidden={slot !== front}
              >
                {face.label}
              </span>
            );
          })}
        </motion.span>
      </motion.span>
      <ChevronsUpDown className="flip-cue" size={cue} strokeWidth={1.5} aria-hidden />
    </button>
  );
}
