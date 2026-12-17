import { definePlugin } from "@taji/plugin";
import { sortBy } from "lodash";

function Board() {
  return <p>{sortBy(["QQQ", "SPY"]).join(" ")}</p>;
}

export default definePlugin({ id: "moves", panes: [{ kind: "moves.board", label: "Moves", Body: Board }] });
