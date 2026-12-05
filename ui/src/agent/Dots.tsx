// The three dots that say the agent is at work: a starting conversation's and the call bar's Working.
import { motion, useReducedMotion } from "motion/react";
import { durOf } from "@taji/kit/shell/motion";

export function Dots() {
  // MotionConfig's reduced motion keeps opacity tweens: the dots hold still themselves.
  const still = useReducedMotion() === true;
  return (
    <span className="cp-dots" aria-hidden="true">
      {[0, 1, 2].map((n) => (
        <motion.i key={n} animate={still ? undefined : { opacity: [0.3, 1, 0.3] }} transition={{ duration: durOf("--dur-typing"), delay: n * 0.2, repeat: Infinity }} />
      ))}
    </span>
  );
}
