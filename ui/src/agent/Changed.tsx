// What a request changed, under its answer: "Changed 6 things" and Undo with how many it takes back, off the kernel's
// `agent/requests`, which holds the last 20. Pressed, the line opens to what Undo takes back, then what stays and why.
// Undone, it reads "Took back 4" with Redo, and what stays is always in view. The kernel compares and counts; no row of
// it (a request it no longer holds, a chat the agent replayed) draws nothing. The request's toast (`shell/Notices.tsx`)
// reads the same row in the same words, and its button is this press.
import { useRef, useState } from "react";
import { ChevronRight } from "lucide-react";
import { invalidate, useNode, verb } from "@taji/plugin";
import type { LayoutRow } from "@taji/kit/shell/layout";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Button } from "@/components/ui/button";
import { focusPane, refusedLine } from "../shell/layout";
import { pickLayout } from "../shell/LayoutTabs";
import { said } from "./transcript";
import "./changed.css";

/** A `/read/agent/requests` row: `undo` and `redo` how many things each button moves. */
export type Request = {
  id: string;
  session: string;
  undo: number;
  redo: number;
  /** `ours` Undo takes back, `back` is as it was before the request, `stays` is left for its `why`, at its value `now`. */
  changed: { text: string; state: "ours" | "back" | "stays"; why?: "changed" | "drawn" | "alert" | "layout"; now?: string; desk: string; pane?: number }[];
  stays: { text: string }[];
};
type Thing = Request["changed"][number];

const WHY: Record<NonNullable<Thing["why"]>, string> = {
  changed: "changed since",
  drawn: "you drew on it",
  alert: "an alert reads it",
  layout: "in another layout",
};

/** Request `id`'s row, live; undefined where the kernel holds none. */
export const useRequest = (id: string) => useNode<{ rows: Request[] }, Request | undefined>("agent/requests", (node) => node.rows.find((row) => row.id === id)).data;

/** What a request did, as its line and its toast say it. */
export const requestLine = ({ redo, changed, stays }: Request): string => {
  if (redo > 0) return `Took back ${redo}`;
  const n = changed.length + stays.length;
  return `Changed ${n} ${n === 1 ? "thing" : "things"}`;
};

/** The one press of a request's button: which act is on its way, the refusal in the kernel's words, and `press`, true once done. */
export function useTakeBack(request: string) {
  const [sent, setSent] = useState<"undo" | "redo" | null>(null);
  const [refusal, say] = useSaid();
  const press = async (redo: boolean): Promise<boolean> => {
    if (sent) return false;
    say(null);
    setSent(redo ? "redo" : "undo");
    const { status, body } = await verb("agent/undo", { request, ...(redo && { redo }) });
    if (status === 200) await invalidate("agent/requests");
    else say(said(body, status));
    setSent(null);
    return status === 200;
  };
  return { sent, refusal, say, press };
}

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
  const item = (one: Thing, n: number) => {
    const stays = one.state === "stays";
    const why = one.why && WHY[one.why];
    const text = stays ? `${one.text}${undone ? " stays" : ""}${why ? `: ${why}` : ""}` : one.text;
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
        {pane !== undefined && desk === deskId && one.state !== "back" ? (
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
          <span className="cp-changed-text">{undone ? `${text} stays` : text}</span>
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
            onClick={() => void press(redoes).then((done) => {
              if (!done) return;
              setOpen(false);
              reveal();
            })}
          >
            {sent === "undo" ? "Undoing…" : sent === "redo" ? "Redoing…" : redoes ? "Redo" : `Undo ${row.undo}`}
          </Button>
        )}
      </div>
      <Said as="p" role="alert" className="cp-changed-said" data-eid="agent.changed.said" said={refusal} />
      {open && folded.length > 0 && <ul className="cp-changed-rows">{folded}</ul>}
      {(open || undone) && kept.length > 0 && (
        <div className="cp-changed-stays">
          {!undone && <p className="cp-changed-cap">Stays</p>}
          <ul className="cp-changed-rows">{kept}</ul>
        </div>
      )}
    </div>
  );
}
