// A mini-monitor's page (`?view=monitor&desk=<id>&pane=<n>`, `window/src/main.ts` `openMonitor`): one pane of a desk, active or
// not, alone under a thin head of its written-plugin mark, its title and Stay on top. The window's title bar closes it. An act
// that needs what only the main window draws (the link sheet, the composer, another pane) says so in the head.
import { Pin, PinOff } from "lucide-react";
import { useEffect, useState } from "react";
import { Refused, sayRefused, useNode } from "@taji/plugin";
import { bindShell, onRefused, useRegistry } from "@taji/plugin/host";
import { sayNote, useUndoNote } from "@taji/plugin/window";
import type { LayoutNode, LayoutRow } from "@taji/kit/shell/layout";
import Tip from "@taji/kit/shell/Tip";
import { reachLine, useLink } from "@taji/kit/state/link";
import { onAskPrompt } from "../agent/composer";
import { closeLink, useLinkOpen } from "../link/Sheet";
import { openedQuery } from "./asked";
import Installed from "./installed";
import { tabWord } from "./layout";
import { monitors, TradesMark, WrittenMark } from "./PaneHead";
import { drawnState, PaneUnder, propsOf } from "./PaneState";
import "./shell.css";
import "./frame.css";
import "./monitor.css";

const ELSEWHERE = "Do this in Taji's main window.";

/** What the head says: the link down or stale, else the window's note: a pane's line, a refused act's words, `ELSEWHERE`. */
function useSaid(): { text: string; refused: boolean } | null {
  const note = useUndoNote();
  const unreached = reachLine(useLink(), "Figures may be old.");
  const linking = useLinkOpen();
  useEffect(() => {
    if (!linking) return;
    closeLink();
    sayRefused(ELSEWHERE);
  }, [linking]);
  useEffect(() => {
    const elsewhere = () => sayRefused(ELSEWHERE);
    const offs = [
      bindShell({ say: sayNote, openLink: elsewhere, unlockAgain: elsewhere, openPane: elsewhere, openView: elsewhere, pickSymbol: async () => (elsewhere(), null) }),
      onAskPrompt(elsewhere),
      onRefused(({ line, words }) => sayRefused(`${line}: ${words}`)),
    ];
    return () => offs.forEach((off) => off());
  }, []);
  return unreached ? { text: unreached, refused: true } : note;
}

/** The sentence in place of a pane its desk's layout does not hold; null while the desk's layouts are read. */
function useGone(deskId: string, paneId: number, missing: boolean): string | null {
  const { data, error } = useNode<LayoutRow[]>(missing ? `desk/${deskId}/layouts` : null);
  if (!missing || (!data && !error)) return null;
  // The kernel serves the panes of a desk's active layout alone.
  const on = data?.find((row) => !row.active && row.panes.includes(paneId));
  return on ? `This pane is on ${on.name}, which its desk is not showing. Click that layout's tab on the desk to see it here.` : "This pane was closed.";
}

export default function Monitor() {
  useRegistry();
  const [{ deskId, paneId, opened }] = useState(() => {
    const query = openedQuery();
    return { deskId: query.get("desk") ?? "", paneId: Number(query.get("pane")), opened: query.get("top") !== "0" };
  });
  const { data, error } = useNode<LayoutNode>(`desk/${deskId}/layout`);
  const [onTop, setOnTop] = useState(opened);
  const said = useSaid();
  const deleted = error instanceof Refused && error.status === 404;
  const record = deleted ? undefined : data?.panes.find((pane) => pane.paneId === paneId);
  const gone = useGone(deskId, paneId, deleted || (!!data && !record));
  const monitor = monitors();
  const word = data && record ? tabWord(data, paneId) : null;
  const Icon = onTop ? Pin : PinOff;
  return (
    <div className="grid monitor" data-eid="monitor">
      <section className="pane" aria-label={word ?? undefined} data-eid="pane" data-pane-id={paneId} data-kind={record?.kind} data-active="true" data-state={drawnState(record)}>
        <div className="pane-head" data-eid="pane.head">
          {record && <WrittenMark kind={record.kind} />}
          {record && <TradesMark kind={record.kind} />}
          {word && <span className="ph-kind" data-eid="pane.kind">{word}</span>}
          {said && <span className="ph-said" role="status" data-plain={!said.refused || undefined} data-tip={said.text} data-tip-cut="">{said.text}</span>}
          {monitor && (
            <button
              type="button"
              className="ph-x"
              data-eid="monitor.top"
              aria-label="Stay on top"
              aria-pressed={onTop}
              data-tip="Stay on top"
              onClick={() => {
                setOnTop(!onTop);
                void monitor.setOnTop(paneId, !onTop);
              }}
            >
              <Icon size={16} strokeWidth={1.75} aria-hidden="true" />
            </button>
          )}
        </div>
        {data && record ? (
          <PaneUnder node={data} props={propsOf(deskId, data, paneId, { active: true, maximized: false, onMaximize: null, watched: true })} />
        ) : (
          <div className="pane-body">
            {gone ? <p className="empty" data-eid="monitor.gone">{gone}</p> : error && <p className="empty">Taji could not read this desk's layout. {error.message}</p>}
          </div>
        )}
      </section>
      <Installed />
      <Tip />
    </div>
  );
}
