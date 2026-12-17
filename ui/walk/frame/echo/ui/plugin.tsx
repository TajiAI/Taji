// `echo`'s framed pane (`frame_gate.sh`): a field and a button posting its own verb `echo/say`, its node `echo`, and a
// probe calling another plugin's verb, `outsider/ask`, showing what it was answered; at load, the packet probe (`probe.ts`);
// and a chart-menu item, `echo.mark`, that says the chart's symbol.
import { useState } from "react";
import { definePlugin, useNode, verb } from "@taji/plugin";
import { type Listeners, probe } from "./probe";

// `probe.json` is the `contained` row's, written before it packs; without one nothing probes.
for (const listeners of Object.values(import.meta.glob<Listeners>("./probe.json", { eager: true, import: "default" }))) probe(listeners);

function Say() {
  const [text, setText] = useState("");
  const [asked, setAsked] = useState("");
  const echo = useNode<{ text: string | null }>("echo");
  return (
    <div data-eid="echo.say" style={{ padding: 12 }}>
      <input data-eid="echo.say.text" value={text} onChange={(e) => setText(e.target.value)} />
      <button type="button" data-eid="echo.say.send" onClick={() => void verb("echo/say", { text })}>
        Say
      </button>
      <p data-eid="echo.said">{echo.data?.text ?? ""}</p>
      <button
        type="button"
        data-eid="echo.probe.ask"
        onClick={() => void verb("outsider/ask", { product: "quotes", query: "symbols=index:$TOY" }).then(({ status, body }) => setAsked(`${status} ${(body as { error?: string }).error ?? ""}`))}
      >
        Ask outsider
      </button>
      <span data-eid="echo.probe.ask.said">{asked}</span>
    </div>
  );
}

export default definePlugin({
  id: "echo",
  panes: [{ kind: "echo.say", label: "Echo", Icon: () => <i />, Body: Say }],
  items: [{ slot: "chart.menu@1", id: "echo.mark", order: 10, label: "Echo: say symbol", run: ({ symbol }) => void verb("echo/say", { text: symbol }) }],
});
