// `pane_gate.sh`'s painting pane: its count goes up on each animation frame, so a frozen frame shows as a count standing still.
import { useEffect, useRef } from "react";
import { definePlugin } from "@taji/plugin";

function Board() {
  const count = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    let n = 0;
    let next = requestAnimationFrame(function tick() {
      count.current!.textContent = String(++n);
      next = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(next);
  }, []);
  return <span data-eid="gate_tick.count" ref={count} />;
}

export default definePlugin({ id: "gate_tick", panes: [{ kind: "gate_tick.board", label: "Tick", Body: Board }] });
