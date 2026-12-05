// A live status region that stays mounted and swaps its text (`said.css`),
// taking no room while empty so screen readers announce updates.
import { type HTMLAttributes, type ReactNode, useCallback, useRef, useState } from "react";
import "./said.css";

type Tag = "span" | "p" | "div";

export type SaidValue = { text: string; n: number };

/** Stateful live-region line whose monotonic counter forces re-announcement even on repeated identical text. */
export function useSaid(initial: string | null = null): readonly [SaidValue | null, (text: string | null) => void] {
  const seq = useRef(initial ? 1 : 0);
  const [said, setSaid] = useState<SaidValue | null>(initial ? { text: initial, n: 1 } : null);
  const say = useCallback((text: string | null) => {
    setSaid(text ? { text, n: ++seq.current } : null);
  }, []);
  return [said, say] as const;
}

/** A live region (`role="status"` by default, or `"alert"`) that stays in the tree while empty; keeps the site's `className` and tag. */
export default function Said({
  as: Tag = "span",
  role = "status",
  said,
  className,
  children,
  ...rest
}: HTMLAttributes<HTMLElement> & {
  as?: Tag;
  role?: "status" | "alert";
  said?: SaidValue | null;
  children?: ReactNode;
}) {
  const body = children === false || children === "" ? null : children;
  return (
    <Tag role={role} className={className ? `said-live ${className}` : "said-live"} {...rest}>
      {said ? <span key={said.n}>{said.text}</span> : body}
    </Tag>
  );
}
