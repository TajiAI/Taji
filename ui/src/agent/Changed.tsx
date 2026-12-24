// What a request changed, under its answer: "Changed 6 things" and Undo with how many it takes back, off the kernel's
// `agent/requests`, which holds the last 20. Pressed, the line opens to what Undo takes back, then what stays and why.
// Undone, it reads "Took back 4" with Redo, and what stays is always in view. The kernel compares and counts; no row of
// it (a request it no longer holds, a chat the agent replayed) draws nothing. The request's toast (`shell/Notices.tsx`)
// reads the same row in the same words, and its button is this press.
import { useRef, useState } from "react";
import { ChevronRight } from "lucide-react";
import { useNode } from "@taji/plugin";
import type { LayoutRow } from "@taji/kit/shell/layout";
import Said from "@taji/kit/ui/Said";
import { Button } from "@/components/ui/button";
import { focusPane, refusedLine } from "../shell/layout";
import { pickLayout } from "../shell/LayoutTabs";
import { useRead } from "../shell/useRead";
import { requestLine, useRequest, useTakeBack, type Request } from "./request";
import "./changed.css";

type Thing = Request["changed"][number];

const WHY: Record<NonNullable<Thing["why"]>, string> = {
  changed: "changed since",
  drawn: "you drew on it",
  alert: "an alert reads it",
  layout: "in another layout",
};

/** What request `request` changed on the desks, in the chat of desk `deskId`. */
export default function Changed({ request, deskId }: { request: string; deskId: string | null }) {
  const row = useRequest(request);
  return row ? <Held row={row} deskId={deskId} /> : null;
}

function Held({ row, deskId }: { row: Request; deskId: string | null }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const reveal = () => requestAnimationFrame(() => box.current?.scrollIntoView({ block: "nearest" }));
  const { sent, refusal, say, press } = useTakeBack(row.id);
  const layouts = useNode<LayoutRow[]>(deskId === null ? null : `desk/${deskId}/layouts`).data;
  const show = async (desk: string, pane: number) => {
    say(null);
    const holder = layouts?.find((one) => one.panes.includes(pane));
    const refused = holder && !holder.active ? await pickLayout(desk, holder.id) : null;
    say(refused ?? refusedLine(await focusPane(desk, pane)));
  };
  const undone = row.redo > 0;
  const redoes = row.undo === 0;
  const label = redoes ? "Redo" : `Undo ${row.undo}`;
  const { onClickCapture } = useRead(label);
  const item = (one: Thing, n: number) => {
    const stays = one.state === "stays";
    const why = one.why && WHY[one.why];
    const text = stays && why ? `${one.text}: ${why}` : one.text;
    const now = stays ? one.now && `Now ${one.now}` : one.state === "back" && !undone && "Taken back";
    const { desk, pane } = one;
    const words = (
      <>
        <span className="cp-changed-text">{text}</span>
        {now && <span className="cp-changed-now">{now}</span>}
      </>
    );
    return (
      <li key={n}>
        {pane !== null && desk === deskId && one.state !== "back" ? (
          <button type="button" className="cp-changed-row" data-eid="agent.changed.show" onClick={() => void show(desk, pane)}>
            {words}
            <span className="cp-changed-show">Show</span>
          </button>
        ) : (
          <div className="cp-changed-row">{words}</div>
        )}
      </li>
    );
  };
  const only = (...states: Thing["state"][]) => row.changed.flatMap((one, n) => (states.includes(one.state) ? [item(one, n)] : []));
  const staying = [
    ...only("stays"),
    ...row.stays.map(({ text }, n) => (
      <li key={`stays.${n}`}>
        <div className="cp-changed-row">
          <span className="cp-changed-text">{text}</span>
        </div>
      </li>
    )),
  ];
  const folded = undone ? only("back") : only("ours", "back");
  const kept = undone ? [...only("ours"), ...staying] : staying;
  return (
    <div ref={box} className="cp-changed" data-eid="agent.changed">
      <div className="cp-changed-head">
        <button type="button" className="cp-changed-line" data-eid="agent.changed.open" aria-expanded={open} onClick={() => {
            setOpen(!open);
            if (!open) reveal();
          }}>
          {requestLine(row)}
          <ChevronRight size={16} strokeWidth={1.75} aria-hidden />
        </button>
        {(row.undo > 0 || undone) && (
          <Button
            size="sm"
            variant="outline"
            data-eid={redoes ? "agent.changed.redo" : "agent.changed.undo"}
            aria-disabled={sent !== null}
            onClickCapture={onClickCapture}
            onClick={() => void press(redoes).then((done) => {
              if (!done) return;
              setOpen(false);
              reveal();
            })}
          >
            {sent === "undo" ? "Undoing…" : sent === "redo" ? "Redoing…" : label}
          </Button>
        )}
      </div>
      <Said as="p" role="alert" className="cp-changed-said" data-eid="agent.changed.said" said={refusal} />
      {open && folded.length > 0 && <ul className="cp-changed-rows">{folded}</ul>}
      {(open || undone) && kept.length > 0 && (
        <div className="cp-changed-stays">
          <p className="cp-changed-cap">Stays</p>
          <ul className="cp-changed-rows">{kept}</ul>
        </div>
      )}
    </div>
  );
}
