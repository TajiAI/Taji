// Whose a pane's figures are, said once a pane in its head or foot: `Schwab`, `Yahoo Finance D · Delayed 15m`,
// `Yahoo Finance and FRED`, or `Taji` for what the kernel worked out. A single figure that is another's says so in its own tip.
import { named, useProviders } from "@taji/kit/link/forms";
import type { Delay } from "@taji/kit/state/quote";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import "./source-mark.css";

/** In `by`, what the kernel worked out. */
export const TAJI = "taji";

const AND = new Intl.ListFormat("en", { type: "conjunction" });

/** `by`'s names, once each in its order; null where it names none. */
export function sourceWords(by: readonly (string | null | undefined)[]): string | null {
  const who = [...new Set(by.filter((one) => !!one))].map((one) => (one === TAJI ? "Taji" : named(one!)));
  return who.length ? AND.format(who) : null;
}

export type SourceMarkProps = {
  eid: string;
  /** The product the pane reads (`chains`, `depth`), whose providers may be picked. */
  product: string;
  /** The instrument it is read of, for its class; absent where the read names none. */
  item?: string | null;
  /** Each provider the kernel says served it, and `TAJI`. */
  by: readonly (string | null | undefined)[];
  delay?: Delay | null;
};

export default function SourceMark({ eid, by, delay }: SourceMarkProps) {
  useProviders();
  const words = sourceWords([...by, delay?.provider]);
  if (words === null && !delay) return null;
  return (
    <span className="source-mark" data-eid={eid}>
      {words}
      {delay && <DelayedChip eid={`${eid}.delay`} delay={delay} />}
    </span>
  );
}
