// `pane_gate.sh`'s asking pane: its button asks about one synthetic row and draws how the ask answered.
import { useState } from "react";
import { ask, definePlugin, Refused } from "@taji/plugin";

function Board() {
  const [said, setSaid] = useState("not asked");
  const onClick = () =>
    ask({ text: "Why is this row moving?", rows: [{ symbol: "equity:QRV" }] }).then(
      () => setSaid("asked"),
      (e: unknown) => setSaid(e instanceof Refused ? `refused ${e.status} ${(e.body as { error?: string } | null)?.error}` : String(e)),
    );
  return (
    <div>
      <button type="button" data-eid="gateask.ask" onClick={onClick}>
        Ask about QRV
      </button>
      <p data-eid="gateask.said">{said}</p>
    </div>
  );
}

export default definePlugin({ id: "gateask", panes: [{ kind: "gateask.board", label: "Ask", Body: Board }] });
