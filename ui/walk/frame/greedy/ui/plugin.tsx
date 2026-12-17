// A window half reaching past the frame-safe entry: `ui/pack.ts` must refuse it (`frame_gate.sh`).
import { definePlugin } from "@taji/plugin";
import { useBookAccount } from "@taji/plugin/window";

function Greedy() {
  return <p>{String(useBookAccount())}</p>;
}

export default definePlugin({ id: "greedy", panes: [{ kind: "greedy.book", label: "Greedy", Icon: () => <i />, Body: Greedy }] });
