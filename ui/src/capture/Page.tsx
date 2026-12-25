// `?gate=capture`: the page that never shows, made while Taji's window is closed (`window/src/main.ts`), so `ui/capture`
// still has a page to answer it. It draws nothing until asked, then the asked pane alone at the page's phone width.
import { Suspense, useEffect, useState, type ReactNode } from "react";
import { onFrame, verb } from "@taji/plugin";
import { Contained, panes } from "@taji/plugin/host";
import { activeLayout, answer, settled, type Ask, type Drawn } from "./answer";
import NotBuilt from "../shell/NotBuilt";
import PaneHead from "../shell/PaneHead";
import { serial } from "../shell/capture";
import { drawnState, pinOf, propsOf, Sourced, Unread } from "../shell/PaneState";
import "../shell/shell.css";
import "../shell/frame.css";
import "./capture.css";

type Shot = (rect: null, opts: { maxEdge: number }) => Promise<string | null>;

export default function CapturePage() {
  const [drawn, setDrawn] = useState<Drawn | null>(null);
  useEffect(() => {
    const shot = (window as unknown as { taji?: { snapshot?: { png?: Shot } } }).taji?.snapshot?.png;
    const draw = async (pane: Drawn | null) => {
      setDrawn(pane);
      if (pane) await settled();
    };
    // One pane on the page at a time: a second ask waits for the first's shot.
    const take = serial((ask: Ask) => answer(ask, activeLayout, draw, shot), (body) => verb("ui/captured", body));
    return onFrame((event, frame: { path?: string; record?: Ask }) => {
      if (event !== "changed" || frame.path !== "ui/capture" || !frame.record) return;
      take(frame.record);
    });
  }, []);
  if (!drawn) return null;
  const { deskId, paneId } = drawn;
  // An answer is in no grid: its row stands in the layout's panes, so its head and followed chart read as any pane's.
  const opened = drawn.node.answers?.find((one) => one.pane_id === paneId);
  const node = !opened ? drawn.node : { ...drawn.node, panes: [...drawn.node.panes, { paneId, kind: opened.kind, props: opened.props, title: opened.title }] };
  const record = node.panes.find((pane) => pane.paneId === paneId);
  const row = opened ?? record;
  const kind = record?.kind ?? "chart";
  const one = panes().find((pane) => pane.kind === kind);
  const body = !one || drawnState(record) === "not_built" ? (
    <NotBuilt kind={kind} sentence={record?.sentence} />
  ) : (
    <Contained key={kind}>
      <Suspense fallback={<div data-pending />}>
        <one.Body {...propsOf(deskId, node, paneId, { active: true, maximized: false, onMaximize: null, watched: false })} />
      </Suspense>
    </Contained>
  );
  const sourced = (drawn: ReactNode) => (
    <Sourced deskId={deskId} paneId={paneId} source={one?.source} provider={pinOf(row)}>
      {drawn}
    </Sourced>
  );
  return (
    <div className="grid capture" data-eid="capture">
      <div className="grid-col">
        <div className="pane" data-eid="pane" data-pane-id={paneId} data-kind={kind}>
          {one?.bare ? (
            sourced(body)
          ) : (
            <>
              <PaneHead deskId={deskId} node={node} paneId={paneId} kind={kind} linkable={!!one?.link} />
              {row?.state === "unread" ? <Unread pane={row} /> : sourced(<div className="pane-body">{body}</div>)}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
