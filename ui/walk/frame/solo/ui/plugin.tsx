// `solo`, a window half with no process (`frame_gate.sh`): `solo.hello` draws one row, `solo.chart` a `Chart` of a fixed
// set of rows, a treemap of three groups, for the `installed` row.
import { useMemo, useState } from "react";
import { definePlugin } from "@taji/plugin";
import { Chart, treemap, type Units } from "@taji/plugin/chart";
import { columnsOf } from "@taji/plugin/layer";

function Hello() {
  return <p data-eid="solo.hello">Hello from solo</p>;
}

type Row = { symbol: string; sector: string; cap: number; change: number };
const ROWS: Row[] = [
  { symbol: "AAPL", sector: "Technology", cap: 3_400e9, change: 1.2 },
  { symbol: "MSFT", sector: "Technology", cap: 3_100e9, change: -0.6 },
  { symbol: "NVDA", sector: "Technology", cap: 2_900e9, change: 2.8 },
  { symbol: "JPM", sector: "Financials", cap: 640e9, change: -2.7 },
  { symbol: "V", sector: "Financials", cap: 560e9, change: 0.1 },
  { symbol: "BAC", sector: "Financials", cap: 320e9, change: -1.1 },
  { symbol: "XOM", sector: "Energy", cap: 480e9, change: 0.7 },
  { symbol: "CVX", sector: "Energy", cap: 280e9, change: -0.3 },
];
const UNITS: Units<Row> = { cap: "usd", change: { unit: "percent", signed: true } };

function Sectors() {
  const rows = useMemo(() => columnsOf(ROWS, ["cap", "change"], [], ["symbol", "sector"]), []);
  const [picked, setPicked] = useState("");
  return (
    <div style={{ display: "grid", gridTemplateRows: "1fr auto", height: "100%" }}>
      <Chart
        label="Solo's map"
        onPick={(row) => setPicked(ROWS[row]!.symbol)}
        rows={rows}
        shapes={(size, tokens) => treemap(rows, { size: "cap", group: "sector", colour: "change", labels: ["symbol", "change"] }, size, tokens)}
        tip={["symbol", "sector", "cap", "change"]}
        units={UNITS}
      />
      <p data-eid="solo.chart.picked">{picked}</p>
    </div>
  );
}

export default definePlugin({
  id: "solo",
  panes: [
    { kind: "solo.hello", label: "Hello", Icon: () => <i />, Body: Hello },
    { kind: "solo.chart", label: "Map", Icon: () => <i />, Body: Sectors },
  ],
});
