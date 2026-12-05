// A harness pane on the frame-safe entry alone (`proof.ts` check 13): one streamed product, quotes, over `openSocket`, a
// row per symbol.
import "@taji/kit/frame.css";
import { definePlugin, useQuotes } from "@taji/plugin";
import { frame } from "@taji/plugin/frame/boot";

const ITEMS = ["equity:SPY", "equity:AAPL"];

function Quotes() {
  const days = useQuotes(ITEMS);
  return (
    <table data-eid="quotes">
      <tbody>
        {ITEMS.map((item, i) => (
          <tr key={item} data-eid={`quotes.${item}`}>
            <td>{item}</td>
            <td>{days[i]?.last ?? "-"}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

frame(definePlugin({ id: "quotes", panes: [{ kind: "quotes", label: "Quotes", Icon: () => <i />, Body: Quotes }] }));
