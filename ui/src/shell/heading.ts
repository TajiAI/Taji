import { useEffect, useRef } from "react";

/**
 * A view the user opens (the left bar, the account menu) takes keyboard and screen-reader focus to its page's heading,
 * not the control that is gone; the returned call marks the next view change as that. A view that arrives unasked
 * (an import ask, a refusal) leaves focus where it is. A desk has no heading and leaves it too.
 */
export function useArrival(view: string): () => void {
  // The view the user asked from: arriving at any other takes the focus.
  const asked = useRef<string | null>(null);
  useEffect(() => {
    if (asked.current === null || asked.current === view) return;
    asked.current = null;
    document.querySelector<HTMLElement>('.fr-center h1[tabindex="-1"]')?.focus({ preventScroll: true });
  }, [view]);
  return () => {
    asked.current = view;
  };
}
