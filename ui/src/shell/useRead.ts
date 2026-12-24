import { useCallback, useLayoutEffect, useRef, type MouseEvent } from "react";

/** How long what is drawn has stood before it takes a press, in ms: the next card, the second step and the
 *  act a button turns into come under a pointer that may be pressing again, and a press must answer what was read. */
export const READ_MS = 500;

/** Drops each click inside it until `what` has stood for `READ_MS`; `moved` starts the wait again. */
export function useRead(what: string) {
  const since = useRef(0);
  const moved = useCallback(() => void (since.current = performance.now()), []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `what` changing is what starts the wait again
  useLayoutEffect(moved, [what]);
  const onClickCapture = (event: MouseEvent) => {
    if (performance.now() - since.current < READ_MS) event.stopPropagation();
  };
  return { moved, onClickCapture };
}
