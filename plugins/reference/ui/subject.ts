import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { useNode } from "@taji/plugin";

export type Subject<T> = {
  show: (next: T | null) => void;
  take: () => T | null;
  clear: () => void;
  subscribe: (hear: () => void) => () => void;
};

/** A single-slot subject store whose `show(nonNull)` opens/focuses its pane until a mounted pane claims it. */
export function subjectStore<T>(open: () => void): Subject<T> {
  let shown: T | null = null;
  const heard = new Set<() => void>();
  const put = (next: T | null) => {
    if (shown === next) return;
    shown = next;
    for (const hear of heard) hear();
  };
  return {
    show(next) {
      put(next);
      if (next !== null) open();
    },
    take: () => shown,
    clear: () => put(null),
    subscribe(hear) {
      heard.add(hear);
      return () => heard.delete(hear);
    },
  };
}

const UNSET = Symbol();

/** Claims `subject`'s named subject into local state and clears the store; resets to `null` (falling back to the
 *  pane's `chart`'s symbol) when that chart's symbol changes. */
export function usePaneSubject<T>(subject: Subject<T>, chart: string | null) {
  const asked = useSyncExternalStore(subject.subscribe, subject.take, subject.take);
  const [picked, setPicked] = useState<T | null>(asked);
  const view = useNode<{ symbol?: string | null }>(chart ? `${chart}/view` : null);
  const symbol = view.data?.symbol ?? null;
  const last = useRef<string | null | typeof UNSET>(UNSET);

  useEffect(() => {
    if (asked !== null) {
      setPicked(asked);
      subject.clear();
      if (!view.pending) last.current = symbol;
      return;
    }
    if (view.pending) return;
    if (last.current === UNSET) {
      last.current = symbol;
      return;
    }
    if (last.current !== symbol) {
      last.current = symbol;
      setPicked(null);
    }
  }, [asked, symbol, view.pending, subject]);

  return { picked, setPicked, symbol, pending: view.pending } as const;
}
