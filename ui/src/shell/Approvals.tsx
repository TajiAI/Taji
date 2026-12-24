// The acts awaiting approval (`read/approvals`): the agent's, a strategy's and a pane's, each drawn by `ApprovalCard`,
// always on screen while one is pending, in one column with two places: while the main window draws the conversation,
// docked in its `.cp-gates` under the head (`place.ts`; each card names its chat, so nothing covers the transcript or
// the float); else at the canvas's top centre, over the toast stack (notices.css). One mount, so the column moves between
// them with its said-once set and `tileOf` as they were. One card is open, the oldest unless the user opens another;
// every other is a folded row, so a foot is never cut off. The primary sends the held act; a refusal, or an answer lost
// past its budget (said as unknown, never retried), stays on the card until the next read drops it; a success is the
// order's own notice, and an approved act Taji refused is the kernel's `refused` one. The open card whose time runs out
// stays in its place and says why until Done, or another is opened; any other order that ends unapproved is a notice (`onEnded`).
// An order the kernel would put in the ticket (`editable`) goes there by hand, off its card or its end (`intoTicket.ts`).
// A change of what the column draws moves cards under a pointer, so it takes no press for a moment after (`useRead`).
// An arrival is said, never focused: it must not take the keys from what the user is typing. A card gone with the focus
// in it hands it to the next, else back to where it was. A hand's Review opens and lands on its chat's card (`tileOf`).
// On the phone (`compact.ts`) the column over the canvas waits for the orb's chip (`askApprovals`), as the skeleton's; a
// page opened at `?approve=<id>` (the approval's deep link) shows that one card in the sheet, its foot the act's or its end;
// on the phone every primary is refused, over the link's line, while the link is down or stale.
import { Blocks } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type FocusEvent } from "react";
import { createPortal, flushSync } from "react-dom";
import { Button } from "@taji/kit/liquikit/button";
import Float from "@taji/kit/ui/Float";
import { StageTag } from "@taji/kit/book/AccountFace";
import { showBidi } from "@taji/kit/ui/bidi";
import DelayedChip from "@taji/kit/ui/DelayedChip";
import { said } from "@taji/kit/trade/refusal";
import { quoteAt, quoteOff } from "@taji/kit/trade/rules";
import { paneWho, type Preview } from "@taji/kit/trade/ticket";
import PhoneSheet from "@taji/kit/ui/Sheet";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { useDisplayTz, useNode, useQuote, type AccountRow, type LinkNode } from "@taji/plugin";
import { approvalPost, kernelNow } from "@taji/plugin/window";
import { nowLine, previewLines } from "../trade/words";
import { groupLines, heldBy, spaced } from "../connections/model";
import { openedQuery } from "./asked";
import { Quiet } from "../agent/HandStrip";
import { useGates } from "../agent/place";
import { useCompact } from "@taji/kit/shell/compact";
import { useRefused } from "@taji/kit/state/link";
import type { components } from "@taji/wire";
import ApprovalCard from "./ApprovalCard";
import { isTaken, useIntoTicket } from "./intoTicket";
import { useRead } from "./useRead";
import "./approvals.css";

type Schemas = components["schemas"];
type Approval = Pick<Schemas["Approval"], "id" | "route" | "body" | "account" | "act" | "summary" | "preview" | "state" | "parked_at" | "expires_at" | "missed" | "editable" | "by" | "result" | "agent" | "client" | "pane" | "item" | "why" | "origin" | "stakes">;

/** Past this many pending, three folded rows show and the rest wait under `+<n> more`. */
const UNFOLDED = 4;
/** Seconds after which an estimate no longer says where the order would fill. */
const AGED = 5 * 60;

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

const minutesLeft = (one: Approval, now: number) => Math.max(0, Math.ceil((one.expires_at - now) / 60));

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
export const useAsked = () =>
  useSyncExternalStore(
    onAsked,
    () => asked,
  );

/** An order's approval that ended unapproved and said so nowhere, for the notices (`Notices.tsx`): `how` the word it ended by. */
export type Ended = { id: string; how: "Declined" | "Withdrawn" | "Expired"; sentence: string; why: string | null };
const endings = new Set<(ended: Ended) => void>();
export const onEnded = (told: (ended: Ended) => void) => (endings.add(told), () => void endings.delete(told));

/** `answerMs` is each answer's budget, past which its outcome is said as unknown. */
export default function Approvals({ answerMs }: { answerMs?: number }) {
  const [now, setNow] = useState(seconds);
  // The minute's tick keeps the ages and minutes left; a second one fires at the nearest expiry, so an expired card never
  // stays pressable, and as an estimate grows too old to say where the order would fill.
  useEffect(() => {
    const beat = setInterval(() => setNow(seconds()), 60_000);
    return () => clearInterval(beat);
  }, []);
  // The store rereads it on each `changed approvals` frame. The kernel settles an expiry only on its next read, which
  // sends no frame, so a row past `expires_at` no longer waits.
  const rows = useNode<Approval[]>("approvals").data;
  const pending = (rows ?? []).filter((one) => waiting(one, now));
  const nearest = Math.min(...pending.flatMap((one) => [one.expires_at, one.parked_at + AGED]).filter((at) => at > now));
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
  // The card on screen, which keeps its place once its time runs out.
  const [held, hold] = useState<string | null>(null);
  const over = rows?.find((one) => one.id === held && lapsed(one, now));
  const open = over ?? pending.find((one) => one.id === picked) ?? pending[0];
  const shownId = (dock || !waits) && open ? open.id : null;
  useEffect(() => hold(shownId), [shownId]);
  const pick = (id: string) => {
    hold(id);
    setPicked(id);
  };
  const latest = useRef({ pending, open, pick });
  latest.current = { pending, open, pick };
  useEffect(() => {
    opener = (session) => {
      const { pending, open, pick } = latest.current;
      const parked = pending.find((one) => one.agent?.session === session);
      if (parked && !(open && pending.includes(open) && open.agent?.session === session)) flushSync(() => pick(parked.id));
    };
    return () => void (opener = null);
  }, []);
  const none = open === undefined;
  useEffect(() => {
    if (none) askApprovals(false);
  }, [none]);
  const seen = useRef(new Set<string>());
  useEffect(() => {
    const fresh = pending.filter((one) => !seen.current.has(one.id));
    for (const one of fresh) seen.current.add(one.id);
    if (fresh.length === 1) say(`${fresh[0]!.stakes.verb}: ${fresh[0]!.stakes.sentence}`);
    else if (fresh.length > 1) say(`${fresh.length} requests awaiting approval`);
    for (const row of rows ?? []) {
      if (waiting(row, now) || !seen.current.delete(row.id)) continue;
      const missed = lapsed(row, now);
      // The open card and the sheet say how theirs ended, in place; an act that is no order has no words to take up again.
      const inPlace = row === over || (row === one && form === "compact" && !shut);
      if ((!missed && row.state !== "declined") || row.item === null || inPlace || isTaken(row.id)) continue;
      const how = missed ? "Expired" : row.by === "agent" ? "Withdrawn" : "Declined";
      for (const told of endings) told({ id: row.id, how, sentence: row.stakes.sentence, why: missed ? row.missed : null });
    }
  });
  const folded = pending.filter((one) => one !== open);
  const hidden = all || folded.length < UNFOLDED ? 0 : folded.length - (UNFOLDED - 1);
  const shownFolds = new Set(folded.slice(0, folded.length - hidden));
  const drawn = (rows ?? []).filter((one) => one === open || shownFolds.has(one));
  const { onClickCapture } = useRead([dock !== null, shownId, over !== undefined, hidden > 0, ...drawn.map((one) => one.id)].join(" "));
  const focus = useFocusKept();
  const column = (
    <div className="apv" data-eid="approvals" onClickCapture={onClickCapture} {...focus}>
      <div className="apv-head">{pending.length === 0 ? "Nothing" : pending.length === 1 ? "1 request" : `${pending.length} requests`} awaiting approval</div>
      {drawn.map((one) =>
        one === open ? (
          <Ask key={one.id} approval={one} row={accounts.find((row) => row.id === one.account)} now={now} answerMs={answerMs} tell={say} onDone={() => hold(null)} />
        ) : (
          <Fold key={one.id} approval={one} now={now} onOpen={() => pick(one.id)} />
        ),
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
      {open && (dock ? createPortal(column, dock) : !waits && column)}
      {linked !== null && form === "compact" && rows && (
        <PhoneSheet open={!shut} height="hug" onHeight={() => {}} onClose={close} title="Approval">
          {one ? (
            <Ask sheet approval={one} row={accounts.find((row) => row.id === one.account)} now={now} answerMs={answerMs} onDone={close} />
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
/** Its time ran out: a pending row past its life is expired, as the kernel's next read settles it. */
const lapsed = (one: Approval, now: number) => one.state === "expired" || (one.state === "pending" && one.expires_at <= now);

const ENDED = { approved: "Approved on your device", done: "Approved on your device", declined: "Declined" };
/** An ended approval's line, a refusal's and an expiry's saying why nothing went out. */
const endedLine = ({ state, result, missed }: Approval) => {
  if (state === "pending" || state === "expired") return missed;
  if (result && result.status >= 400) return `Not sent: ${said(result.body)}`;
  return ENDED[state];
};

/** Keeps the keyboard in the column while cards end or fold: focus lost with what held it goes to the open card, else back to where it came from. */
function useFocusKept() {
  const column = useRef<HTMLDivElement>(null);
  const at = useRef<{ inside: boolean; from: Element | null }>({ inside: false, from: null });
  // Every commit: whichever one took the focused element away.
  useLayoutEffect(() => {
    if (!at.current.inside || (document.activeElement ?? document.body) !== document.body) return;
    const next = column.current?.querySelector(".ask-card") ?? at.current.from;
    if (next instanceof HTMLElement && next.isConnected) next.focus({ preventScroll: true });
    if (!column.current) at.current = { inside: false, from: null };
  });
  return {
    ref: column,
    onFocus: (event: FocusEvent) => {
      if (!at.current.inside) at.current = { inside: true, from: event.relatedTarget };
    },
    onBlur: (event: FocusEvent) => {
      // Another window took the keys, or a pressed button went off for its answer: the focus is still the column's.
      if (document.activeElement === event.target || (event.target as HTMLButtonElement).disabled) return;
      if (!event.currentTarget.contains(event.relatedTarget)) at.current.inside = false;
    },
  };
}

/** A folded approval: its stage, who asks and its minutes left over its sentence, the whole of it on its tip; pressing it opens it. */
function Fold({ approval, now, onOpen }: { approval: Approval; now: number; onOpen: () => void }) {
  const { side, sentence } = approval.stakes;
  return (
    <Float className="apv-folded">
      <button type="button" className="apv-fold" data-eid="approvals.fold" data-id={approval.id} data-session={approval.agent?.session} aria-expanded={false} data-tip={sentence} onClick={onOpen}>
        <span className="apv-fold-by">
          {side && <StageTag live={side === "live"} sim={side === "sim"} />}
          <By approval={approval} />
          <span className="apv-fold-left num">{minutesLeft(approval, now)} min left</span>
        </span>
        <span className="apv-fold-said num">{sentence}</span>
      </button>
    </Float>
  );
}

/** The agent's name, an outside one's what it calls itself. */
const agentName = ({ agent, client }: Approval) => agent?.name ?? client?.name ?? "Your agent";

/** Who asks: a chat's agent by mark and name, a pane, or an outside agent, whose name is its own word and so wears no mark. */
function By({ approval }: { approval: Approval }) {
  const { agent, client, pane } = approval;
  const name = agentName(approval);
  return (
    <span className="apv-who">
      {pane ? (
        <PaneBy pane={pane} />
      ) : client && !agent ? (
        <span className="hand hand-chip hand-quiet" data-eid="approvals.client" data-tip={`An agent outside Taji that calls itself ${showBidi(name)}`}>
          <span className="apv-name">{showBidi(name)}</span>
          <span className="apv-pane">outside agent</span>
        </span>
      ) : (
        <Quiet agent={agent?.agent ?? null} name={name} />
      )}
    </span>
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

/** What the order's item trades at now, off the kernel's stream, marked where it is late; nothing while no feed quotes it. */
function Now({ item }: { item: string }) {
  const quote = useQuote(item, true);
  const zone = useDisplayTz();
  const line = nowLine(item, quote);
  if (line === null) return null;
  return (
    <span className="apv-now" data-eid="approvals.now" data-off={quoteOff(quote) || undefined}>
      <span data-tip={quoteAt(quote, zone)}>{line}</span>
      {quote.delayed && <DelayedChip eid="approvals.delayed" delay={quote.delay} short />}
    </span>
  );
}

/** The act's own block: an arm's lines and says, a resume's holds, an order's price now over its estimate; else nothing. */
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
  const preview = approval.preview as Preview | null;
  if (approval.item === null && preview === null) return null;
  const age = now - approval.parked_at;
  return (
    <div className="apv-lines num">
      {approval.item !== null && <Now item={approval.item} />}
      {preview && (
        <>
          <span>Estimated {ago(age)}</span>
          {previewLines(age < AGED ? preview : { ...preview, fill: null }).map((line, i) => (
            <span key={i}>{line}</span>
          ))}
        </>
      )}
    </div>
  );
}

type Act = "approve" | "decline" | "edit";

/** One approval's card: open in the column, whose region says its end (`tell`), or the phone sheet's body; `onDone` puts away one that ended. */
function Ask({ approval, row, now, answerMs, sheet = false, tell, onDone }: { approval: Approval; row: AccountRow | undefined; now: number; answerMs: number | undefined; sheet?: boolean; tell?: (line: string) => void; onDone: () => void }) {
  const [busy, setBusy] = useState(false);
  // Approved, or its answer lost: past its life the kernel's row alone says how it ended.
  const [sent, setSent] = useState(false);
  // Two clicks inside one render both read `busy` false.
  const out = useRef(false);
  const [refused, say] = useSaid();
  const down = useRefused("Approvals");
  const { full, take } = useIntoTicket(approval);
  // An ended act says its end over an answer's refusal, but not over its order's.
  const [act, setAct] = useState<Act>("approve");
  useEffect(() => {
    if (full === null) say(null);
  }, [full, say]);
  // A button off for its answer drops the focus: a refusal gives it back.
  const pressed = useRef<Element | null>(null);
  useEffect(() => {
    const button = pressed.current;
    if (busy || !(button instanceof HTMLElement)) return;
    pressed.current = null;
    if (button.isConnected && (document.activeElement ?? document.body) === document.body) button.focus({ preventScroll: true });
  }, [busy]);
  const post = async (act: Act) => {
    if (out.current || (act === "approve" && (down.refused || !waiting(approval, seconds())))) return;
    out.current = true;
    pressed.current = document.activeElement;
    setBusy(true);
    setAct(act);
    say(null);
    try {
      const answer = await (act === "edit" ? take(answerMs) : approvalPost(approval.id, act, answerMs));
      if (act === "approve" && answer.status < 400) setSent(true);
      if (act === "edit" && answer.status === 200) onDone();
      if (answer.status === 0 || answer.status >= 400) say(said(answer.body));
    } finally {
      out.current = false;
      setBusy(false);
    }
  };
  const over = !waiting(approval, now);
  const ended = over && !((busy || sent) && approval.state === "pending") ? endedLine(approval) : null;
  const ending = ended === null ? null : `${approval.stakes.verb}: ${ended}`;
  useEffect(() => {
    if (ending !== null) tell?.(ending);
  }, [ending, tell]);
  return (
    <ApprovalCard
      surface={sheet ? "sheet" : "card"}
      id={approval.id}
      eid={sheet ? "approvals.sheet" : "approvals.card"}
      session={approval.agent?.session}
      by={<By approval={approval} />}
      agent={agentName(approval)}
      stakes={approval.stakes}
      account={approval.account === null ? null : (row ?? approval.account)}
      why={approval.why}
      origin={approval.origin}
      waits={null}
      minutesLeft={minutesLeft(approval, now)}
      busy={busy || over}
      refused={(ended === null || act === "edit") && <Said as="p" className="ask-said" data-eid="approvals.refused" said={refused} />}
      blocked={down}
      ended={ended}
      edit={approval.editable ? { full, onEdit: () => (full === null ? void post("edit") : (setAct("edit"), say(full))) } : null}
      onApprove={() => void post("approve")}
      onDecline={() => void post("decline")}
      onDone={onDone}
    >
      <Block approval={approval} now={now} />
    </ApprovalCard>
  );
}
