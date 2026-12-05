// The window's one animation frame for the streams' wakes: a socket frame writes its store at once and schedules its
// readers here, so a burst of frames in one task (or one frame's time) wakes each reader once, outside `onmessage`.
// The win is that coalescing. Lanes run in order, `act`, `bars`, `quote`, then `indicator`, each callback once per frame;
// an act itself is a React state write in its handler, committed before any frame; the `act` lane runs what its ack
// releases (a drawing's ghost once the kernel's push has landed, `drawact.ts` `onAck`). `indicators.ts`
// keeps its own frame: flushing with the quotes' commit left Volume columns undrawn until the camera moved (`render.ts`).
// With no `requestAnimationFrame` (the tests, a
// server render) a frame is a `setTimeout(…, 0)`: a macrotask, so a task's frames still coalesce.
export type Lane = "act" | "bars" | "quote" | "indicator";

const LANES: Lane[] = ["act", "bars", "quote", "indicator"];
const lanes: Record<Lane, Set<() => void>> = { act: new Set(), bars: new Set(), quote: new Set(), indicator: new Set() };
let pending = false;

function flush(): void {
  pending = false;
  // Taken whole before any runs: a wake scheduled by a run goes to the next frame.
  const due = LANES.map((lane) => {
    const runs = [...lanes[lane]];
    lanes[lane].clear();
    return runs;
  });
  for (const runs of due)
    for (const run of runs)
      try {
        run();
      } catch (error) {
        // One reader's throw does not stall the others' wakes; it still reaches the console.
        queueMicrotask(() => {
          throw error;
        });
      }
}

/** Runs `run` in the next animation frame, in `lane`'s turn, once however often it is scheduled before then. */
export function schedule(lane: Lane, run: () => void): void {
  lanes[lane].add(run);
  if (pending) return;
  pending = true;
  if (globalThis.requestAnimationFrame) globalThis.requestAnimationFrame(flush);
  else setTimeout(flush, 0);
}
