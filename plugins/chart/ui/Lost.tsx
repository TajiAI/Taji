import { useRef, useState } from "react";

/**
 * A lost GPU device or context (a GPU process crash, a driver reset) leaves a dead canvas: `remount` makes a fresh one.
 * A loss within 10 s of the last is not remounted, never a loop (WebGL's context cap evicts the oldest context, which a
 * fresh one would evict back): `dead` says so, and `retry` remounts on the user's word.
 */
export function useLoss(remount: () => void) {
  const last = useRef(-Infinity);
  const [dead, setDead] = useState(false);
  return {
    dead,
    lost() {
      const now = performance.now();
      if (now - last.current < 10_000) return setDead(true);
      last.current = now;
      remount();
    },
    retry() {
      last.current = -Infinity;
      setDead(false);
      remount();
    },
    /** A renderer is being made: the pane is no longer dead. */
    clear: () => setDead(false),
  };
}

export function Lost({ onRetry }: { onRetry: () => void }) {
  return (
    <div className="pane-lost" role="alert" data-eid="pane.lost">
      <span>The chart's GPU was lost and drawing stopped.</span>
      <button type="button" data-eid="pane.lost.retry" onClick={onRetry}>
        Retry
      </button>
    </div>
  );
}
