// The working card: the shown desk's running turn at the chart card's foot, its question in the head and one status row,
// the one before it leaving above. The turn is the open `<Chat>`'s while it is on a session; else the desk's working
// hand's chat, followed by subscription alone: no `agent/start`, so none of a start's side effects.
import { settle } from "@taji/kit/shell/motion";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { invalidate, useNode } from "@taji/plugin";
import { replaceEqualDeep } from "@tanstack/react-query";
import { Check } from "lucide-react";
import { motion, useReducedMotion } from "motion/react";
import { type CSSProperties, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Hand } from "../../link/flows";
import { useChat, useTranscript } from "../Chat";
import { type Chat as ChatRow, chatsOf, joined } from "../chats";
import { Dots } from "../Dots";
import { followChat } from "../stream";
import { EMPTY, type Transcript } from "../transcript";
import type { components } from "@taji/wire";
import { show } from "./working";
import { atOf, HUSH_MS, IDLE, panesOf, postedIn, type Row, rowOf, type Turn, turnOf, waitingOf, wroteOf } from "./turn";

type Followed = { session: string; agent: string };
type Approval = components["schemas"]["Approval"];
type ToolSource = components["schemas"]["ToolSource"];

/** The shown desk's turn, one object until some of it moves: `<Chat>`'s while it is on a session, else the desk's working hand's chat, followed on its own. */
export function useTurn(deskId: string): Turn {
  const { session, phase } = useChat();
  const chat = useTranscript();
  const chats = useNode<ChatRow[]>(chatsOf(deskId)).data;
  const hands = useNode<{ hands?: Hand[] }>("agent").data?.hands ?? [];
  const layout = useNode<LayoutNode>(`desk/${deskId}/layout`).data?.panes ?? [];
  const panes = layout.map((pane) => pane.paneId);
  const charts = layout.filter((pane) => pane.kind === "chart");
  const chart = charts.length === 1 ? charts[0]!.paneId : null;
  const approvals = useNode<Approval[]>("approvals").data;

  // Kept through the hush until the desk changes (the island's key) or another of its sessions goes busy.
  const [followed, setFollowed] = useState<Followed | null>(null);
  const busy = joined(chats ?? [], hands).find((row) => row.hand?.state === "working") ?? null;
  if (session !== null) {
    if (followed) setFollowed(null);
  } else if (busy && busy.session !== followed?.session) setFollowed({ session: busy.session, agent: busy.agent });

  const [own, setOwn] = useState<Transcript>(EMPTY);
  // biome-ignore lint/correctness/useExhaustiveDependencies: one subscription per followed session
  useEffect(() => {
    setOwn(EMPTY);
    if (!followed) return;
    const stop = new AbortController();
    followChat(followed.session, setOwn, stop.signal);
    return () => stop.abort();
  }, [followed?.session]);

  // `agent/chats` is read once and no frame marks a new chat: a working session it lacks rereads it, once per session.
  const reread = useRef(new Set<string>()).current;
  const unlisted = chats ? hands.filter((hand) => hand.state === "working" && !chats.some((one) => one.session === hand.session) && !reread.has(hand.session)) : [];
  useEffect(() => {
    if (!unlisted.length) return;
    for (const hand of unlisted) reread.add(hand.session);
    void invalidate(chatsOf(deskId));
  });

  const source = session !== null ? { session, agent: phase.at === "live" ? phase.agent : null, chat } : followed && { ...followed, chat: own };
  const hand = source ? hands.find((one) => one.session === source.session) : undefined;
  const running = source !== null && (source.chat.busy || hand?.state === "working");
  // Raised in the render `running` falls in, so no commit drops the card before the hush holds it.
  const [was, setWas] = useState(running);
  const [tail, setTail] = useState(false);
  if (running !== was) {
    setWas(running);
    setTail(!running);
  }
  useEffect(() => {
    if (!tail) return;
    const timer = setTimeout(() => setTail(false), HUSH_MS);
    return () => clearTimeout(timer);
  }, [tail]);

  const last = useRef(IDLE);
  if (!source) return IDLE;
  const { ask, images, items } = turnOf(source.chat);
  const waiting = running ? waitingOf(hand, approvals) : null;
  return (last.current = replaceEqualDeep(last.current, {
    live: running || tail,
    ask,
    row: waiting !== null ? { text: waiting, running: false, waiting: true } : rowOf(items, hand?.last?.text ?? null),
    lit: panesOf(items, source.agent, deskId, panes, chart),
    wrote: wroteOf(items, source.agent, deskId, chart),
    at: atOf(items, source.agent, deskId, panes, chart),
    answered: postedIn(items, source.agent, "ui/takeaway"),
    sourced: postedIn(items, source.agent, "ui/sources"),
    images,
    chat: source.agent !== null ? { session: source.session, agent: source.agent } : null,
  }));
}

/** The working card; `turn.row` non-null. `sources` the tools its turn read, drawn between its head and its row. */
export function Thread({ turn, sources = [], onOpen }: { turn: Turn; sources?: ToolSource[]; onOpen: () => void }) {
  const still = useReducedMotion() === true;
  // On screen until unmounted, the exit fade included.
  useLayoutEffect(show, []);
  const row = turn.row!;
  // The row before this one, held while it leaves; a change of `running` alone swaps dots for a check in place.
  const [shown, setShown] = useState(row);
  const [gone, setGone] = useState<Row | null>(null);
  if (row.text !== shown.text) {
    setGone(shown);
    setShown(row);
  }
  const rise = (y: number) => (still ? {} : { y });
  return (
    <motion.section
      className="ta"
      data-eid="agent.thread"
      data-dock="center"
      aria-label="Agent's progress"
      initial={{ opacity: 0, ...rise(6) }}
      animate={{ opacity: 1, ...rise(0) }}
      exit={{ opacity: 0, ...rise(6) }}
      transition={settle}
    >
      <div className="ta-head">
        <button type="button" className="ta-open" data-eid="agent.thread.open" aria-label="Agent, open the conversation" onClick={onOpen}>
          Agent
        </button>
        {turn.ask && <span className="ta-ask">{turn.ask}</span>}
      </div>
      {sources.length > 0 && (
        <ul className="ta-sources" data-eid="agent.sources" aria-label="Sources read" style={{ "--n": sources.length } as CSSProperties}>
          {sources.map((source, i) => {
            const picture = source.image === null ? undefined : turn.images[source.image];
            return (
              <motion.li
                key={source.name}
                className="ta-source"
                data-eid="agent.source"
                initial={{ opacity: 0, ...rise(6) }}
                animate={{ opacity: 1, ...rise(0) }}
                transition={still ? { duration: 0 } : { ...settle, delay: i * 0.08 }}
              >
                <div className="ta-well">{picture && <img src={picture} alt={`${source.name}'s screen`} />}</div>
                <strong>{source.name}</strong>
                {source.parts.map((part) => (
                  <span key={part} className="ta-part">
                    <Check size={12} aria-hidden="true" />
                    {part}
                  </span>
                ))}
              </motion.li>
            );
          })}
        </ul>
      )}
      <div className="ta-rows" role="status">
        {gone && (
          <motion.div
            key={gone.text}
            className="ta-row"
            data-gone=""
            data-running={gone.running ? "" : undefined}
            data-waiting={gone.waiting ? "" : undefined}
            aria-hidden="true"
            initial={false}
            animate={{ opacity: 0, ...rise(-10) }}
            transition={settle}
          >
            {!gone.running && !gone.waiting && <Check size={14} aria-hidden="true" />}
            <span>{gone.text}</span>
          </motion.div>
        )}
        <motion.div
          key={row.text}
          className="ta-row"
          data-eid="agent.thread.row"
          data-running={row.running ? "" : undefined}
          data-waiting={row.waiting ? "" : undefined}
          initial={{ opacity: 0, ...rise(10) }}
          animate={{ opacity: 1, ...rise(0) }}
          transition={settle}
        >
          {!row.running && !row.waiting && <Check size={14} aria-hidden="true" />}
          <span>{row.text}</span>
          {row.running && <Dots />}
        </motion.div>
      </div>
    </motion.section>
  );
}
