// The surfaces Esc closes, in the order they opened: the topmost closes first (`keys.ts` escape). A layout pane never registers.
import { useEffect, useRef } from "react";

const stack: (() => void)[] = [];
let onDepth: ((depth: number) => void) | null = null;

export function listenOverlays(fn: ((depth: number) => void) | null): void {
  onDepth = fn;
}

/** Registers an overlay as the topmost until `on` goes false or the caller unmounts; `close` is read fresh at the key. */
export function useOverlay(close: () => void, on = true): void {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!on) return;
    const entry = () => latest.current();
    stack.push(entry);
    onDepth?.(stack.length);
    return () => {
      stack.splice(stack.indexOf(entry), 1);
      onDepth?.(stack.length);
    };
  }, [on]);
}

/** Closes the topmost overlay; false where none is open. */
export function closeTopmost(): boolean {
  const top = stack.at(-1);
  top?.();
  return top !== undefined;
}
