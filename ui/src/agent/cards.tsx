// A reply's card for a tool call that placed or changed a pane: the `acted` row of `GET /read/events` whose `call` is the
// tool call's id, on the open desk, names it. The card names the pane (its kind's icon and label, its symbol) with Show,
// which focuses it, first switching to the layout that holds it; it is never dragged, since the act already placed the pane.
// A miss draws no card. A view's card (`taji.view`) draws the view itself under its name, a window on it that scrolls, with
// Pop out and Keep where it is an answer still in no layout, Show where one holds it, and the kind's own tools (Eject to
// TSX); a view whose answer is open in this window is its name alone, so one copy draws. A view still being written
// (`drawing.ts`) is its name alone beside the answer that draws it; the phone, which has none, draws it here.
import { memo } from "react";
import { useNode, type PaneProps } from "@taji/plugin";
import { panes } from "@taji/plugin/host";
import { useCompact } from "@taji/kit/shell/compact";
import { textOf } from "@taji/kit/state/item";
import type { LayoutNode, LayoutRow } from "@taji/kit/shell/layout";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Button } from "@/components/ui/button";
import { Reloadable } from "../failed";
import { useAnswerOpen } from "../shell/Answers";
import { pickLayout } from "../shell/LayoutTabs";
import { focusPane, followedChartOf, keepAnswer, refusedLine, wordOf } from "../shell/layout";
import { paneOfCall, setDrawn, useDrawing } from "./drawing";
import type { Posted } from "./transcript";

/** An `/read/events` row, as much of it as a card reads. */
type Acted = { kind: string; call: string | null; desk: string | null; node: string | null };
export type PaneAct = { paneId: number; kind: string; symbol: string | null };

const PLACED = /^desk\/[^/]+\/layout\/(add_pane|popup)$/;
const CHARTED = /^desk\/[^/]+\/chart\/(?:(\d+)\/)?set_(?:symbol|timeframe)$/;
/** A chart act's answered node names its pane only while the layout holds several charts (`chart_path`, `tree/mod.rs`). */
const CHART_NODE = /\/chart\/(\d+)\//;

/**
 * The pane an act placed or changed: a layout act's answered pane id where its result carries it, else the layout's one
 * pane of the act's kind (a popup's, the popup); a chart act's pane off its route, its body or its answered node, else
 * the layout's one chart. Null for another act, or where no one pane matches.
 */
export function paneOf(posted: Posted, acted: Acted, layout: LayoutNode): PaneAct | null {
  const only = (kind: string) => {
    const rows = layout.panes.filter((row) => row.kind === kind);
    return rows.length === 1 ? rows[0]!.paneId : null;
  };
  const kindOf = (paneId: number | null) => layout.panes.find((row) => row.paneId === paneId)?.kind;
  const placed = PLACED.exec(posted.route);
  const charted = CHARTED.exec(posted.route);
  let kind = "chart";
  let paneId: number | null;
  if (placed) {
    if (typeof posted.body.kind === "string") kind = posted.body.kind;
    const popup = placed[1] === "popup" && kindOf(layout.popup) === kind ? layout.popup : null;
    paneId = posted.panes?.[0] ?? popup ?? only(kind);
  } else if (charted) {
    const named = charted[1] ?? posted.body.pane_id ?? CHART_NODE.exec(acted.node ?? "")?.[1];
    paneId = named == null ? only("chart") : Number(named);
  } else return null;
  if (paneId === null) return null;
  const row = layout.panes.find((one) => one.paneId === paneId);
  const symbol = row?.symbol ?? (typeof posted.body.symbol === "string" ? posted.body.symbol : null);
  return { paneId, kind: row?.kind ?? kind, symbol: symbol && textOf(symbol) };
}

/**
 * The card under tool call `call`'s row. A pane a layout holds has Show, which picks that layout first where it is not the
 * active one, a refusal said on the card; a pane no layout holds says Closed. Memoised: another call's frame renders none of it.
 */
export const PaneCard = memo(function PaneCard({ deskId, call, posted }: { deskId: string; call: string; posted: Posted }) {
  const acted = useNode<{ rows: Acted[] }>("events").data?.rows.find((row) => row.kind === "acted" && row.call === call && row.desk === deskId);
  const layout = useNode<LayoutNode>(`desk/${deskId}/layout`).data;
  const layouts = useNode<LayoutRow[]>(`desk/${deskId}/layouts`).data;
  const [said, say] = useSaid();
  const compact = useCompact() !== null;
  const { drawing, landed } = useDrawing(deskId, layout?.answers, call);
  // A view drawn as it was written is known by its call before the kernel's `acted` row is read.
  const drawn = landed?.paneId ?? paneOfCall(deskId, call);
  const pane = drawn !== null ? { paneId: drawn, kind: "taji.view", symbol: null } : acted && layouts && layout ? paneOf(posted, acted, layout) : null;
  const beside = useAnswerOpen(deskId, pane?.paneId);
  if (!pane && !drawing) return null;
  const paneId = pane?.paneId ?? 0;
  const kind = pane?.kind ?? "taji.view";
  const registered = panes().find((one) => one.kind === kind);
  const holder = layouts?.find((row) => row.panes.includes(paneId));
  const show = async () => {
    say(null);
    const refused = holder && !holder.active ? await pickLayout(deskId, holder.id) : null;
    say(refused ?? refusedLine(await focusPane(deskId, paneId)));
  };
  const answer = layout?.answers?.find((one) => one.pane_id === paneId);
  // Landed on the window, its answer opens in this same commit: the card never draws a copy for the one before it says so.
  const inside = compact || !(drawing || landed || beside);
  const viewed = kind === "taji.view" && inside ? (drawing ?? answer ?? layout?.panes.find((one) => one.paneId === paneId)) : undefined;
  const open = holder !== undefined || answer !== undefined || viewed !== undefined;
  const card = (view?: PaneProps) => (
    <div className="cp-pane-card" data-eid="agent.pane.card" data-pane={pane?.paneId}>
      {registered && <registered.Icon />}
      <span className="cp-pane-name">
        {(kind === "taji.view" && (drawing ?? answer)?.title) || (registered?.label ?? wordOf(kind))}
        {pane?.symbol && <span className="cp-pane-sym"> {pane.symbol}</span>}
      </span>
      <Said role="alert" className="cp-pane-said" data-eid="agent.pane.said" said={said} />
      {view && registered?.Tools && <registered.Tools {...view} />}
      {view && answer && (
        <Button size="sm" variant="outline" data-eid="agent.pane.keep" onClick={() => void keepAnswer(deskId, paneId).then(say)}>
          Keep
        </Button>
      )}
      {drawing ? null : open ? (
        <Button size="sm" variant="outline" data-eid="agent.pane.show" onClick={() => void show()}>
          {view && answer ? "Pop out" : "Show"}
        </Button>
      ) : (
        <span className="cp-pane-gone">Closed</span>
      )}
    </div>
  );
  if (!viewed || !registered || !layout) return card();
  const chart = followedChartOf(layout, paneId);
  const view: PaneProps = {
    deskId,
    chart: chart === null ? null : `desk/${deskId}/chart/${chart}`,
    place: `${deskId}/${pane?.paneId ?? call}/card`,
    paneId,
    props: viewed.props,
    active: false,
    maximized: false,
    onMaximize: null,
    onParam: drawing ? (name, value) => setDrawn(deskId, name, value) : undefined,
    linked: false,
  };
  return (
    <div className="cp-pane-viewed" data-eid="agent.pane.view">
      {card(drawing ? undefined : view)}
      <div className="cp-pane-view" data-writing={drawing !== null || undefined}>
        <Reloadable>
          <registered.Body {...view} />
        </Reloadable>
      </div>
    </div>
  );
});
