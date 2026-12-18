// An account row's `state` in the user's words (`RowState`), a provider's that did not seat (`Unseated`), and a running agent hand-off on a flow (`HandRow`).
import { CircleAlert, Lock } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { durOf } from "@taji/kit/shell/motion";
import type { AccountRow } from "@taji/plugin";
import type { Form } from "@taji/kit/link/forms";
import HandStrip from "../agent/HandStrip";
import type { Flow } from "../link/flows";
import { openLink } from "../link/Sheet";
import Act from "@taji/kit/ui/Act";

/** A row whose flow an agent is linking: the hand's row face; a press runs `onPress`, else opens that flow's sheet. `flow.hand` is set. */
export function HandRow({ flow, onPress }: { flow: Flow; onPress?: () => void }) {
  return (
    <Act
      className="prov-link"
      eid={`hand.${flow.form}`}
      onClick={(event) => {
        event.stopPropagation();
        if (onPress) onPress();
        else openLink(flow.form as Form);
      }}
    >
      <HandStrip hand={flow.hand!} size="row" />
    </Act>
  );
}

/** A provider whose source did not seat: Off where its plugin is turned off, else Not running. */
export function Unseated({ off }: { off: boolean }) {
  if (!off) return <RowState state="not_running" />;
  return (
    <span className="mark">
      <span className="glyph ring" />
      Off
    </span>
  );
}

export default function RowState({ state }: { state: AccountRow["state"] | "not_running" }) {
  // MotionConfig's reduced motion keeps opacity tweens: the connecting dot holds still itself.
  const still = useReducedMotion() === true;
  if (state === "bound")
    return (
      <span className="linked">
        <span className="dot" />
        Linked
      </span>
    );
  if (state === "connecting")
    return (
      <span className="linked connecting">
        <motion.span className="dot" animate={still ? undefined : { opacity: [1, 0.3, 1] }} transition={{ duration: durOf("--dur-connecting"), repeat: Infinity }} />
        Connecting
      </span>
    );
  if (state === "locked")
    return (
      <span className="mark">
        <Lock size={16} strokeWidth={1.75} aria-hidden />
        Vault locked
      </span>
    );
  if (state === "failed" || state === "not_running")
    return (
      <span className="mark failed">
        <CircleAlert size={16} strokeWidth={1.75} aria-hidden />
        {state === "not_running" ? "Not running" : "Failed"}
      </span>
    );
  return (
    <span className="mark">
      <span className="glyph ring" />
      Not bound
    </span>
  );
}
