// The acts awaiting approval (`read/approvals`): the agent's, a strategy's and a pane's, each drawn by `ApprovalCard`,
// always on screen while one is pending, in one column with two places: while the main window draws the conversation,
// docked in its `.cp-gates` under the head (`place.ts`; each card names its chat, so nothing covers the transcript or
// the float); else at the canvas's top centre, over the toast stack (notices.css). One mount, so the column moves between
// them with its said-once set and `tileOf` as they were. One card is open, the oldest unless the user opens another;
// every other is a one-line row, so a foot is never cut off. The primary sends the held act; a refusal, or an answer lost
// past its budget (said as unknown, never retried), stays on the card until the next read drops it; a success is the
// order's own notice, and an approved act Taji refused is the kernel's `refused` one.
// An arrival is said, never focused: it must not take the keys from what the user is typing. A hand's Review opens and
// lands on its chat's card (`tileOf`).
// On the phone (`compact.ts`) the column over the canvas waits for the orb's chip (`askApprovals`), as the skeleton's; a
// page opened at `?approve=<id>` (the approval's deep link) shows that one card in the sheet, its foot the act's or its end;
// on the phone every primary is refused, over the link's line, while the link is down or stale.
import { Blocks } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { createPortal, flushSync } from "react-dom";
import { Button } from "@taji/kit/liquikit/button";
import Float from "@taji/kit/ui/Float";
import { StageTag } from "@taji/kit/book/AccountFace";
import { said } from "@taji/kit/trade/refusal";
import { paneWho, type Preview } from "@taji/kit/trade/ticket";
import PhoneSheet from "@taji/kit/ui/Sheet";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { useNode, type AccountRow, type LinkNode } from "@taji/plugin";
import { approvalPost, kernelNow } from "@taji/plugin/window";
import { previewLines } from "../trade/words";
import { groupLines, heldBy, spaced } from "../connections/model";
import { openedQuery } from "./asked";
import { Quiet } from "../agent/HandStrip";
import { useGates } from "../agent/place";
import { useCompact } from "@taji/kit/shell/compact";
import { useRefused } from "@taji/kit/state/link";
import type { components } from "@taji/wire";
import ApprovalCard from "./ApprovalCard";
import "./approvals.css";

type Schemas = components["schemas"];
type Approval = Pick<Schemas["Approval"], "id" | "route" | "body" | "account" | "act" | "summary" | "preview" | "state" | "parked_at" | "expires_at" | "result" | "agent" | "pane" | "why" | "origin" | "stakes">;

/** Past this many pending, three folded rows show and the rest wait under `+<n> more`. */
const UNFOLDED = 4;

/** The column's opener, while one is mounted: opens the oldest card a chat parked, now. */
let opener: ((session: string) => void) | null = null;

/** The card a chat parked, opened first if it was folded, for its hand's Review to focus. */
export const tileOf = (session: string) => {
  opener?.(session);
  return document.querySelector<HTMLElement>(`[data-eid="approvals.card"][data-session="${CSS.escape(session)}"]`);
};

/** What a strategy's parked arm or resume carries as its `preview`: the arm's whole form, the row for a resume; else `null`. */
const parkedStrategy = ({ route, preview }: Approval) => {
  if (typeof preview !== "object" || preview === null) return null;
  const [head, , , , act] = route.split("/");
  if (head !== "strategies") return null;
  if (act === "arm") return { arm: preview as Schemas["StrategyForm"] };
  if (act === "resume") return { resume: preview as Schemas["Strategy"] };
  return null;
};

/** On the kernel's clock, which an approval's life is told on: a phone's own may be off. */
const seconds = () => kernelNow() / 1000;

const ago = (secs: number) => (secs < 60 ? "just now" : secs < 3600 ? `${Math.floor(secs / 60)} min ago` : `${Math.floor(secs / 3600)} h ago`);

let asked = false;
const askers = new Set<() => void>();
/** The phone's orb chip: the column shown over the pane, or hidden again. */
export const askApprovals = (on: boolean) => {
  asked = on;
  askers.forEach((told) => told());
};
const onAsked = (told: () => void) => (askers.add(told), () => void askers.delete(told));
const useAsked = () =>
  useSyncExternalStore(
    onAsked,
    () => asked,
  );

/** `answerMs` is each answer's budget, past which its outcome is said as unknown. */
export default function Approvals({ answerMs }: { answerMs?: number }) {
  const [now, setNow] = useState(seconds);
  // The minute's tick keeps the ages and minutes left; a second one fires at the nearest expiry, so an expired card never stays pressable.
  useEffect(() => {
    const beat = setInterval(() => setNow(seconds()), 60_000);
    return () => clearInterval(beat);
  }, []);
  // The store rereads it on each `changed approvals` frame. The kernel settles an expiry only on its next read, which
  // sends no frame, so a row past `expires_at` is already gone.
  const rows = useNode<Approval[]>("approvals").data;
  const pending = (rows ?? []).filter((one) => waiting(one, now));
  const nearest = Math.min(...pending.map((one) => one.expires_at));
  useEffect(() => {
    if (nearest === Infinity) return;
    let wake: ReturnType<typeof setTimeout>;
    // Set again where the kernel's clock was corrected backwards meanwhile.
    const arm = () =>
      void (wake = setTimeout(() => {
        setNow(seconds());
        if (seconds() <= nearest) arm();
      }, Math.max(0, nearest * 1000 - kernelNow()) + 50));
    arm();
    return () => clearTimeout(wake);
  }, [nearest]);
  const accounts = useNode<LinkNode>("link").data?.accounts ?? [];
  const [arrived, say] = useSaid();
  const dock = useGates();
  const form = useCompact();
  const compact = form !== null;
  const [shut, setShut] = useState(false);
  const close = () => setShut(true);
  // The deep link's id, from the query `readOpening()` took before `open()` dropped it: a reload does not open it again.
  const linked = openedQuery().get("approve");
  const one = rows?.find((row) => row.id === linked);
  const shown = useAsked();
  const waits = compact && !shown;
  const [picked, setPicked] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const open = pending.find((one) => one.id === picked) ?? pending[0];
  const latest = useRef({ pending, open });
  latest.current = { pending, open };
  useEffect(() => {
    opener = (session) => {
      const { pending, open } = latest.current;
      const parked = pending.find((one) => one.agent?.session === session);
      if (parked && open?.agent?.session !== session) flushSync(() => setPicked(parked.id));
    };
    return () => void (opener = null);
  }, []);
  useEffect(() => {
    if (pending.length === 0) askApprovals(false);
  }, [pending.length]);
  const seen = useRef(new Set<string>());
  useEffect(() => {
    const fresh = pending.filter((one) => !seen.current.has(one.id));
    for (const one of fresh) seen.current.add(one.id);
    if (fresh.length === 1) say(`${fresh[0]!.stakes.verb}: ${fresh[0]!.stakes.sentence}`);
    else if (fresh.length > 1) say(`${fresh.length} requests awaiting approval`);
  });
  const folded = pending.filter((one) => one !== open);
  const hidden = all || pending.length <= UNFOLDED ? 0 : folded.length - (UNFOLDED - 1);
  const shownFolds = new Set(folded.slice(0, folded.length - hidden));
  const column = (
    <div className="apv" data-eid="approvals">
      <div className="apv-head">{pending.length === 1 ? "1 request" : `${pending.length} requests`} awaiting approval</div>
      {pending.map((one) =>
        one === open ? (
          <Ask key={one.id} approval={one} row={accounts.find((row) => row.id === one.account)} now={now} answerMs={answerMs} />
        ) : shownFolds.has(one) ? (
          <Fold key={one.id} approval={one} onOpen={() => setPicked(one.id)} />
        ) : null,
      )}
      {hidden > 0 && (
        <Float className="apv-folded">
          <button type="button" className="apv-fold apv-more" data-eid="approvals.more" aria-expanded={false} onClick={() => setAll(true)}>
            +{hidden} more
          </button>
        </Float>
      )}
    </div>
  );
  return (
    <>
      <Said className="apv-arrived" data-eid="approvals.said" said={arrived} />
      {pending.length > 0 && (dock ? createPortal(column, dock) : !waits && column)}
      {linked !== null && form === "compact" && rows && (
        <PhoneSheet open={!shut} height="hug" onHeight={() => {}} onClose={close} title="Approval">
          {one ? (
            <Ask approval={one} row={accounts.find((row) => row.id === one.account)} now={now} answerMs={answerMs} onDone={close} />
          ) : (
            <div className="apv-gone" data-eid="approvals.sheet">
              <p className="ask-ended" role="status" data-eid="approvals.ended">
                This approval is no longer waiting.
              </p>
              <Button size="large" block data-eid="approvals.done" onClick={close}>
                Done
              </Button>
            </div>
          )}
        </PhoneSheet>
      )}
    </>
  );
}

const waiting = (one: Approval, now: number) => one.state === "pending" && one.expires_at > now;

/** An ended approval's line in the sheet; a pending row past its life is expired, as the kernel's next read settles it. */
const ENDED: Record<Approval["state"], string> = {
  pending: "Expired",
  approved: "Approved on your device",
  done: "Approved on your device",
  declined: "Declined",
  expired: "Expired",
};
const endedLine = ({ state, result }: Approval) => (result && result.status >= 400 ? `Not sent: ${said(result.body)}` : ENDED[state]);

/** A folded approval: its stage, verb and sentence on one line, the whole sentence on its tip; pressing it opens it. */
function Fold({ approval, onOpen }: { approval: Approval; onOpen: () => void }) {
  const { side, verb, sentence } = approval.stakes;
  return (
    <Float className="apv-folded">
      <button type="button" className="apv-fold" data-eid="approvals.fold" data-id={approval.id} data-session={approval.agent?.session} aria-expanded={false} data-tip={sentence} onClick={onOpen}>
        {side && <StageTag live={side === "live"} sim={side === "sim"} />}
        <span className="apv-fold-verb">{verb}</span>
        <span className="apv-fold-said num">{sentence}</span>
      </button>
    </Float>
  );
}

/** A pane's byline: its plugin's mark (Taji's plugin glyph where it has none), `<who>` and a quiet `pane` tag. */
function PaneBy({ pane }: { pane: Schemas["PaneRef"] }) {
  const [bare, setBare] = useState(false);
  const who = paneWho(pane);
  return (
    <span className="hand hand-chip hand-quiet" data-eid="approvals.pane" data-tip={`Asked from ${who}'s pane, ${pane.written ? "written by your agent" : "installed"}`}>
      {bare ? <Blocks className="hand-mark" aria-hidden="true" /> : <img className="hand-mark" src={`/plugin/${pane.plugin}/mark`} alt="" onError={() => setBare(true)} />}
      {who}
      <span className="apv-pane">pane</span>
    </span>
  );
}

/** The act's own block: an arm's lines and says, a resume's holds, an order's estimate; else nothing. */
function Block({ approval, now }: { approval: Approval; now: number }) {
  const parked = parkedStrategy(approval);
  if (parked?.arm)
    return (
      <div className="apv-lines num" data-eid="approvals.arm">
        {groupLines(parked.arm.lines).map((group) => (
          <div key={`${group.n}-${group.texts[0]}`} className="apv-line" data-n={group.n}>
            <span>{group.n}</span>
            <span>{group.texts.join(" ")}</span>
          </div>
        ))}
        <p className="apv-says">{parked.arm.says}</p>
      </div>
    );
  if (parked?.resume)
    return (
      <div className="apv-lines num" data-eid="approvals.resume">
        {heldBy(parked.resume).map((line) => (
          <span key={line}>{line}</span>
        ))}
        {parked.resume.conditions.length > 0 && <span>Conditions: {parked.resume.conditions.map(spaced).join(", ")}</span>}
      </div>
    );
  if (approval.preview)
    return (
      <div className="apv-lines num">
        <span>Estimated {ago(now - approval.parked_at)}</span>
        {previewLines(approval.preview as Preview).map((line, i) => (
          <span key={i}>{line}</span>
        ))}
      </div>
    );
  return null;
}

/** One approval's card: open in the column, or the sheet's body when `onDone` closes the sheet. */
function Ask({ approval, row, now, answerMs, onDone }: { approval: Approval; row: AccountRow | undefined; now: number; answerMs: number | undefined; onDone?: () => void }) {
  const [busy, setBusy] = useState(false);
  // Two clicks inside one render both read `busy` false.
  const out = useRef(false);
  const [refused, say] = useSaid();
  const down = useRefused("Approvals");
  const post = async (act: "approve" | "decline") => {
    if (out.current || (act === "approve" && down.refused)) return;
    out.current = true;
    setBusy(true);
    say(null);
    try {
      const answer = await approvalPost(approval.id, act, answerMs);
      if (answer.status === 0 || answer.status >= 400) say(said(answer.body));
    } finally {
      out.current = false;
      setBusy(false);
    }
  };
  const agent = approval.agent?.name ?? "Your agent";
  const sheet = onDone !== undefined;
  const ended = sheet && !waiting(approval, now) ? endedLine(approval) : null;
  return (
    <ApprovalCard
      surface={sheet ? "sheet" : "card"}
      id={approval.id}
      eid={sheet ? "approvals.sheet" : "approvals.card"}
      session={approval.agent?.session}
      by={<span className="apv-who">{approval.pane ? <PaneBy pane={approval.pane} /> : <Quiet agent={approval.agent?.agent ?? null} name={agent} />}</span>}
      agent={agent}
      stakes={approval.stakes}
      account={approval.account === null ? null : (row ?? approval.account)}
      why={approval.why}
      origin={approval.origin}
      waits={null}
      minutesLeft={sheet ? null : Math.max(0, Math.ceil((approval.expires_at - now) / 60))}
      busy={busy}
      refused={ended === null && <Said as="p" className="ask-said" data-eid="approvals.refused" said={refused} />}
      blocked={down}
      ended={ended}
      onApprove={() => void post("approve")}
      onDecline={() => void post("decline")}
      onDone={onDone}
    >
      <Block approval={approval} now={now} />
    </ApprovalCard>
  );
}
