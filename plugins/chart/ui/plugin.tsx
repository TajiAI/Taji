// The chart: its panes (the chart under its head's tools and over its own bottom bar, on the phone under its chip row
// and on its side alone; Alerts, the Data table), its top-bar fills, and what other plugins and the window `run` of it.
import { useCallback, useRef, useState } from "react";
import { ChartCandlestick, Table2 } from "lucide-react";
import { definePlugin, type PaneProps } from "@taji/plugin";
import { useCompact } from "@taji/kit/shell/compact";
import { openPane } from "@taji/plugin/window";
import { lucide } from "@taji/kit/ui/lucide";
import * as G from "@taji/kit/shell/tbglyphs";
import AlertsPanel, { wantAlert } from "./alerts/AlertsPanel";
import { apiOf, setApi } from "./apis";
import { Left, Right } from "./Bar";
import Head from "./Head";
import { askSearch } from "./toolbar";
import BottomBar from "./BottomBar";
import Chips from "./Chips";
import { openSettings } from "./ChartSettings";
import { wantSelected } from "./focus";
import Pane, { type PaneApi } from "./Pane";
import Preview, { AlertsPreview, TablePreview } from "./Preview";
import TableView, { wantDownload } from "./TableView";
import { autoTimeframe } from "./toasts";

/** The pane, then its bottom bar; on the phone its chip row, then the pane. Each is `.pane`'s own child. On the phone
 *  `onMaximize` is the frame's theatre. */
function ChartPane({ deskId, chart, paneId, active, maximized, onMaximize }: PaneProps) {
  const compact = useCompact();
  const node = `desk/${deskId}/chart/${paneId}`;
  const [draw, setDraw] = useState(false);
  const desk = useRef(deskId);
  desk.current = deskId;
  const register = useCallback((id: number, api: PaneApi | null) => setApi(`desk/${desk.current}/chart/${id}`, api), []);
  // A pane is a desk's.
  if (deskId === null) return null;
  return (
    <>
      {compact === "compact" && <Chips deskId={deskId} chart={node} active={active} draw={draw} onDraw={setDraw} onExpand={onMaximize} />}
      <Pane deskId={deskId} paneId={paneId} active={active} watched={chart === node} register={register} onSymbolKey={askSearch} compact={compact} />
      {/* Maximize shows the focused pane, so this one is focused before the toggle (`Canvas` builds `onMaximize`). */}
      {!compact && <BottomBar chart={node} pane={() => apiOf(node)} maximized={maximized} onMaximize={onMaximize} active={active} />}
    </>
  );
}

export default definePlugin({
  id: "chart",
  panes: [
    { kind: "chart", label: "Chart", Icon: lucide(ChartCandlestick), Preview, size: { min: { w: 280, h: 160 } }, Body: ChartPane, Tools: Head, link: true, bare: true, keep: true },
    { kind: "alerts", label: "Alerts", Icon: G.Alarm, Preview: AlertsPreview, Body: AlertsPanel },
    { kind: "table", label: "Data table", Icon: lucide(Table2), Preview: TablePreview, size: { w: 960, h: 600 }, link: true, Body: TableView },
  ],
  fills: [
    { slot: "toolbar.left@1", order: 10, Body: Left },
    { slot: "toolbar.right@1", order: 10, Body: Right },
  ],
  commands: {
    "chart.showTable@1": () => openPane("table"),
    "chart.downloadData@1": () => {
      wantDownload();
      openPane("table");
    },
    "chart.openSettings@1": ({ chart, tab }) => openSettings(chart, tab),
    "chart.wantAlert@1": wantAlert,
    "chart.wantSelected@1": wantSelected,
    "chart.autoTimeframe@1": ({ chart }) => autoTimeframe(chart),
  },
});
