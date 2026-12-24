// The window's one toast stack, Base UI toasts on `Float` at the chart's top right, newest on top: the order notices
// here and the alert fires (`chart/toasts.tsx`). One notice per order row of the kernel's `events` node, whoever acted:
// each `changed events` frame, and a `lagged` one, reads the rows after the last one read, one read at a time, and the row's own title,
// side, quantity and prices are the toast's words; an order's second rejected row, the one with the reason, takes its first's place. Nothing toasts for what stood before the first read (the baseline), but a halt still on (`HaltReason`); when that read failed, the first to answer toasts the rows from this page's start on.
// The window's note (`ui/undo.ts`: what a pane or a plugin says, ⌘Z's change, an act refused that is no order's) toasts here too, whatever pane has focus:
// one at a time, plain or marked as refused, shown whatever the trading filter.
// An order's approval declined, withdrawn or expired toasts too (`onEnded`), unless it says so in its place or its order went to the ticket. It and the
// one notice a refused order gets offer Open in ticket while the kernel would take the order (`intoTicket.ts`).
// Rejected, a page act's refusal, trading halted, a phone's new Remote Control session (with Sign out) and an agent's write that changed an
// expected answer (each change a line, never folded) stay until ✕; the rest leave on their own. Trading settings' Show only rejection
// notifications keeps only those, and Sounds' Who filter hides a notice by who acted. Each row plays its sound cue,
// shown or not, a plugin's only as a notice (`cues.ts`), as does a Taji-held exit that failed (`failed trading/exits`, and each of the exits read's
// `notices`, what boot could not resume): in a browser this page
// decides; in Taji's window the window's process does, open or closed, and this page only tells it of its own
// refusals (`cueBridge`). An agent's desk write (`acted`) toasts its mark and name over what its request changed, one toast a
// request, with Undo and its count (`agent/Changed.tsx`), which closes it once nothing is left to undo. One with no request toasts the act, a repeat folding in as ×N,
// with Undo (the desk's `chart/undo`) while no later undo frame on its desk says another change stands above it. A
// plugin's row toasts only as a notice, which the kernel marks on at most one row in 30 s of a plugin declaring
// `notices`: headed by its id and the plugin mark, which none of Taji's own notices carry, never by the name it chose.
// The stack steps sideways off the agent's proposal card and the Buy and Sell buttons (`stackBeside`).
import { Check } from "lucide-react";
import { useEffect, useEffectEvent, useLayoutEffect, useReducer, useRef, useState, type ReactNode } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { Toast } from "@base-ui/react/toast";
import Said, { useSaid } from "@taji/kit/ui/Said";
import ToastStack from "@taji/kit/ui/ToastStack";
import { avgPrice, orderAt, sentence, sideQty } from "@taji/kit/book/rows";
import type { KernelInstrument } from "@taji/kit/chart/instrument";
import { onFrame, read, setting, useDisplayTz, useNode, useNodes, verb, type LinkNode, tradingSettings } from "@taji/plugin";
import { playSound } from "@taji/kit/trade/sounds";
import type { OwnSound } from "@taji/kit/trade/sounds/names";
import { burst, cueBridge, cueOf, exitFailed, heldSounds, soundOf, SOUNDS_KEY, whoOf, type Cue, type Who } from "@taji/kit/shell/cues";
import { onPhone, onRefused, placeSaid } from "@taji/plugin/host";
import { undoChart, useUndoNote } from "@taji/plugin/window";
import { stamp } from "../connections/Channels";
import { sessionName, type RemoteNode } from "../connections/Remote";
import { refusal } from "../link/forms";
import { type Box, stackBeside } from "../agent/takeaway/route";
import { onGone, onShown, working } from "../agent/takeaway/working";
import { requestLine, useRequest, useTakeBack } from "../agent/request";
import { AGENT_LOGOS } from "../link/Ask";
import { said } from "@taji/kit/trade/refusal";
import { onEnded, type Ended } from "./Approvals";
import { useIntoTicket } from "./intoTicket";
import { heardUndo, UndoAct } from "./undo";
import type { components } from "@taji/wire";
import "./notices.css";

type HeldExits = components["schemas"]["HeldExits"];
type Approval = components["schemas"]["Approval"];

type Notice = { kind: string; title: string; chip: string | null; at: string | null; account: string; by: string | null; words: string | null };

/** A `/read/events` row, as much of it as a toast reads. */
type Row = {
  kind: string;
  at_utc: number;
  /** The Remote Control session a `signed_in` row opened. */
  session?: string | null;
  title: string;
  side: string | null;
  qty: string | null;
  price: string | null;
  stop: string | null;
  was: { price: string | null; stop: string | null } | null;
  instrument: KernelInstrument | null;
  source: unknown;
  who: string | null;
  /** Who sent the order, where it is not whose it is: the user's press on the agent's draft. */
  sent_by: string | null;
  words: string | null;
  /** The order's id. */
  order: string | null;
  /** The approval a `refused` row is of. */
  approval: string | null;
  account: { id: string; alias: string; brokerage: string } | null;
  /** The chat that acted, `null` from the user's own agent app. */
  agent: { session: string; agent: string; name: string } | null;
  /** An act the desk's chart undo takes back: `seq` the act's own `desk/<desk>/undo` frame. */
  undo: { desk: string; seq: number } | null;
  /** The question an act was made for, `null` from the user's own agent app. */
  request?: string | null;
  /** The id of the plugin that added a `plugin` row. */
  plugin?: string | null;
  /** Whether a `plugin` row is a notice, which toasts. */
  notice?: boolean;
};
type Events = { seq: number; rows: Row[] };

/** A fill's kinds toast as one (the ✓); a partial is one too. */
const FILLS = ["filled", "exit_fired", "partial"];
/** A phone's new Remote Control session, and trading halted: shown whatever the trading filter, and kept until ✕. */
const ALWAYS = ["signed_in", "trading_halted"];
/** The kinds that toast; `parked` and `relink` do not, and a `plugin` row only as a notice. */
const TOASTED = [...FILLS, "placed", "modified", "cancelled", "rejected", "refused", "acted", ...ALWAYS];
const toasts = (row: Row): boolean => TOASTED.includes(row.kind) || (row.kind === "plugin" && row.notice === true);
/** What stays until ✕: a rejection, a page act's refusal, the window's own exit failure. */
const REJECTIONS = ["rejected", "refused", "failed"];
const LINGER_MS = 6000;
const SHOWN = 3;

/** Whether a notice shows, by Trading settings' Show only rejection notifications; its sound is the cues', shown or not. */
const visible = (kind: string, settings: { rejections_only: boolean }): boolean =>
  ALWAYS.includes(kind) || !settings.rejections_only || REJECTIONS.includes(kind);

/** A price as the toast writes it: a stop limit names its limit and its stop; none is null. */
const priced = (limit: string | null, stop: string | null): string | null => (limit === null && stop === null ? null : orderAt({ limit, stop }));

/** Whose order it is and, where another hand sent it, who did. */
const byLine = (row: Row): string | null =>
  row.who === "agent" && row.sent_by === "you" ? "agent's draft · sent by you" : row.who && `by ${row.who}`;

/** The notice a toasting row says. */
function noticeOf(row: Row): Notice {
  const fill = FILLS.includes(row.kind);
  const chip = sideQty(row.side, row.qty) || null;
  const now = priced(row.price, row.stop);
  const at = row.was ? `${priced(row.was.price, row.was.stop) ?? "—"} → ${now ?? "—"}` : fill ? (row.price === null ? null : avgPrice(row.price, row.instrument)) : now;
  return { kind: fill ? "filled" : row.kind, title: row.title, chip, at, account: row.account ? row.account.alias || row.account.brokerage : "", by: byLine(row), words: row.words };
}

const boxOf = (el: Element): Box => {
  const { x, y, width, height } = el.getBoundingClientRect();
  return [x, y, width, height];
};

/** What the stack never stands on: the agent's proposal card, each button that sends or stages an order, and the ticket's Sell and Buy. */
const KEPT_CLEAR = ".ta-proposal,.tk-place,.tk-idle-side,.tk-sides,.dm-mkt";

/** `stack` stepped off `KEPT_CLEAR` (`--nt-dx`), placed again on every render and whenever the window resizes,
 *  a card mounts on `body` or goes, or the proposal resizes. */
function useBeside(stack: HTMLElement | null) {
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const sizes = new ResizeObserver(redraw);
    const aim = () => {
      sizes.disconnect();
      const card = document.querySelector(".ta-proposal");
      if (card) sizes.observe(card);
      redraw();
    };
    // The agent's cards are portalled straight onto `body`.
    const mounts = new MutationObserver(aim);
    mounts.observe(document.body, { childList: true });
    addEventListener("resize", redraw);
    aim();
    return () => {
      mounts.disconnect();
      sizes.disconnect();
      removeEventListener("resize", redraw);
    };
  }, []);
  useLayoutEffect(() => {
    if (!stack) return;
    stack.style.removeProperty("--nt-dx");
    stack.removeAttribute("data-left");
    const toasts = [...stack.querySelectorAll(".toast:not([data-limited],[data-ending-style])")].map(boxOf);
    const kept = [...document.querySelectorAll(KEPT_CLEAR)].map(boxOf).filter(([, , w]) => w > 0);
    const canvas = document.querySelector(".fr-center");
    if (!toasts.length || !kept.length || !canvas) return;
    const left = Math.min(...toasts.map(([x]) => x));
    const top = Math.min(...toasts.map(([, y]) => y));
    const extent: Box = [left, top, Math.max(...toasts.map(([x, , w]) => x + w)) - left, Math.max(...toasts.map(([, y, , h]) => y + h)) - top];
    const dx = stackBeside(extent, kept, boxOf(canvas));
    if (dx) stack.style.setProperty("--nt-dx", `${dx}px`);
    // Moved to the left edge, Close all stands on the stack's other side.
    stack.toggleAttribute("data-left", dx < 0);
  });
}

/** A plugin's notice: `<id> · plugin: <title>`, its words under it. */
const pluginNotice = (row: Row) => ({
  type: "notice",
  data: { eid: "notice" },
  timeout: LINGER_MS,
  priority: "low" as const,
  title: (
    <span className="nt-head" data-kind="plugin">
      <i className="dot" />
      <span>
        {row.plugin} · <span className="nt-plugin">plugin</span>: {row.title}
      </span>
    </span>
  ),
  description: row.words && <span className="nt-words">{row.words}</span>,
});

/** Who acted: the agent's mark and name. */
function ActedHead({ agent }: { agent: Row["agent"] }) {
  const logo = agent && AGENT_LOGOS[agent.agent];
  return (
    <span className="nt-head" data-kind="acted">
      {logo ? <img className="nt-mark" src={logo} alt="" /> : <i className="dot" />}
      {agent?.name ?? "Your agent"}
    </span>
  );
}

/** A write that changed what its tool is expected to answer: the kernel's sentences, `words`, a line each, kept until ✕. */
const expectedNotice = (row: Row, words: string) => ({
  type: "notice",
  data: { eid: "notice" },
  timeout: 0,
  priority: "low" as const,
  title: <ActedHead agent={row.agent} />,
  description: (
    <>
      <span className="nt-line">{sentence(row.title)} · expected answers changed</span>
      <span className="nt-told">
        {words.split("\n").map((line) => (
          <span key={line} className="nt-words">
            {line}
          </span>
        ))}
      </span>
    </>
  ),
});

/** What the agent's request `id` changed, and Undo with its count, `onUndone` once nothing is left to take back; `act` its last act, which the kernel may keep no row for (a pane focused). */
function RequestNotice({ id, act, onUndone }: { id: string; act: string; onUndone: () => void }) {
  const row = useRequest(id);
  const { sent, refusal, say, press } = useTakeBack(id);
  const undo = async () => {
    const left = await press(false);
    if (left?.undo === 0) onUndone();
    else if (left) say("The rest is on another desk or layout.");
  };
  return (
    <>
      <span className="nt-line">{row ? requestLine(row) : sentence(act)}</span>
      {row && row.undo > 0 && (
        <span className="nt-do">
          <Button size="small" data-eid="notice.undo" aria-disabled={sent !== null} onClick={() => void undo()}>
            {sent ? "Undoing…" : `Undo ${row.undo}`}
          </Button>
        </span>
      )}
      <Said role="alert" className="nt-words" data-eid="notice.said" said={refusal} />
    </>
  );
}

/** Sign out of the phone's session `session`, `onTaken` once the kernel has; until then its toast stays, saying a refusal. */
function SignOut({ session, onTaken }: { session: string; onTaken: () => void }) {
  const [sent, setSent] = useState(false);
  const [refused, say] = useSaid();
  const press = async () => {
    if (sent) return;
    say(null);
    setSent(true);
    const { status, body } = await verb("remote/sign_out", { session });
    setSent(false);
    if (status === 200) onTaken();
    else say(refusal(status, body));
  };
  return (
    <>
      <Said role="alert" className="nt-words" data-eid="notice.said" said={refused} />
      <span className="nt-do">
        <Button size="small" data-eid="notice.sign_out" aria-disabled={sent} onClick={() => void press()}>
          {sent ? "Signing out…" : "Sign out"}
        </Button>
      </span>
    </>
  );
}

/** `Open in ticket` for the approval `of` finds while the kernel would take its order, `onTaken` once it is there; off or refused, it says why. */
function IntoTicket({ of, onTaken }: { of: (one: Approval) => boolean; onTaken: () => void }) {
  const found = useNode<Approval[]>("approvals").data?.find(of);
  return found?.editable ? <OpenInTicket approval={found} onTaken={onTaken} /> : null;
}
function OpenInTicket({ approval, onTaken }: { approval: Approval; onTaken: () => void }) {
  const { full, take } = useIntoTicket(approval);
  const [sent, setSent] = useState(false);
  const [refused, say] = useSaid();
  const press = async () => {
    if (sent) return;
    say(full);
    if (full !== null) return;
    setSent(true);
    const { status, body } = await take();
    setSent(false);
    if (status === 200) onTaken();
    else say(said(body));
  };
  return (
    <>
      <Said role="alert" className="nt-words" data-eid="notice.said" said={refused} />
      <span className="nt-do">
        <Button size="small" data-eid="notice.ticket" aria-disabled={sent || full !== null} data-tip={full ?? undefined} onClick={() => void press()}>
          Open in ticket
        </Button>
      </span>
    </>
  );
}

/** An order's approval declined, withdrawn or expired: which, the order in its card's words, and the ticket for it. */
const endedNotice = ({ id, how, sentence, why }: Ended, close: () => void) => ({
  id: `approval:${id}`,
  type: "notice",
  data: { eid: "notice" },
  timeout: LINGER_MS,
  priority: "low" as const,
  title: (
    <span className="nt-head" data-kind="ended">
      <i className="dot" />
      {how}
    </span>
  ),
  description: (
    <>
      <span className="nt-words num">{sentence}</span>
      {why && <span className="nt-words">{why}</span>}
      <IntoTicket of={(one) => one.id === id} onTaken={close} />
    </>
  ),
});

/** Whether `row` tells the refusal of the approval `one`: the row it names, else its account's of the agent's order, in the words it answered. */
const refusalOf = (row: Row) => (one: Approval) =>
  row.approval
    ? one.id === row.approval
    : one.account === row.account?.id && one.parked_at <= row.at_utc && !!row.words && String((one.result?.body as { reason?: unknown } | null)?.reason ?? "").includes(row.words);

/** Whether the user's own hand sent the order `row` is of. */
const byHand = (row: Row) => (row.sent_by ?? "you") === "you";

/** Why trading is halted, by the first account to answer (null while it is not), each time that changes. */
function HaltReason({ onRead }: { onRead: (reason: string | null) => void }) {
  const bound = useNode<LinkNode>("link").data?.accounts.filter((row) => row.bound) ?? [];
  const first = useNodes<components["schemas"]["AccountBook"]>(bound.map((row) => `trading/${row.id}/account`)).find((node) => node.data)?.data;
  const reason = first && (first.halt_reason ?? null);
  const say = useEffectEvent(onRead);
  useEffect(() => {
    if (reason !== undefined) say(reason);
  }, [reason]);
  return null;
}

/** The stack's provider around the window, so toasts outlive the views that add them; Show more lifts its limit. */
export default function Notices({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <Toast.Provider limit={open ? Infinity : SHOWN}>
      {children}
      <Stack open={open} onOpen={setOpen} />
    </Toast.Provider>
  );
}

function Stack({ open, onOpen }: { open: boolean; onOpen: (open: boolean) => void }) {
  const toast = Toast.useToastManager();
  /** The manager as of the last render, for the frame handlers below. */
  const manager = useRef(toast);
  manager.current = toast;
  const [container, setContainer] = useState<HTMLDivElement | null>(null);
  const [stack, setStack] = useState<HTMLDivElement | null>(null);
  useBeside(stack);
  const link = useRef<LinkNode | undefined>(undefined);
  link.current = useNode<LinkNode>("link").data;
  /** A page act's account id as its alias, else its brokerage. */
  const nameOf = (id: string) => {
    const row = link.current?.accounts.find((one) => one.id === id);
    return row ? row.alias || row.brokerage : id;
  };
  /** The user's own sounds, which a cue may name: held for the frame handlers below. */
  const own = useRef<OwnSound[]>([]);
  own.current = useNode<OwnSound[]>("ui/sounds").data ?? [];
  /** One burst gate for every cue this page plays. */
  const gate = useRef(burst());
  const hear = (cue: Cue, by: Who | null) => {
    if (cueBridge()) return;
    const play = soundOf(cue, by, heldSounds(setting<unknown>(SOUNDS_KEY, null), own.current), tradingSettings());
    if (play && gate.current(cue, Date.now())) playSound(play.sound, play.volume, own.current);
  };
  /** Each acted toast still up, by id, and the acts it holds. */
  const folds = useRef(new Map<string, Row[]>());
  const addActed = (row: Row) => {
    const { request } = row;
    const id = request ? `request:${request}` : `acted:${row.title}`;
    const held = folds.current.get(id) ?? [];
    folds.current.set(id, [...held, row]);
    const n = held.length + 1;
    const undo = row.undo;
    const toast = {
      timeout: LINGER_MS,
      title: <ActedHead agent={row.agent} />,
      description: request ? (
        <RequestNotice id={request} act={row.title} onUndone={() => manager.current.close(id)} />
      ) : (
        <>
          <span className="nt-line">
            {sentence(row.title)}
            {n > 1 && ` ×${n}`}
          </span>
          {undo && (
            <UndoAct
              undo={undo}
              eid="notice.undo"
              className="nt-do"
              onUndo={() => {
                manager.current.close(id);
                void undoChart(undo.desk, false);
              }}
            />
          )}
        </>
      ),
    };
    if (n > 1) manager.current.update(id, toast);
    else manager.current.add({ id, type: "notice", data: { eid: "notice" }, onClose: () => folds.current.delete(id), ...toast });
  };
  const zone = useRef("UTC");
  zone.current = useDisplayTz();
  /** Each phone's sign-in toast still up, by id, and the sessions it holds. */
  const signIns = useRef(new Map<string, Row["session"][]>());
  /** A phone's new session, Google's and Apple's new-sign-in alert: when, which browser, from where, and Sign out
   *  (the window's alone: a phone signs out only its own sessions); a phone's repeats fold into its one toast. */
  const addSignedIn = async (row: Row) => {
    const node = (await read("remote").catch(() => null)) as RemoteNode | null;
    const session = node?.devices.flatMap((one) => one.sessions).find((one) => one.id === row.session);
    const id = `signed_in:${row.title}`;
    const held = [...(signIns.current.get(id) ?? []), row.session];
    signIns.current.set(id, held);
    const n = held.length;
    const toast = {
      title: (
        <span className="nt-head" data-kind="signed_in">
          <i className="dot" />
          {row.title}
          {n > 1 && ` ×${n}`}
        </span>
      ),
      description: (
        <>
          <span className="nt-cap">{[stamp(row.at_utc, zone.current), session && sessionName(session)].filter(Boolean).join(" · ")}</span>
          {row.words && <span className="nt-words">{row.words}</span>}
          {session && !onPhone() && (
            // A sign-in folded in since keeps the toast: it offers that one's Sign out.
            <SignOut session={session.id} onTaken={() => signIns.current.get(id) === held && manager.current.close(id)} />
          )}
        </>
      ),
    };
    if (n > 1) manager.current.update(id, toast);
    else manager.current.add({ id, type: "notice", data: { eid: "notice" }, timeout: 0, onClose: () => signIns.current.delete(id), ...toast });
  };
  /** The halt notices added, by id, closed once trading is resumed. */
  const halted = useRef<string[]>([]);
  const add = (notice: Notice, id?: string, foot?: (close: () => void) => ReactNode) => {
    const stays = REJECTIONS.includes(notice.kind) || ALWAYS.includes(notice.kind);
    const added: string = manager.current.add({
      id,
      type: "notice",
      data: { eid: "notice" },
      timeout: stays ? 0 : LINGER_MS,
      priority: stays ? "high" : "low",
      title: (
        <span className="nt-head" data-kind={notice.kind}>
          {notice.kind === "filled" ? <Check className="nt-done" size={16} strokeWidth={2.5} aria-label="Executed" /> : <i className="dot" />}
          {notice.title}
        </span>
      ),
      description: (
        <>
          {(notice.chip || notice.at) && (
            <span className="nt-line">
              {notice.chip && <span className="nt-chip">{notice.chip}</span>}
              {notice.at && (notice.chip ? ` at ${notice.at}` : notice.at)}
            </span>
          )}
          <span className="nt-cap">
            {[notice.account, notice.by].filter(Boolean).join(" · ")}
          </span>
          {notice.words && <span className="nt-words">{notice.words}</span>}
          {foot?.(() => manager.current.close(added))}
        </>
      ),
    });
    if (notice.kind === "trading_halted") halted.current.push(added);
  };

  useEffect(() => {
    /** The newest `events` row read; null until a read answers, and that read's rows predate this page and stay silent. */
    let seq: number | null = null;
    /** Seconds when the page began: after a baseline read failed, the rows it could not mark are told by their time. */
    const began = Date.now() / 1000;
    let missed = false;
    /** The agent's acts heard while its working card said them, toasted once it goes. */
    const waiting: Row[] = [];
    const caught = async () => {
      const page = (await read(seq === null ? "events" : `events?after=${seq}`)) as Events;
      const rows = seq !== null ? page.rows : missed ? page.rows.filter((row) => row.at_utc >= began) : [];
      seq = page.seq;
      for (const row of rows) {
        const by = row.kind === "acted" ? "agent" : whoOf(row.source);
        const cue = cueOf(row);
        if (cue) hear(cue, by);
        if (!toasts(row) || !visible(row.kind, tradingSettings())) continue;
        // The ticket, chart line or note the place was sent from says it.
        if (row.kind === "rejected" && byHand(row) && row.account && row.words && (await placeSaid(row.account.id, row.words))) continue;
        if (by !== null && !heldSounds(setting<unknown>(SOUNDS_KEY, null), own.current).who[by]) continue;
        if (row.kind === "acted" && row.words) manager.current.add(expectedNotice(row, row.words));
        else if (row.kind === "acted") (working() ? waiting.push(row) : addActed(row));
        else if (row.kind === "signed_in") await addSignedIn(row);
        else if (row.kind === "plugin") manager.current.add(pluginNotice(row));
        else
          add(
            noticeOf(row),
            row.kind === "rejected" && row.order ? `rejected:${row.order}` : undefined,
            REJECTIONS.includes(row.kind) && (row.approval || !byHand(row)) ? (close) => <IntoTicket of={refusalOf(row)} onTaken={close} /> : undefined,
          );
      }
    };
    /** The reads after the cursor, one at a time in frame order, so none replays a row. */
    const catchUp = () =>
      caught().catch(() => {
        missed ||= seq === null;
      });
    let reading = catchUp();
    const offGone = onGone(() => waiting.splice(0).forEach(addActed));
    // A card coming says the acts again: the acted toasts still up leave and their acts wait with it, to toast folded once it goes.
    const offShown = onShown(() => {
      for (const [id, held] of [...folds.current]) {
        folds.current.delete(id);
        manager.current.close(id);
        waiting.push(...held);
      }
    });
    const exit = (title: string, err: string) => {
      if (!exitFailed(err)) return;
      hear("exit_failed", "exit");
      if (visible("failed", tradingSettings())) add({ kind: "failed", title, chip: null, at: null, account: "Taji", by: null, words: err });
    };
    // What boot could not resume (an exit, a plan, a draft, an account) is state on the exits read, not a frame: a page that joined after the boot reads it.
    read("trading/exits")
      .then((exits) => (exits as HeldExits).notices.forEach((line) => exit("Not resumed", line)))
      .catch(() => {});
    const offFrame = onFrame((event, { path, err, seq }) => {
      // `lagged` lost frames, a `changed events` among them possibly: the rows past the cursor are read anyway.
      if ((path === "events" && event === "changed") || event === "lagged") reading = reading.then(catchUp);
      if (path && event === "changed" && seq !== undefined) heardUndo(path, seq);
      // A Taji-held exit that did not fire, expired, went unconfirmed or was released: the kernel's words, Taji's act.
      if (path === "trading/exits" && event === "failed" && err) exit("Exit failed", err);
    });
    return () => {
      offFrame();
      offGone();
      offShown();
    };
  }, []);
  // The same refusal said again moves to the top instead of stacking a copy: closed, then added anew under its id.
  useEffect(
    () =>
      onRefused(({ account, line, words }) => {
        // A page act's refusal is the user's own click refused; the window's process hears no frame of it.
        const bridge = cueBridge();
        if (bridge) void bridge.refused();
        else hear("rejected", "you");
        const id = `refused:${account}:${words}`;
        manager.current.close(id);
        add({ kind: "refused", title: line, chip: null, at: null, account: nameOf(account), by: null, words }, id);
      }),
    [],
  );
  useEffect(
    () =>
      onEnded((ended) => {
        if (visible("ended", tradingSettings())) manager.current.add(endedNotice(ended, () => manager.current.close(`approval:${ended.id}`)));
      }),
    [],
  );
  // One note at a time, the newest on top; one said before this stack was drawn is over.
  const note = useUndoNote();
  const told = useRef(note?.n);
  useEffect(() => {
    if (!note || note.n === told.current) return;
    told.current = note.n;
    manager.current.close("note");
    manager.current.add({
      id: "note",
      type: "notice",
      data: { eid: "notice.note" },
      timeout: LINGER_MS,
      title: (
        <span className="nt-head" data-kind={note.refused ? "refused" : "note"}>
          <i className="dot" />
          <span className="nt-note">{note.text}</span>
        </span>
      ),
    });
  }, [note]);
  /** Whether the halt that stood before this page was read: only it is told here, one begun since by its event. */
  const stood = useRef(false);
  const standing = (words: string | null) => {
    const first = !stood.current;
    stood.current = true;
    if (words === null) halted.current.splice(0).forEach((id) => manager.current.close(id));
    else if (first) add({ kind: "trading_halted", title: "Trading halted", chip: null, at: null, account: "", by: null, words });
  };
  const live = toast.toasts.filter((one) => one.transitionStatus !== "ending");
  const more = live.filter((one) => one.limited).length;
  useEffect(() => {
    if (open && live.length <= SHOWN) onOpen(false);
  }, [open, live.length]);

  return (
    <div ref={setStack} className="notices" data-eid="notices">
      <HaltReason onRead={standing} />
      <div ref={setContainer} className="nt-stack" />
      {container && <ToastStack container={container} />}
      {live.length > 1 && (
        <div className="nt-acts">
          <Button size="small" data-eid="notices.close-all" onClick={() => toast.close()}>
            Close all
          </Button>
          {more > 0 && (
            <Button size="small" data-eid="notices.more" onClick={() => onOpen(true)}>
              Show more {more}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
