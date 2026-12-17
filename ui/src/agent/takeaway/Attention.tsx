// The agent's attention while it works: one rim over the pane its latest call worked in, gliding to the next; a write pulses it.
import { measure, target, useMeasured, watched } from "./anchor";
import type { Turn } from "./turn";

/** A rim at the pane's measured box; nothing with no `at` or a pane the layout lacks. */
export function Attention({ at }: { at: Turn["at"] }) {
  const [box] = useMeasured(at ? [{ pane: at.pane, price: null }] : [], target, measure, watched);
  if (!at || !box) return null;
  const [left, top, width, height] = box;
  return (
    <div className="ta-attention" data-eid="agent.attention" aria-hidden="true" data-wrote={at.wrote ? "" : undefined} style={{ left, top, width, height }}>
      {at.wrote && <i key={at.call} />}
    </div>
  );
}
