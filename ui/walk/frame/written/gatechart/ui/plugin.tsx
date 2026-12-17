// `pane_gate.sh`'s written `Chart` pane: a treemap of two rows, the first's value the figure the gate plants in
// `plugin.gatechart.figure`, so a text read finds it in a rect's label.
import { definePlugin, setting } from "@taji/plugin";
import { Chart, treemap } from "@taji/plugin/chart";

type Row = { name: string; value: number };

function Board() {
  const rows = { length: 2, name: ["planted", "other"], value: Float64Array.of(setting("plugin.gatechart.figure", 0), 100) };
  return (
    <div style={{ width: "100%", height: "100%" }}>
      <Chart<Row> rows={rows} label="gatechart" shapes={(size, tokens) => treemap<Row>(rows, { size: "value", labels: ["name"] }, size, tokens)} />
    </div>
  );
}

export default definePlugin({ id: "gatechart", panes: [{ kind: "gatechart.board", label: "Chart", Body: Board }] });
