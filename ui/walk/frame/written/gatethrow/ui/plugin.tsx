// `pane_gate.sh`'s throwing pane: its body throws as it renders; the gate finds the throw's line by its message.
import { definePlugin } from "@taji/plugin";

function Board(): never {
  throw new Error("gatethrow threw on purpose");
}

export default definePlugin({ id: "gatethrow", panes: [{ kind: "gatethrow.board", label: "Throw", Body: Board }] });
