// One approval, drawn the same wherever Taji asks, read top down: who asks, the kernel's sentence on what is at stake,
// live or paper with a live account's name, what it does to the position, its other rows, then the act's own block, the agent's
// reason, why it is the user's, and a foot whose primary says the act. Taji glass like every float in the stack (`card`)
// and the conversation (`row`), the kit's sheet on the phone (`sheet`); presentational, every word and figure the
// kernel's (`Stakes`). A live act that keeps acting unasked (`standing`) takes two presses, and no press answers what has
// only just come up (`READ_MS`). An act whose time ran out (`ended`) keeps its place, its answers gone.
import { tipKeys } from "@taji/kit/shell/keymap";
import { useCallback, useId, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode } from "react";
import { AccountFace, StageTag } from "@taji/kit/book/AccountFace";
import { Button } from "@taji/kit/liquikit/button";
import Float from "@taji/kit/ui/Float";
import LiveMark from "@taji/kit/ui/LiveMark";
import { Origins } from "@taji/kit/ui/Badge";
import { BidiNote, showBidi } from "@taji/kit/ui/bidi";
import type { AccountRow } from "@taji/plugin";
import type { components } from "@taji/wire";
import "./approval-card.css";

type Stakes = components["schemas"]["Stakes"];

export type ApprovalCardProps = {
  surface: "card" | "row" | "sheet";
  id: string;
  /** The root's `data-eid`: the stack's `approvals.card`, the sheet's `approvals.sheet`. */
  eid: string;
  /** Who asks: the agent's chip or the pane's. */
  by: ReactNode;
  /** The agent's name, for its reason's caption. */
  agent: string;
  stakes: Stakes;
  /** The link's row where it holds one, else the handle, else none. */
  account: AccountRow | string | null;
  /** The act's own block, verbatim: an arm's lines, a resume's holds, an order's estimate, a call's input. */
  children?: ReactNode;
  why: string | null;
  origin: components["schemas"]["Sourced"][];
  /** Where Taji asks again before the act goes out; `null` on a kernel approval. */
  waits: string | null;
  minutesLeft: number | null;
  busy: boolean;
  refused: ReactNode;
  blocked: { line: ReactNode; describe: object; refused: boolean } | null;
  /** Its order into the ticket by hand, offered while the kernel would take it: `full` why the ticket has no room now. */
  edit?: { full: string | null; onEdit: () => void } | null;
  /** How it ended, or why it can no longer be sent: its buttons give way to Done. */
  ended: string | null;
  onApprove: () => void;
  onDecline: () => void;
  onDone?: () => void;
  session?: string;
  /** The conversation row's `data-answer` and key tips, for the panel's answer keys. */
  answerAttrs?: { approve: object; decline: object };
};

/** How long what is drawn has stood before it takes a press, in ms: the next card, and the second step, open under a
 *  pointer that may be pressing again, and a press must answer what was read. */
const READ_MS = 500;

/** Drops each click inside it until `what` has stood for `READ_MS`; `moved` starts the wait again. */
export function useRead(what: string) {
  const since = useRef(0);
  const moved = useCallback(() => void (since.current = performance.now()), []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `what` changing is what starts the wait again
  useLayoutEffect(moved, [what]);
  const onClickCapture = (event: MouseEvent) => {
    if (performance.now() - since.current < READ_MS) event.stopPropagation();
  };
  return { moved, onClickCapture };
}

export const levelOf = (stakes: Stakes) => (stakes.side === "live" ? (stakes.standing ? "standing" : "live") : "plain");

/** The agent's reason: its words in a well, three lines until More. */
function Reason({ agent, text }: { agent: string; text: string }) {
  const [open, setOpen] = useState(false);
  const [clipped, setClipped] = useState(false);
  const words = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    const el = words.current;
    if (el && !open) setClipped(el.scrollHeight > el.clientHeight + 1);
  }, [open]);
  return (
    <div className="ask-reason" data-eid="approvals.reason">
      <p className="ask-cap">{showBidi(agent)}'s reason</p>
      <div className="ask-well">
        <p ref={words} className="ask-reason-text" data-open={open || undefined}>
          {showBidi(text)}
        </p>
        <BidiNote text={text} className="ask-cap" />
        {(clipped || open) && (
          <button type="button" className="ask-more" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? "Less" : "More"}
          </button>
        )}
      </div>
    </div>
  );
}

/** Whether the card's middle scrolls, so the keyboard can reach it: then it takes a tab stop. */
function useScrolls() {
  const body = useRef<HTMLDivElement>(null);
  const [scrolls, setScrolls] = useState(false);
  useLayoutEffect(() => {
    const el = body.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const seen = new ResizeObserver(() => setScrolls(el.scrollHeight > el.clientHeight + 1));
    seen.observe(el);
    return () => seen.disconnect();
  }, []);
  return [body, scrolls] as const;
}

/** The kernel's rows, what the order does to the position first. */
const ordered = (rows: Stakes["details"]) => [...rows.filter((row) => row.label === "Position"), ...rows.filter((row) => row.label !== "Position")];

export default function ApprovalCard(props: ApprovalCardProps) {
  const { surface, stakes, account, blocked, busy, ended } = props;
  const level = levelOf(stakes);
  const [confirming, setConfirming] = useState(false);
  const [body, scrolls] = useScrolls();
  const title = useId();
  const sentence = useId();
  const primaryOff = busy || (blocked?.refused ?? false);
  const { moved, onClickCapture } = useRead(`${props.id} ${ended !== null} ${confirming}`);
  const root = useRef<HTMLDivElement>(null);
  // A quote's first line, a refusal, a fill line gone: whatever changes the card's height moves its foot.
  useLayoutEffect(() => {
    if (!root.current || typeof ResizeObserver === "undefined") return;
    const sized = new ResizeObserver(moved);
    sized.observe(root.current);
    return () => sized.disconnect();
  }, [moved]);
  const approve = () => (level !== "standing" || confirming ? props.onApprove() : setConfirming(true));
  const sheet = surface === "sheet";
  const size = sheet ? "large" : "small";
  const primary = (
    <Button
      size={size}
      block={sheet}
      variant="prominent"
      data-eid="approvals.approve"
      data-commit=""
      disabled={primaryOff}
      {...(blocked?.refused ? blocked.describe : {})}
      {...props.answerAttrs?.approve}
      onClick={approve}
    >
      {stakes.verb}
    </Button>
  );
  const decline = (
    <Button size={size} block={sheet} data-eid="approvals.decline" disabled={busy} {...props.answerAttrs?.decline} onClick={props.onDecline}>
      Decline
    </Button>
  );
  // Off, it still takes focus and a press, which say why: `disabled` would say nothing to a key or a finger.
  const edit = props.edit && (
    <Button
      size={size}
      block={sheet}
      data-eid="approvals.edit"
      disabled={ended === null && busy}
      aria-disabled={props.edit.full !== null}
      data-tip={props.edit.full ?? undefined}
      {...tipKeys("editOrder")}
      onClick={props.edit.onEdit}
    >
      {ended === null ? "Edit in ticket" : "Open in ticket"}
    </Button>
  );
  const foot =
    ended !== null ? (
      <div className="ask-foot" onClickCapture={onClickCapture}>
        <p className="ask-ended" role="status" data-eid="approvals.ended">
          {ended}
        </p>
        {edit}
        <Button size={size} block={sheet} data-eid="approvals.done" onClick={props.onDone}>
          Done
        </Button>
      </div>
    ) : confirming ? (
      <div className="ask-foot" data-eid="approvals.confirm" onClickCapture={onClickCapture}>
        <p className="ask-warn">This lets it place orders with real money without asking you again.</p>
        <span className="ask-acts">
          <Button size={size} block={sheet} data-eid="approvals.back" disabled={busy} onClick={() => setConfirming(false)}>
            Back
          </Button>
          {primary}
        </span>
      </div>
    ) : (
      <div className="ask-foot" onClickCapture={onClickCapture}>
        {props.minutesLeft !== null && <span className="ask-left num">{props.minutesLeft} min left</span>}
        {sheet ? (
          <>
            {primary}
            {edit}
            {decline}
          </>
        ) : (
          <span className="ask-acts">
            {decline}
            {edit}
            {primary}
          </span>
        )}
      </div>
    );
  const region = {
    ref: root,
    className: `ask-card ask-card--${surface}`,
    "data-level": level,
    "data-eid": props.eid,
    "data-id": props.id,
    "data-session": props.session,
    "data-slot": surface === "row" ? "tool-fallback-approval" : undefined,
    role: "region",
    tabIndex: -1,
    "aria-labelledby": title,
    "aria-describedby": sentence,
  };
  const content = (
    <>
      <div className="ask-head">
        <div className="ask-by">
          {props.by}
          <h3 className="ask-verb" id={title}>
            {stakes.verb}
          </h3>
        </div>
        <p className="ask-sentence num" id={sentence}>
          {stakes.sentence}
        </p>
        <div className="ask-acct">
          {level === "standing" ? <LiveMark eid="approvals.live" /> : stakes.side && <StageTag live={stakes.side === "live"} sim={stakes.side === "sim"} />}
          {/* The sentence names any other. */}
          {stakes.side === "live" && account !== null && (typeof account === "string" ? account : <AccountFace row={account} />)}
        </div>
      </div>
      <div ref={body} className="ask-body" role="group" tabIndex={scrolls ? 0 : undefined} aria-label={scrolls ? `${stakes.verb}: details` : undefined}>
        {stakes.details.length > 0 && (
          <dl className="ask-rows num">
            {ordered(stakes.details).map((row) => (
              <div key={row.label} data-warn={row.warn || undefined}>
                <dt>{row.label}</dt>
                <dd>{row.value}</dd>
              </div>
            ))}
          </dl>
        )}
        {props.children}
        {stakes.rationale !== null && <Reason agent={props.agent} text={stakes.rationale} />}
        {props.why !== null && <p className="ask-why">{props.why}</p>}
        <Origins origin={props.origin} className="ask-origin" eid="approvals.origin" />
        {props.waits !== null && <p className="ask-waits">{props.waits}</p>}
        {props.refused}
        {blocked?.line}
      </div>
      {foot}
    </>
  );
  return sheet ? (
    <div {...region}>{content}</div>
  ) : (
    <Float corner="--r-glass-dialog" {...region}>
      {content}
    </Float>
  );
}
