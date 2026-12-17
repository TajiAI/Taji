// `pane_gate.sh`'s mount-budget pane: the time from its frame's navigation to its first commit, in its own text. The gate
// packs this source as `stopwatchpk` and writes it as `stopwatch`, replacing `ID` and, for each written version, `VERSION`.
import { useLayoutEffect, useRef } from "react";
import { definePlugin } from "@taji/plugin";

const ID: string = "stopwatch";
const VERSION: number = 1;

function Board() {
  const at = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    at.current!.textContent = String(performance.now());
  }, []);
  return (
    <p>
      <span data-eid={`${ID}.version`}>{VERSION}</span> <span data-eid={`${ID}.at`} ref={at} />
    </p>
  );
}

export default definePlugin({ id: ID, panes: [{ kind: `${ID}.board`, label: "Stopwatch", Body: Board }] });
