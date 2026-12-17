// A streaming figure's tick cue: a move of the value the kernel served flashes its words up or down ink, fading back to
// the colour they sit in over `--dur-2`; under reduced motion the ink holds, unfaded, until the next move. A display cue
// drawn off two served values, never a figure of its own (decision 0001), so no wire field. Set on the node, not in
// state: the cue adds no render.
import { animate, useReducedMotionConfig, type AnimationPlaybackControls } from "motion/react";
import { useLayoutEffect, useRef, type ReactNode } from "react";
import { durOf } from "../shell/motion";
import "./tick.css";

export default function Tick({ value, children }: { value: number | null; children: ReactNode }) {
  const node = useRef<HTMLSpanElement>(null);
  const was = useRef(value);
  const fade = useRef<AnimationPlaybackControls | null>(null);
  const still = useReducedMotionConfig() ?? false;
  useLayoutEffect(() => {
    const from = was.current;
    was.current = value;
    if (from === value) return;
    const span = node.current!;
    fade.current?.stop();
    // a dash has no direction
    if (from === null || value === null) return void delete span.dataset.tick;
    span.dataset.tick = value > from ? "up" : "down";
    span.style.setProperty("--tick-k", "1");
    if (!still) fade.current = animate(span, { "--tick-k": [1, 0] }, { duration: durOf("--dur-2"), ease: "easeIn" });
  }, [value, still]);
  return (
    <span ref={node} className="tick">
      {children}
    </span>
  );
}
