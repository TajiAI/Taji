// `pane_gate.sh`'s looping pane: it paints once, then never yields its frame's thread again.
import { useEffect } from "react";
import { definePlugin } from "@taji/plugin";

function Board() {
  useEffect(() => {
    setTimeout(() => {
      let n = 0;
      while (n >= 0) n = (n + 1) % 1000;
    }, 500);
  }, []);
  return <p data-eid="gateloop.drawn">gateloop drew, then loops</p>;
}

export default definePlugin({ id: "gateloop", panes: [{ kind: "gateloop.board", label: "Loop", Body: Board }] });
