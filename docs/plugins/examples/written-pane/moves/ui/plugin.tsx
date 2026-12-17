import { definePlugin, useQuotes } from "@taji/plugin";
import { Row } from "./row";

const ITEMS = ["equity:SPY", "equity:QQQ"];

function Board() {
  const quotes = useQuotes(ITEMS);
  return (
    <table style={{ width: "100%", padding: 12, fontFamily: "var(--mono)" }}>
      <thead>
        <tr><th>Symbol</th><th>Last</th><th>Change</th><th>Change %</th></tr>
      </thead>
      <tbody>
        {ITEMS.map((item, i) => <Row key={item} item={item} quote={quotes[i]} />)}
      </tbody>
    </table>
  );
}

export default definePlugin({ id: "moves", panes: [{ kind: "moves.board", label: "Moves", Body: Board }] });
