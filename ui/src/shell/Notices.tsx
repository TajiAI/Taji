// The window's one toast stack, Base UI toasts on `Float` at the chart's top right, newest on top: the order notices
// here and the alert fires (`chart/toasts.tsx`). One notice per order row of the kernel's `events` node, whoever acted:
// each `changed events` frame, and a `lagged` one, reads the rows after the last one read, one read at a time, and the row's own title,
// side, quantity and prices are the toast's words. Nothing toasts for what stood before the first read (the baseline); when that read failed, the first to answer toasts the rows from this page's start on.
// Rejected, a page act's refusal and a phone's new Remote Control session (with Sign out) stay until ✕; the rest leave on
// their own. Trading settings' Show only rejection
// notifications keeps only those, and Sounds' Who filter hides a notice by who acted. Each row plays its sound cue,
// shown or not (`cues.ts`), as does a Taji-held exit that failed (`failed trading/exits`, and each of the exits read's
// `notices`, what boot could not resume): in a browser this page
// decides; in Taji's window the window's process does, open or closed, and this page only tells it of its own
// refusals (`cueBridge`). An agent's desk write (`acted`) toasts its mark and name and the act, a repeat folding in as ×N,
// with Undo (the desk's `chart/undo`) while no later undo frame on its desk says another change stands above it.
import { Check } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { Toast } from "@base-ui/react/toast";
import ToastStack from "@taji/kit/ui/ToastStack";
import { avgPrice, orderAt, qty, sentence } from "@taji/kit/book/rows";
import type { KernelInstrument } from "@taji/kit/chart/instrument";
import { onFrame, read, setting, useDisplayTz, useNode, verb, type LinkNode, tradingSettings } from "@taji/plugin";
import { playSound } from "@taji/kit/trade/sounds";
import type { OwnSound } from "@taji/kit/trade/sounds/names";
import { burst, cueBridge, cueOf, exitFailed, heldSounds, soundOf, SOUNDS_KEY, whoOf, type Cue, type Who } from "@taji/kit/shell/cues";
import { onPhone, onRefused } from "@taji/plugin/host";
import { undoChart } from "@taji/plugin/window";
import { stamp } from "../connections/Channels";
import { sessionName, type RemoteNode } from "../connections/Remote";
import { AGENT_LOGOS } from "../link/Ask";
import { heardUndo, UndoAct } from "./undo";
import type { components } from "@taji/wire";
import "./notices.css";

type HeldExits = components["schemas"]["HeldExits"];

type Notice = { kind: string; title: string; chip: string | null; at: string | null; account: string; who: string | null; words: string | null };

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
  words: string | null;
  account: { alias: string; brokerage: string } | null;
  /** The chat that acted, `null` from the user's own agent app. */
  agent: { session: string; agent: string; name: string } | null;
  /** An act the desk's chart undo takes back: `seq` the act's own `desk/<desk>/undo` frame. */
  undo: { desk: string; seq: number } | null;
};
type Events = { seq: number; rows: Row[] };

/** A fill's kinds toast as one (the ✓); a partial is one too. */
const FILLS = ["filled", "exit_fired", "partial"];
/** A phone's new Remote Control session: shown whatever the trading filter, and kept until ✕. */
const SECURITY = ["signed_in"];
/** The kinds that toast; `parked`, `relink`, `trading_halted` and `plugin` do not. */
const TOASTED = [...FILLS, "placed", "modified", "cancelled", "rejected", "refused", "acted", ...SECURITY];
/** What stays until ✕: a rejection, a page act's refusal, the window's own exit failure. */
const REJECTIONS = ["rejected", "refused", "failed"];
const LINGER_MS = 6000;
const SHOWN = 3;

/** Whether a notice shows, by Trading settings' Show only rejection notifications; its sound is the cues', shown or not. */
const visible = (kind: string, settings: { rejections_only: boolean }): boolean =>
  SECURITY.includes(kind) || !settings.rejections_only || REJECTIONS.includes(kind);

/** A price as the toast writes it: a stop limit names its limit and its stop; none is null. */
const priced = (limit: string | null, stop: string | null): string | null => (limit === null && stop === null ? null : orderAt({ limit, stop }));

/** The notice a toasting row says. */
function noticeOf(row: Row): Notice {
  const fill = FILLS.includes(row.kind);
  const chip = [row.side && sentence(row.side), row.qty && qty(row.qty)].filter(Boolean).join(" ") || null;
  const now = priced(row.price, row.stop);
  const at = row.was ? `${priced(row.was.price, row.was.stop) ?? "—"} → ${now ?? "—"}` : fill ? (row.price === null ? null : avgPrice(row.price, row.instrument)) : now;
  return { kind: fill ? "filled" : row.kind, title: row.title, chip, at, account: row.account ? row.account.alias || row.account.brokerage : "", who: row.who, words: row.words };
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
  /** Each acted toast still up, by id, and how many acts it holds. */
  const folds = useRef(new Map<string, number>());
  const addActed = (row: Row) => {
    const id = `acted:${row.title}`;
    const n = (folds.current.get(id) ?? 0) + 1;
    folds.current.set(id, n);
    const logo = row.agent && AGENT_LOGOS[row.agent.agent];
    const undo = row.undo;
    const toast = {
      title: (
        <span className="nt-head" data-kind="acted">
          {logo ? <img className="nt-mark" src={logo} alt="" /> : <i className="dot" />}
          {row.agent?.name ?? "Your agent"}
        </span>
      ),
      description: (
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
    else manager.current.add({ id, type: "notice", data: { eid: "notice" }, timeout: LINGER_MS, onClose: () => folds.current.delete(id), ...toast });
  };
  const zone = useRef("UTC");
  zone.current = useDisplayTz();
  /** Each phone's sign-in toast still up, by id, and how many sign-ins it holds. */
  const signIns = useRef(new Map<string, number>());
  /** A phone's new session, Google's and Apple's new-sign-in alert: when, which browser, from where, and Sign out
   *  (the window's alone: a phone signs out only its own sessions); a phone's repeats fold into its one toast. */
  const addSignedIn = async (row: Row) => {
    const node = (await read("remote").catch(() => null)) as RemoteNode | null;
    const session = node?.devices.flatMap((one) => one.sessions).find((one) => one.id === row.session);
    const id = `signed_in:${row.title}`;
    const n = (signIns.current.get(id) ?? 0) + 1;
    signIns.current.set(id, n);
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
            <span className="nt-do">
              <Button
                size="small"
                data-eid="notice.sign_out"
                onClick={() => {
                  manager.current.close(id);
                  void verb("remote/sign_out", { session: session.id });
                }}
              >
                Sign out
              </Button>
            </span>
          )}
        </>
      ),
    };
    if (n > 1) manager.current.update(id, toast);
    else manager.current.add({ id, type: "notice", data: { eid: "notice" }, timeout: 0, onClose: () => signIns.current.delete(id), ...toast });
  };
  const add = (notice: Notice, id?: string) => {
    manager.current.add({
      id,
      type: "notice",
      data: { eid: "notice" },
      timeout: REJECTIONS.includes(notice.kind) ? 0 : LINGER_MS,
      priority: REJECTIONS.includes(notice.kind) ? "high" : "low",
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
            {[notice.account, notice.who && `by ${notice.who}`].filter(Boolean).join(" · ")}
          </span>
          {notice.words && <span className="nt-words">{notice.words}</span>}
        </>
      ),
    });
  };

  useEffect(() => {
    /** The newest `events` row read; null until a read answers, and that read's rows predate this page and stay silent. */
    let seq: number | null = null;
    /** Seconds when the page began: after a baseline read failed, the rows it could not mark are told by their time. */
    const began = Date.now() / 1000;
    let missed = false;
    const caught = async () => {
      const page = (await read(seq === null ? "events" : `events?after=${seq}`)) as Events;
      const rows = seq !== null ? page.rows : missed ? page.rows.filter((row) => row.at_utc >= began) : [];
      seq = page.seq;
      for (const row of rows) {
        const by = row.kind === "acted" ? "agent" : whoOf(row.source);
        const cue = cueOf(row.kind);
        if (cue) hear(cue, by);
        if (!TOASTED.includes(row.kind) || !visible(row.kind, tradingSettings())) continue;
        if (by !== null && !heldSounds(setting<unknown>(SOUNDS_KEY, null), own.current).who[by]) continue;
        if (row.kind === "acted") addActed(row);
        else if (row.kind === "signed_in") await addSignedIn(row);
        else add(noticeOf(row));
      }
    };
    /** The reads after the cursor, one at a time in frame order, so none replays a row. */
    const catchUp = () =>
      caught().catch(() => {
        missed ||= seq === null;
      });
    let reading = catchUp();
    const exit = (err: string) => {
      if (!exitFailed(err)) return;
      hear("exit_failed", "exit");
      if (visible("failed", tradingSettings())) add({ kind: "failed", title: "Exit failed", chip: null, at: null, account: "Taji", who: null, words: err });
    };
    // What boot could not resume is state on the exits read, not a frame: a page that joined after the boot reads it.
    read("trading/exits")
      .then((exits) => (exits as HeldExits).notices.forEach(exit))
      .catch(() => {});
    return onFrame((event, { path, err, seq }) => {
      // `lagged` lost frames, a `changed events` among them possibly: the rows past the cursor are read anyway.
      if ((path === "events" && event === "changed") || event === "lagged") reading = reading.then(catchUp);
      if (path && event === "changed" && seq !== undefined) heardUndo(path, seq);
      // A Taji-held exit that did not fire, expired, went unconfirmed or was released: the kernel's words, Taji's act.
      if (path === "trading/exits" && event === "failed" && err) exit(err);
    });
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
        add({ kind: "refused", title: line, chip: null, at: null, account: nameOf(account), who: null, words }, id);
      }),
    [],
  );
  const live = toast.toasts.filter((one) => one.transitionStatus !== "ending");
  const more = live.filter((one) => one.limited).length;
  useEffect(() => {
    if (open && live.length <= SHOWN) onOpen(false);
  }, [open, live.length]);

  return (
    <div className="notices" data-eid="notices">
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
