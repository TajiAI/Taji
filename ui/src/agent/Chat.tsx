// A desk's chat session and its assistant-ui external-store runtime (`<Chat deskId>`), mounted in `Frame` whenever a
// desk is open so the session, its `/ws/agent` frames subscription, the transcript fold (`transcript.ts`), the queue,
// and the `pagehide` stop live above the conversation surface (`Agent.tsx`). A frame folded in renders this provider and
// the message it lands in: what no token changes is `useChat`, one object until some of it moves, the transcript itself
// `useTranscript`, and the kit's thread takes its messages only while it is on screen (`setDrawn`).
import { AssistantRuntimeProvider, MessageNotSentError, useExternalStoreRuntime, type AppendMessage, type AssistantRuntime, type QuoteInfo, type ThreadMessageLike, type TriggerItem } from "@assistant-ui/react";
import { createContext, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type Dispatch, type PropsWithChildren, type SetStateAction } from "react";
import { textOf } from "@taji/kit/state/item";
import { decimalsOf, fmtPrice, orderTick, precision, specOf, type WireSpec } from "@taji/kit/chart/instrument";
import Said, { useSaid, type SaidValue } from "@taji/kit/ui/Said";
import { useCompact } from "@taji/kit/shell/compact";
import { useLink } from "@taji/kit/state/link";
import { useItems } from "@taji/plugin/host";
import type { LayoutNode } from "@taji/kit/shell/layout";
import { getProduct, invalidate, keep, onFrame, read, useNode, verb, verbOnLeave, type Product } from "@taji/plugin";
import { contentOf, EMPTY, follow as followed, lastPick, live, messages, pend, pends, questionAt, retired, said, taken, unpend, type Mention, type Option, type Picture, type Phase, type Queued, type Started, type Tool, type Transcript } from "./transcript";
import { followChat } from "./stream";
import { answered, publishDrawing, useDrawn } from "./drawing";
import { commandOf, commandText, ComposerLayer, drawnComposer, fromDataUrl, MENTIONS_MAX, ownSets, perform, pluginWords, Pictures, picturesOf, quoted, refusal, slashItems, toFile, type Own, type Run } from "./composer";
import type { PluginRow } from "../shell/installed";
import { focusedPaneOf, refusedLine, wordOf } from "../shell/layout";
import { productOf } from "../shell/Fault";
import { keepPick, keptConfig, type Config, type Sets } from "./Options";
import { AGENT_KEY, chatsOf, chosenAgent, useChats, type ChatAsk } from "./chats";
import { draftOf, keepDraft, leaveBack, onDrafts, takeBack, useDraftText, type Back } from "./drafts";
import type { components } from "@taji/wire";

export type Agent = {
  id: string;
  name: string;
  installed: boolean;
  why: string | null;
  /** The last Desk's agent, a hand-off's included. */
  last: boolean;
  /** Its sign-in in the browser once a start was refused for want of one. */
  sign_in?: components["schemas"]["SignIn"] | null;
};

/** A thing of the desk `@` offers: its tree path, read at Send unless it brings its own `text` (a pane head's Ask). */
export type Chip = Mention & { path: string; text?: string };
/** The kernel's caps on a question's mentions' sizes: each 32 KiB, 64 KiB together. The agent reads the rest itself. */
const MENTION_MAX = 32 * 1024;
const MENTIONS_TOTAL = 64 * 1024;

type Playbook = components["schemas"]["PlaybookEntry"];
type PlaybookRun = components["schemas"]["PlaybookRun"];
/** A run's line while it reads: its studies' and tables' symbols read of all; null once it has ended or failed (`text`
 *  is set as its steps end, `view` once its answer opens), or before any step has started. */
const readingLine = (run: PlaybookRun): string | null => {
  if (run.reason !== null || run.view !== null || run.text !== null) return null;
  const steps = [...run.studies, ...run.tables];
  const of = steps.reduce((sum, step) => sum + step.of, 0);
  return of ? `Reading ${steps.reduce((sum, step) => sum + step.done, 0)} of ${of} symbols…` : null;
};
/** A playbook the empty ask box offers: its question, what it is asked on, and its params. */
export type Offer = { id: string; question: string; on: string; params: Record<string, unknown> };
/** A signal the box points at: the `when` of a playbook param that `fills` a `signal`, in the events shape a study takes,
 *  and what it is called. */
export type Signal = { when: components["schemas"]["EventsAsk"]; word: string };
type ChartView = components["schemas"]["ChartView"];

/** The playbooks the box offers (Guide6): each with a param that `fills` a `symbol`, `symbols` or `signal` and no other
 *  param lacking a default, the fill the chart's `item` or the pointed `signal`. Any other playbook needing more
 *  (`earnings-hold`'s `report`) waits for an agent. */
export const offers = (rows: Playbook[], item: string | null, signal: Signal | null): Offer[] =>
  rows.flatMap((row): Offer[] => {
    const names = Object.keys(row.params);
    const filled = names.filter((name) => row.params[name]!.fills);
    if (!filled.length || names.some((name) => !row.params[name]!.fills && row.params[name]!.default == null)) return [];
    const fill = (name: string) => ({ symbol: item, symbols: item === null ? null : [item], signal: signal?.when ?? null })[row.params[name]!.fills!];
    if (filled.some((name) => fill(name) === null)) return [];
    const signalled = filled.some((name) => row.params[name]!.fills === "signal");
    return [{ id: row.id, question: row.question, on: signalled ? signal!.word : textOf(item!), params: Object.fromEntries(filled.map((name) => [name, fill(name)])) }];
  });

type Drawn = { id?: string; kind?: string; body?: { primitive?: { payload?: { anchor?: { price?: number }; tool?: string; points?: { price?: number }[] } } } };

/** A horizontal line's price, off its anchor, or a horizontal ray's, off its one point (a `drawing` of that tool); else undefined. */
const levelOf = (drawn: Drawn): number | undefined => {
  const payload = drawn.body?.primitive?.payload;
  if (drawn.kind === "horizontal") return payload?.anchor?.price;
  return drawn.kind === "drawing" && payload?.tool === "horizontal_ray" ? payload.points?.[0]?.price : undefined;
};

const paneOpen = (layout: LayoutNode, id: number) => [...layout.panes, ...(layout.answers ?? [])].some((one) => ("paneId" in one ? one.paneId : one.pane_id) === id);

/** A level's price as the chart prints it: at its tick ladder's rung, else at the chart's precision; the price sent is unchanged. */
const priceText = (price: number, wire: WireSpec | null | undefined): string => {
  const spec = specOf(wire);
  return fmtPrice(price, spec, spec.ticks?.length ? decimalsOf(orderTick(spec, 2, price)) : precision([{ o: price, h: price, l: price, c: price }], spec));
};

/** The first chip naming an open pane, an answer or a chart's selected drawing: that pane's id, or that chart's. */
const pointedOf = (deskId: string, chips: Chip[], layout: LayoutNode) =>
  chips.map((chip) => ({ chip, pane: new RegExp(`^desk/${deskId}/layout/panes/(\\d+)$`).exec(chip.path)?.[1], chart: new RegExp(`^desk/${deskId}/chart/(\\d+)/selection$`).exec(chip.path)?.[1] })).find((one) => (one.pane ?? one.chart) !== undefined && paneOpen(layout, Number(one.pane ?? one.chart)));

/** The chart pane whose selected drawing the box points at, whose view `signalOf` reads; null for none. */
export const pointedChart = (deskId: string, chips: Chip[], layout: LayoutNode): number | null => {
  const chart = pointedOf(deskId, chips, layout)?.chart;
  return chart === undefined ? null : Number(chart);
};

/** A chart view's bar session as a trigger names it: an intraday stock's or future's hours, else the regular session. */
const barSession = (session: ChartView["session"]): components["schemas"]["BarSession"] => (session === "24h" ? "24h" : session === "extended" || session === "pre" || session === "post" ? "extended" : "regular");

/** What the box points at, the first chip naming a pane, an answer or a chart's selected drawing, else the focused pane,
 *  as a signal: a `taji.table` or `taji.card` over a product whose words are its `symbols` alone, else the chart's `item`
 *  (its rows the events); or one horizontal line or ray on a chart, its price read off the chip's inlined selection, the
 *  item (`kind:key`), interval and session off that chart's `view` (`pointedChart`): a level trigger `crosses` its price.
 *  Words the events shape cannot carry leave it null. */
export function signalOf(deskId: string, layout: LayoutNode, chips: Chip[], item: string | null, view: (Pick<ChartView, "symbol" | "timeframe" | "session"> & { instrument?: WireSpec | null }) | null): Signal | null {
  const pointed = pointedOf(deskId, chips, layout);
  if (pointed?.chart !== undefined) {
    const drawn = JSON.parse(pointed.chip.text!) as Drawn[];
    const price = drawn.length === 1 ? levelOf(drawn[0]!) : undefined;
    const symbol = view?.symbol;
    const interval = view?.timeframe;
    if (!symbol || !interval || typeof price !== "number") return null;
    return { when: { trigger: { symbol, when: "crosses", price, interval, session: barSession(view.session) }, symbols: [symbol], timeframe: interval }, word: `${textOf(symbol)} ${priceText(price, view.instrument)}` };
  }
  const id = pointed?.pane === undefined ? focusedPaneOf(layout.layout) : Number(pointed.pane);
  const pane = [...layout.panes, ...(layout.answers ?? [])].find((one) => ("paneId" in one ? one.paneId : one.pane_id) === id);
  const read = pane && (pane.kind === "taji.table" || pane.kind === "taji.card") ? productOf(pane.props) : null;
  if (!pane || !read || Object.keys(read.words).some((word) => word !== "symbols")) return null;
  const symbols = read.words.symbols ? read.words.symbols.split(",").map((one) => one.trim()) : item ? [item] : [];
  return symbols.length ? { when: { product: read.product, symbols, timeframe: null, where: {} }, word: pane.title ?? read.product } : null;
}

/** A chip's node as the agent gets it: compact JSON, cut at `cap` bytes with where the rest is. A `get/<product>` read is
 *  decoded as the window reads it (details' Arrow its flat row), never parsed as JSON off the wire. */
export async function mentionText(path: string, cap = MENTION_MAX): Promise<string> {
  const [at, query = ""] = path.split("?") as [string, string?];
  const node = at.startsWith("get/") ? getProduct(at.slice(4) as Product, query) : read(path);
  const said = await node.then(
    (node) => JSON.stringify(node),
    (error: unknown) => `Taji could not read ${path}: ${error instanceof Error ? error.message : String(error)}`,
  );
  const bytes = new TextEncoder().encode(said);
  if (bytes.length <= cap) return said;
  const tail = `\n… cut here: read ${at.startsWith("get/") ? path : `read/${path}`} for the rest`;
  return new TextDecoder().decode(bytes.slice(0, cap - new TextEncoder().encode(tail).length)).replace(/\uFFFD$/, "") + tail;
}

/** Each chip's node read now, the five sharing the kernel's 64 KiB. */
const mentioned = (chips: Chip[]) => {
  const cap = Math.min(MENTION_MAX, Math.floor(MENTIONS_TOTAL / Math.max(chips.length, 1)));
  return Promise.all(chips.slice(0, MENTIONS_MAX).map(async (chip) => ({ uri: chip.uri, name: chip.name, text: chip.text ?? (await mentionText(chip.path, cap)) })));
};

/** A sent question's mentions as chips again, to send them anew (Retry, an edit). */
const chipsOf = (mentions: Mention[] | undefined): Chip[] => (mentions ?? []).map((one) => ({ ...one, path: one.uri.slice("taji://".length) }));

const text = (message: AppendMessage) => {
  const body = message.content
    .map((part) => (part.type === "text" ? part.text : ""))
    .join("")
    .trim();
  const quote = (message.metadata?.custom as { quote?: { text: string; messageId: string } } | undefined)?.quote;
  return quoted(body, quote);
};

const pictures = new Pictures();
const NO_CONFIG: Config = [];
const NO_THREAD: ThreadMessageLike[] = [];
/** The kit keeps a message's conversion only while this is the same function. */
const convertMessage = (message: ThreadMessageLike) => message;

/** A question from its press until the kernel has it. `message` is the kit's own, which a refusal returns to the composer; a Retry has none. */
type Asked = { id: number; message: AppendMessage | null; words: string; chips: Chip[]; images: Picture[]; deskId: string | null };

/** What of the transcript no token changes; `empty` with no question sent either. */
export type ChatFacts = Omit<Transcript, "items" | "pending"> & { empty: boolean };

export type ChatState = {
  deskId: string | null;
  symbol: string | null;
  agents: Agent[] | null;
  agentsError: Error | null;
  name: (id: string) => string;
  phase: Phase;
  setPhase: Dispatch<SetStateAction<Phase>>;
  chat: ChatFacts;
  /** Stop pressed, and the turn not ended yet. */
  stopping: boolean;
  /** Stops the turn: its queued messages come back to the composer. */
  stop: () => Promise<void>;
  /** Told by the surface whether its thread is on screen: until it is, the kit's thread stays as it last was. */
  setDrawn: (drawn: boolean) => void;
  session: string | null;
  config: Config;
  /** Starts the desk's chat unless one is starting or open: the surface on show, a composer's Send. */
  ensure: () => void;
  /** "Sent", a playbook run's progress, or the kernel's refusal of a question, for a composer's polite line. */
  said: SaidValue | null;
  start: (agent: string, options?: { reopen?: string; fresh?: true }) => Promise<void>;
  chips: Chip[];
  setChips: Dispatch<SetStateAction<Chip[]>>;
  /** Puts `chip` on the draft once; at the kernel's cap it adds nothing and the composer's line says so. */
  mention: (chip: Chip) => void;
  editing: boolean;
  refused: string | null;
  noImages: string | null;
  history: boolean;
  showHistory: () => void;
  rowActions: {
    agent: string;
    rename: (id: string, title: string) => Promise<void>;
    remove: (id: string) => Promise<void>;
  };
  items: TriggerItem[];
  /** The open desk's layout, as the Window commands and the mentions read it. */
  layout: LayoutNode | undefined;
  runOwn: (name: Own) => void;
  /** A `/` row picked: Taji's own command, a Window or Plugins one that needs no more typing runs, one that takes an argument waits for it. */
  choose: (item: TriggerItem) => void;
  /** Why the last Window or Plugins command did not run, drawn in the composer until its next edit. */
  refusal: string | null;
  clearRefusal: () => void;
  setOptions: (sets: Sets) => Promise<void>;
  planAnswer: (request: string, option: Option) => Promise<void>;
  taskStop: (task: string) => Promise<void>;
  unqueue: (id: string) => Promise<void>;
  runtime: AssistantRuntime;
  /** In an empty chat, the playbooks the chart's symbol or a pointed signal fills; else none. */
  offers: Offer[];
  /** Runs `offer` on the desk: the kernel opens its card as the desk's answer. False when the kernel refused it, its words said. */
  runOffer: (offer: Offer) => Promise<boolean>;
  /** The offer's run while it reads, "Reading N of M symbols…", as the polite line also says it. */
  reading: string | null;
};

const ChatContext = createContext<ChatState | null>(null);

export function useChat(): ChatState {
  const value = useContext(ChatContext);
  if (!value) throw new Error("useChat must be used inside <Chat>");
  return value;
}

const TranscriptContext = createContext<Transcript>(EMPTY);
/** The chat's whole transcript, a new one each frame folded in. */
export const useTranscript = () => useContext(TranscriptContext);

/** `acts` under one identity for the component's life, each call the last render's. */
function useActs<T extends Record<string, (...args: never[]) => unknown>>(acts: T): T {
  const latest = useRef(acts);
  latest.current = acts;
  return useState(() => Object.fromEntries(Object.keys(acts).map((name) => [name, (...args: never[]) => latest.current[name]!(...args)])) as T)[0];
}

/** Says the desk's drawing as it starts, then its title as its answer opens: once each, however it grows between. */
function DrawingSaid({ deskId }: { deskId: string }) {
  const drawing = useDrawn(deskId);
  const [said, say] = useSaid();
  const last = useRef(drawing);
  useEffect(() => {
    const was = last.current;
    last.current = drawing;
    if (was?.call === drawing?.call) return;
    const word = (one: { title: string | null }) => one.title ?? wordOf("taji.view");
    say([was && answered(was.call) && word(was), drawing && `Drawing ${word(drawing)}`].filter(Boolean).join(". "));
  }, [drawing, say]);
  return <Said className="said-unseen" data-eid="agent.drawing.said" said={said} />;
}

export function Chat({
  deskId,
  chart = null,
  popped = false,
  agentPage = false,
  chatAsk = null,
  onAsked,
  onSend,
  children,
}: PropsWithChildren<{
  deskId: string | null;
  /** The focused chart's node: the playbook offers fill its symbol. */
  chart?: string | null;
  /** The conversation is out in its own OS window, seen from either page: `pagehide` docks rather than stopping, and
   *  its coming back follows the desk's current chat. */
  popped?: boolean;
  /** This page is the Agent's own OS window (`Window.tsx`), which has no chart pixels to attach. */
  agentPage?: boolean;
  /** The left bar's ask: run once the desk shown is the ask's, then handed back through `onAsked`. */
  chatAsk?: ChatAsk | null;
  onAsked?: () => void;
  /** A question left a composer, sent or held for a start: the frame shows the conversation where it last was. */
  onSend?: () => void;
}>) {
  const agentsRead = useNode<Agent[]>("agent/adapters");
  const agents = agentsRead.data ?? null;
  const layout = useNode<LayoutNode>(deskId ? `desk/${deskId}/layout` : null).data;
  const item = useNode<{ symbol?: string | null }, string | null>(chart ? `${chart}/view` : null, (view) => view.symbol ?? null).data ?? null;
  const symbol = item === null ? null : textOf(item);
  const playbooks = useNode<Playbook[]>(deskId ? `desk/${deskId}/playbooks` : null).data;
  const [phase, setPhase] = useState<Phase>({ at: "pick" });
  const [chat, setChat] = useState<Transcript>(EMPTY);
  const [drawn, setDrawn] = useState(false);
  const [stopping, setStopping] = useState(false);
  if (stopping && !chat.busy) setStopping(false);
  const [history, setHistory] = useState(false);
  const chatsPath = deskId ? chatsOf(deskId) : null;
  const chats = useChats(history ? deskId : null);
  const name = useCallback((id: string) => agents?.find((one) => one.id === id)?.name ?? id, [agents]);
  // New chat or a reopen while a start is in flight: the user's last pick is the chat the panel lands on.
  const [pick] = useState(lastPick);
  const chips = useSyncExternalStore(onDrafts, () => draftOf(deskId).chips);
  const setChips: Dispatch<SetStateAction<Chip[]>> = useCallback(
    (next) => {
      if (deskId !== null) keepDraft(deskId, { chips: typeof next === "function" ? next(draftOf(deskId).chips) : next });
    },
    [deskId],
  );
  // The chat an `agent/edit` in flight forks: it takes no question while its fork opens.
  const [forking, setForking] = useState<string | null>(null);

  // The desk's current chat; `reopen` one of its chats; `fresh` a new one.
  const start = async (agent: string, { reopen, fresh }: { reopen?: string; fresh?: true } = {}) => {
    keep(AGENT_KEY, agent);
    setHistory(false);
    const waits = held.current?.deskId === deskId ? held.current.id : null;
    setChat((at) => ({ ...EMPTY, pending: at.pending?.filter((one) => one.id === waits) }));
    setPhase({ at: "starting", agent });
    const reply = await pick(() => verb("agent/start", { agent, desk: deskId ?? "", config: keptConfig(agent), ...(reopen ? { session: reopen } : {}), ...(fresh ? { new: true } : {}) }));
    if (!reply) return;
    const { status, body } = reply;
    const started = body as Partial<Started> | null;
    const session = started?.session;
    setPhase(status === 200 && session ? live({ ...started, agent, session }) : { at: "failed", agent, why: said(body, status), code: (body as { error?: string } | null)?.error ?? null });
  };

  // Another desk shown, or the conversation back from its OS window (which may have opened another chat): the desk's
  // current chat, held by the kernel, so it answers at once.
  const seen = useRef({ deskId, popped });
  useEffect(() => {
    const was = seen.current;
    seen.current = { deskId, popped };
    if (was.deskId === deskId && !(was.popped && !popped)) return;
    if (phase.at !== "pick") void start(phase.agent);
  }, [deskId, popped]);

  // The left bar's ask, once its desk is the one shown. After the follow start above, so the ask is the last start and
  // the chat the panel lands on; `ensure` leaves the desk to it.
  // biome-ignore lint/correctness/useExhaustiveDependencies: an ask runs once, when it comes; the chat it lands on changing must not rerun it
  useEffect(() => {
    if (!chatAsk || chatAsk.desk !== deskId) return;
    // The chat already open: shown, not resumed.
    if ("session" in chatAsk && open && chatAsk.session === session) return void onAsked?.();
    void start(chatAsk.agent, "session" in chatAsk ? { reopen: chatAsk.session } : { fresh: true });
    onAsked?.();
  }, [chatAsk, deskId]);

  // Whether a chat is open or on its way. Else the one to start: an ended chat's own agent, which reopens the desk's
  // current chat (`agent/start` resumes it); else the kernel's agent, which a link sheet's hand-off may have picked, else
  // this window's last pick.
  const coming = () => phase.at === "starting" || (phase.at === "live" && !chat.ended) || (chatAsk !== null && chatAsk.desk === deskId);
  const startable = () => (phase.at === "live" ? phase.agent : chosenAgent(agents));
  const ensure = () => {
    if (coming()) return;
    const agent = startable();
    if (agent) void start(agent);
  };

  const session = phase.at === "live" ? phase.session : null;
  const editing = forking !== null && forking === session;
  const config = phase.at === "live" ? phase.config : NO_CONFIG;
  // Keyed on the session alone: an option set is the same chat's frames. Past `closed` only `moved` is heard (a phone's
  // `taji new` or `taji agent`).
  useEffect(() => {
    if (session === null) return;
    const from = session;
    const stop = new AbortController();
    followChat(from, setChat, stop.signal, (event, data) => {
      if (event === "moved") {
        const to = data as Started;
        stop.abort();
        keep(AGENT_KEY, to.agent);
        setHistory(false);
        setChat(EMPTY);
        setPhase((at) => followed(at, from, to));
      } else if (event === "config") setPhase((at) => (at.at === "live" && at.session === from ? { ...at, config: (data as { config: Config }).config } : at));
    });
    return () => stop.abort();
  }, [session]);

  // A closed window stops an idle agent; the kernel spares one whose turn runs. The Agent's own window docks instead, and the main process asks as the main window closes.
  useEffect(() => {
    if (!session || popped) return;
    const leave = () => verbOnLeave("agent/stop");
    addEventListener("pagehide", leave);
    return () => removeEventListener("pagehide", leave);
  }, [session, popped]);

  // Before paint, with the fold or the layout it stands on. As another desk is first shown, `chat` is still the last one's (`seen`).
  useLayoutEffect(() => {
    if (deskId && seen.current.deskId === deskId) publishDrawing(deskId, chat, layout?.answers ?? []);
  }, [deskId, chat, layout]);
  // A desk left, or its chat gone with this window's panel, is drawn on no more.
  useEffect(() => (deskId ? () => publishDrawing(deskId, EMPTY, []) : undefined), [deskId]);

  const open = session !== null && !chat.ended;
  // A question is drawn from its press, before any read or post, and its chips leave the composer with its words.
  const asks = useRef(0);
  const drawAsked = (message: AppendMessage | null, words: string, chips: Chip[], images: Picture[], how: { next?: boolean; from?: number } = {}): Asked => {
    const id = ++asks.current;
    const mentions = chips.map(({ uri, name }) => ({ uri, name }));
    setChat((at) => pend(at, id, words, mentions, images, how));
    return { id, message, words, chips, images, deskId };
  };
  // Its frame (`prompt`, or `queue`) replaces it, on a reopened stream too. Each chip's node is read now. Mid-turn, `now`
  // steers the turn and `next` waits for its end; the kernel queues a steer the agent refuses.
  const send = async (asked: Asked, when?: "now" | "next") => {
    const own = items.find((item) => item.type === "taji" && commandText(item.label) === asked.words);
    if (own) {
      setChat((at) => unpend(at, asked.id));
      chipsBack(asked);
      return runOwn(own.label as Own);
    }
    const { words, images } = asked;
    const mentions = await mentioned(asked.chips);
    const { status, body } = await verb("agent/prompt", { session, text: words, ...(mentions.length ? { mentions } : {}), ...(images.length ? { images } : {}), ...(when ? { when } : {}) });
    if (status !== 200) return refuse(asked, said(body, status), status);
    setChat((at) => taken(at, asked.id));
    if (still()) sayLine("Sent");
  };
  // A question with no chat open waits for the one its Send starts, then goes once; none can start (no agent installed),
  // it goes back to the composer, which keeps the draft. One waits at a time: another goes back the same way. A start
  // that fails hands the waiting one back too, its refusal shown where the surface shows a failed start, and so does
  // another desk's start: a question goes only into the chat of the desk it was asked on.
  const held = useRef<Asked | null>(null);
  const ask = (message: AppendMessage, when?: "now" | "next") => {
    const words = text(message);
    const images = picturesOf(message.attachments);
    const command = commandOf(words, items, picked.current);
    if (command) return void runCommand(command, message);
    onSend?.();
    if (open && ((!words && !images.length) || editing)) return;
    if (!open && (held.current || (!coming() && !startable()))) throw new MessageNotSentError();
    const asked = drawAsked(message, words, chips, images, { next: when === "next" });
    if (chips.length) setChips([]);
    if (open) return send(asked, when);
    held.current = asked;
    return void ensure();
  };
  /** The desk and chat shown now, which an answer may find moved on from the ones it was asked on, and whether the chat is starting. */
  const here = useRef({ deskId, session, starting: false });
  here.current = { deskId, session, starting: phase.at === "starting" };
  const still = () => here.current.deskId === deskId && here.current.session === session;
  /** `desk`, where it is not the one shown: what comes back to it waits there (`leaveBack`), never in the composer in view. */
  const elsewhere = (desk: string | null) => (desk === here.current.deskId ? null : desk);
  /** `line` in the composer's line of `desk`. */
  const sayAt = (desk: string | null, line: string) => {
    const away = elsewhere(desk);
    if (away !== null) return leaveBack(away, { line });
    sayLine(line);
    setCommandRefusal(line);
  };
  const attach = async ({ quote, files = [] }: Back) => {
    const composer = runtime.thread.composer;
    if (quote) composer.setQuote(quote);
    for (const file of files) await composer.addAttachment(file);
  };
  // A question back in the composer of the desk it was asked on, as it was typed, before what was typed since: its words, quote, images and chips.
  const putBack = async (desk: string | null, words: string, back: Back) => {
    const away = elsewhere(desk);
    if (away !== null) return leaveBack(away, { ...back, text: words });
    const composer = runtime.thread.composer;
    const now = composer.getState().text;
    composer.setText(now ? `${words}\n${now}` : words);
    // The chat a start opens has a composer of its own, which the draft gives the words alone.
    if (desk !== null && here.current.starting) return leaveBack(desk, back);
    await attach(back);
  };
  const chipsBack = ({ chips, deskId }: Asked) => {
    if (deskId === null || !chips.length) return;
    const since = draftOf(deskId).chips.filter((one) => !chips.some((was) => was.uri === one.uri));
    keepDraft(deskId, { chips: [...chips, ...since].slice(0, MENTIONS_MAX) });
  };
  const unsent = (desk: string | null, message: AppendMessage) =>
    putBack(desk, message.content.map((part) => (part.type === "text" ? part.text : "")).join(""), {
      quote: (message.metadata?.custom as { quote?: QuoteInfo } | undefined)?.quote,
      files: (message.attachments ?? []).flatMap((one) => (one.file ? [one.file] : [])),
    });
  const giveBack = async (asked: Asked) => {
    setChat((at) => unpend(at, asked.id));
    if (!asked.message) return;
    chipsBack(asked);
    await unsent(asked.deskId, asked.message);
  };
  // The kernel's words in the composer's line. A post left unanswered (`status` 0) whose question was framed was heard: it
  // is in the chat, not handed back. A chat no longer shown cannot tell, so its question comes back.
  const refuse = async (asked: Asked, line: string, status: number) => {
    sayAt(asked.deskId, line);
    if (status !== 0 || !still() || pends(now.current, asked.id)) await giveBack(asked);
  };
  // Stop empties the kernel's queue and hands its messages back, as Claude Code's CLI does: their words and images
  // return to the composer, before what was typed since.
  const stop = async () => {
    setStopping(true);
    const { status, body } = await verb("agent/cancel", { session });
    if (status !== 200) {
      if (still()) setStopping(false);
      return sayAt(deskId, said(body, status));
    }
    const queued = (body as { queued?: Queued[] } | null)?.queued ?? [];
    if (queued.length) await putBack(deskId, queued.map((one) => one.text).join("\n"), { files: queued.flatMap((one) => (one.images ?? []).map(toFile)) });
  };
  // A past question asked again: the kernel forks the chat before it (the first question is a new chat), and the panel
  // follows the new session, the old one left in the history.
  // The question keeps its mentions, read anew. A fork whose first turn was refused is still the desk's chat: the panel
  // lands on it, where the refusal is framed. Another chat shown since stands: the desk opens on its fork when next shown.
  const edit = async (message: AppendMessage) => {
    const at = questionAt(thread, message.sourceId ?? "");
    const words = text(message);
    if (at < 0 || !words || phase.at !== "live" || chat.busy || editing) return;
    const kept = chipsOf((thread.find((one) => one.id === message.sourceId)?.metadata?.custom as { mentions?: Mention[] } | undefined)?.mentions);
    const from = chat.items.flatMap((item, n) => (item.kind === "user" ? [n] : []))[at];
    setForking(session);
    const asked = drawAsked(message, words, kept, [], { from });
    try {
      const mentions = await mentioned(kept);
      const { status, body } = await verb("agent/edit", { session, at, text: words, ...(mentions.length ? { mentions } : {}) });
      const forked = (body as { session?: string } | null)?.session;
      if (!forked) return await refuse(asked, said(body, status), status);
      if (!still()) return;
      setChat((now) => ({ ...EMPTY, pending: taken(now, asked.id).pending }));
      setPhase((now) => (now.at === "live" && now.session === session ? { ...now, session: forked } : now));
    } finally {
      setForking((at) => (at === session ? null : at));
    }
  };
  // Any other failure throws: the kit shows it under the card and frees its buttons.
  const answer = async (request: string, pick: { option: string } | { action: string; content?: object }) => {
    const { status, body } = await verb("agent/answer", { session, request, ...pick });
    if (status === 404) setChat((at) => retired(at, request, "This request is no longer waiting: the agent moved on or the chat ended."));
    else if (status === 410) setChat((at) => retired(at, request, "The agent has quit."));
    // 409: its order's session ended first, which its `answered` frame says in the chat.
    else if (status !== 200 && status !== 409) throw new Error(said(body, status));
  };
  // The agent has no regenerate: Retry asks the last question again, its mentions read anew.
  const again = async () => {
    const last = chat.items.findLast((item) => item.kind === "user");
    if (last?.kind === "user" && open && !editing) await send(drawAsked(null, last.text, chipsOf(last.mentions), (last.images ?? []).flatMap(fromDataUrl)));
  };
  const plugins = useNode<PluginRow[]>("plugins").data;
  const commands = useItems("composer.command@1");
  const items = useMemo(() => slashItems(chat.commands ?? [], config, pluginWords(plugins, commands)), [chat.commands, config, plugins, commands]);
  // The plugin row the user picked for a word two plugins share, which Send then runs.
  const picked = useRef<string | null>(null);
  // Each set in order, skipping a value already in effect: the control moves at once and settles on the options the
  // kernel answers; a confirmed pick is kept for this agent's next start. A refusal stops the rest.
  const setOptions = async (sets: Sets) => {
    if (phase.at !== "live") return;
    const { agent, session } = phase;
    const here = (change: (config: Config) => Config) => setPhase((at) => (at.at === "live" && at.session === session ? { ...at, config: change(at.config) } : at));
    for (const [id, value] of sets) {
      const option = config.find((one) => one.id === id);
      if (!option || option.currentValue === value) continue;
      here((now) => now.map((one) => (one.id === id ? { ...one, currentValue: value } : one)));
      const { status, body } = await verb("agent/config", { session, id, value });
      if (status === 200) {
        keepPick(agent, option, value);
        here(() => (body as { config: Config }).config);
        continue;
      }
      here((now) => now.map((one) => (one.id === id ? { ...one, currentValue: option.currentValue } : one)));
      // A note, not `error`: a set refused mid-turn leaves the turn running.
      return setChat((at) => ({ ...at, items: [...at.items, { kind: "note", text: said(body, status), error: true }] }));
    }
  };

  // A plan sent back: the user says what to change next, in the composer.
  const planAnswer = async (request: string, option: Option) => {
    await answer(request, { option: option.optionId });
    if (option.kind.startsWith("reject")) drawnComposer("field")?.focus();
  };

  const taskStop = async (task: string) => {
    const { status, body } = await verb("agent/cancel", { session, task });
    if (status !== 200) setChat((at) => ({ ...at, items: [...at.items, { kind: "note", text: said(body, status), error: true }] }));
  };

  const unqueue = async (id: string) => {
    const { status, body } = await verb("agent/unqueue", { session, id });
    if (status !== 200 && status !== 404) setChat((at) => ({ ...at, items: [...at.items, { kind: "note", text: said(body, status), error: true }] }));
  };

  const adapter = phase.at === "pick" ? null : phase.agent;
  const now = useRef(chat);
  now.current = chat;
  // Off screen the kit's thread stays as it last was: a frame then renders none of it.
  const shown = useRef(NO_THREAD);
  shown.current = useMemo(() => (drawn ? messages(chat, adapter) : shown.current), [drawn, chat, adapter]);
  const thread = shown.current;
  const [refused, setRefused] = useState<string | null>(null);
  // The phone sends nothing while its link is down: the composer keeps the words until the device answers.
  const phone = useCompact() !== null;
  const unlinked = useLink().state !== "on" && phone;
  const [saidLine, sayLine] = useSaid();
  const [commandRefusal, setCommandRefusal] = useState<string | null>(null);
  const clearRefusal = useCallback(() => setCommandRefusal(null), []);
  const threads = useActs({
    onSwitchToNewThread: () => void (phase.at !== "pick" && start(phase.agent, { fresh: true })),
    onSwitchToThread: (id: string) => {
      const one = chats.find((row) => row.session === id);
      if (id === session) setHistory(false);
      else if (one) void start(one.agent, { reopen: id });
    },
  });
  const adapters = useMemo(
    () => ({
      attachments: pictures,
      threadList: { threadId: session ?? undefined, threads: chats.map((one) => ({ status: "regular" as const, id: one.session, title: one.title ?? "Untitled chat" })), ...threads },
    }),
    [session, chats, threads],
  );
  const runtime = useExternalStoreRuntime({
    messages: thread,
    convertMessage,
    isRunning: chat.busy,
    // Open to a question with no chat open: Send starts one (`ask`).
    isDisabled: editing,
    isSendDisabled: refused !== null || unlinked,
    onNew: async (message) => void (await ask(message)),
    onEdit: edit,
    onCancel: stop,
    onReload: again,
    onRespondToToolApproval: ({ approvalId, optionId, approved, answers }) => {
      const ask = chat.items.find((item): item is Tool => item.kind === "tool" && item.ask?.request === approvalId)?.ask;
      if (ask?.form) return answer(approvalId, answers ? { action: "accept", content: contentOf(ask.form, answers) } : { action: "decline" });
      const option = optionId ?? ask?.options.find((one) => one.kind === (approved ? "allow_once" : "reject_once"))?.optionId;
      return option ? answer(approvalId, { option }) : Promise.reject(new Error("This card has no such answer."));
    },
    // The kernel holds the queue; the kit's lanes only route Send (steer) and Tab (enqueue) to it.
    queue: {
      items: [],
      steerItems: [],
      steer: (message) => void ask(message, "now"),
      // Enter with no turn running enqueues too: a plain question. A question handed back throws here, which the kit
      // takes as unsent and returns to the draft.
      enqueue: (message) => void ask(message, chat.busy ? "next" : undefined),
      move: () => {},
      edit: () => {},
      remove: (id) => void unqueue(id),
    },
    adapters,
  });
  useDraftText(deskId, session, runtime.thread.composer);
  // After the runtime's own effects: a new session is a new thread whose composer starts empty, so a question handed back
  // lands in that one.
  useEffect(() => {
    const waiting = held.current;
    if (!waiting || (!open && phase.at !== "failed")) return;
    held.current = null;
    if (open && waiting.deskId === deskId) void send(waiting);
    else void giveBack(waiting);
  }, [open, phase.at]);
  // What came back to this desk while another was shown, or its chat was starting: into the composer its start ended in.
  // biome-ignore lint/correctness/useExhaustiveDependencies: never keyed on the desk, since the commit that shows another still holds the composer of the one left
  useEffect(() => {
    if (deskId === null || (phase.at !== "live" && phase.at !== "failed")) return;
    const back = takeBack(deskId);
    if (!back) return;
    if (back.line) sayAt(deskId, back.line);
    void attach(back);
  }, [session, phase.at]);
  const noImages = phase.at === "live" && !phase.images ? `${name(phase.agent)} takes no images` : null;
  // The composer notifies on every adapter set, each render: setting an unchanged refusal still schedules a render while
  // another update waits (a segmented pick's transition), whose adapter set notifies again, without end.
  const shownRefusal = useRef<string | null>(null);
  useEffect(() => {
    const composer = runtime.thread.composer;
    const check = () => {
      const next = refusal(composer.getState().attachments, noImages);
      if (next !== shownRefusal.current) setRefused((shownRefusal.current = next));
    };
    check();
    return composer.subscribe(check);
  }, [runtime, noImages]);

  // Taji's own commands, done here without a turn; the composer is cleared of the command.
  const runOwn = (name: Own) => {
    runtime.thread.composer.setText("");
    if (name === "clear") return void (phase.at !== "pick" && start(phase.agent, { fresh: true }));
    if (name === "model") return void requestAnimationFrame(() => drawnComposer("model")?.click());
    const sets = ownSets(name, config);
    if (sets) void setOptions(sets);
  };

  // A Window or Plugins command, run here with no agent and no transcript line. A sent line is already out of the composer:
  // a refusal puts it back as it was and says the words in the composer's line; a pick leaves the text and clears it once done.
  const runCommand = async (command: Run, sent?: AppendMessage) => {
    picked.current = null;
    const refused = await perform(command, { deskId, chart, layout, show: () => onSend?.() }).catch((error: unknown) => (error instanceof Error ? error.message : String(error)));
    if (refused !== null) {
      sayAt(deskId, refused);
      return void (sent && (await unsent(deskId, sent)));
    }
    sayLine(null);
    setCommandRefusal(null);
    if (!sent) runtime.thread.composer.setText("");
  };
  const mention = (chip: Chip) => {
    const replaces = chips.some((one) => one.uri === chip.uri);
    if (!replaces && chips.length >= MENTIONS_MAX) {
      const line = `A question carries at most ${MENTIONS_MAX} mentions`;
      sayLine(line);
      return setCommandRefusal(line);
    }
    setChips((was) => (was.some((one) => one.uri === chip.uri) ? was.map((one) => (one.uri === chip.uri ? chip : one)) : [...was, chip]));
  };
  const choose = (row: TriggerItem) => {
    const meta = row.metadata as { arg?: boolean; command?: "open" | "split"; kind?: string; item?: string };
    if (row.type === "taji") return runOwn(row.label as Own);
    if (row.type === "pane") return void runCommand({ word: meta.command!, arg: meta.kind! });
    if (row.type === "plugin") picked.current = row.id;
    if (meta.arg || (row.type !== "window" && row.type !== "plugin")) return;
    void runCommand(row.type === "plugin" ? { plugin: meta.item!, arg: "" } : { word: row.label, arg: "" });
  };

  // A row's Rename and Delete: the list is read again once the kernel has them; deleting this chat starts a new one.
  const agent = phase.at === "pick" ? null : phase.agent;
  const who = agent ? name(agent) : "the agent";
  const starting = useRef(start);
  starting.current = start;
  const rowActions = useMemo(() => {
    const desk = deskId ?? "";
    const done = async (path: string, body: object) => {
      const { status, body: reply } = await verb(path, body);
      if (status !== 200) throw new Error(said(reply, status));
      if (chatsPath) await invalidate(chatsPath);
    };
    return {
      agent: who,
      rename: (id: string, title: string) => done("agent/rename", { desk, session: id, title }),
      remove: async (id: string) => {
        await done("agent/delete", { desk, session: id });
        if (id === session && agent) void starting.current(agent, { fresh: true });
      },
    };
  }, [deskId, agent, who, chatsPath, session]);

  // Only the agent's own titling says the list moved (`changed agent/chats/<desk>`, `agent.rs` `titled`): it is read
  // again each time the history opens.
  const showHistory = () => {
    if (!history && chatsPath) void invalidate(chatsPath);
    setHistory(!history);
  };

  const empty = chat.items.length === 0 && !chat.pending?.length;
  const selected = empty && deskId && layout ? pointedChart(deskId, chips, layout) : null;
  const selectedView = useNode<ChartView & { instrument?: WireSpec | null }>(selected === null ? null : `desk/${deskId}/chart/${selected}/view`).data ?? null;
  const offered = useMemo(
    () => (empty && playbooks ? offers(playbooks, item, deskId && layout ? signalOf(deskId, layout, chips, item, selectedView) : null) : []),
    [empty, playbooks, item, deskId, layout, chips, selectedView],
  );
  // `playbooks/run` answers 2 s in with the run as it stands; the kernel frames each study and table as it reads a symbol,
  // and the layout as the answer opens, so the run is read again on those.
  const [running, setRunning] = useState<string | null>(null);
  const runPath = running && deskId ? `desk/${deskId}/playbooks/runs/${running}` : null;
  const run = useNode<PlaybookRun>(runPath).data;
  useEffect(() => {
    if (!runPath) return;
    const moves = new RegExp(`^desk/${deskId}/(studies/|tables/|layout$)`);
    return onFrame((event, frame) => void (event === "changed" && frame.path && moves.test(frame.path) && invalidate(runPath)));
  }, [deskId, runPath]);
  const reading = run ? readingLine(run) : null;
  useEffect(() => {
    if (!run) return;
    // A run whose steps ended but whose view the desk refused opens nothing: its `no view:` gap says why.
    const stopped = run.reason ?? (run.view === null && run.text !== null ? (run.gaps.find((gap) => gap.why.startsWith("no view:"))?.why ?? null) : null);
    if (stopped !== null) {
      sayLine(stopped);
      setCommandRefusal(stopped);
    } else sayLine(reading);
    if (!reading) setRunning(null);
  }, [run, reading, sayLine]);
  const runOffer = async (offer: Offer) => {
    setRunning(null);
    const { status, body } = await verb(`desk/${deskId}/playbooks/${offer.id}/run`, { params: offer.params });
    const refused = refusedLine({ status, body });
    if (refused) {
      sayLine(refused);
      setCommandRefusal(refused);
      return false;
    }
    setRunning((body as PlaybookRun).id);
    return true;
  };

  const { busy, ended, usage, commands: agentCommands, queue, pending } = chat;
  const facts = useMemo((): ChatFacts => {
    // One `next` press is in the queue before the kernel answers it, with no id to remove it by yet.
    const coming = (pending ?? []).flatMap(({ id, item, next }): Queued[] => (next ? [{ id: `pending-${id}`, text: item.text, pending: true }] : []));
    return { busy, ended, usage, commands: agentCommands, queue: coming.length ? [...(queue ?? []), ...coming] : queue, empty };
  }, [busy, ended, usage, agentCommands, queue, pending, empty]);
  const acts = useActs({ ensure, start, stop, mention, showHistory, runOwn, choose, setOptions, planAnswer, taskStop, unqueue, runOffer });
  const agentsError = agentsRead.error ?? null;
  const state = useMemo(
    (): ChatState => ({
      deskId,
      symbol,
      agents,
      agentsError,
      name,
      phase,
      setPhase,
      chat: facts,
      stopping,
      setDrawn,
      session,
      config,
      said: saidLine,
      chips,
      setChips,
      editing,
      refused,
      noImages,
      history,
      rowActions,
      items,
      layout,
      refusal: commandRefusal,
      clearRefusal,
      runtime,
      offers: offered,
      reading,
      ...acts,
    }),
    [deskId, symbol, agents, agentsError, name, phase, facts, stopping, session, config, saidLine, chips, setChips, editing, refused, noImages, history, rowActions, items, layout, commandRefusal, clearRefusal, runtime, offered, reading, acts],
  );
  const drawing = useMemo(
    () => (
      <AssistantRuntimeProvider runtime={runtime}>
        <ComposerLayer chat={state} agentPage={agentPage}>
          {children}
          {deskId && !agentPage && <DrawingSaid deskId={deskId} />}
        </ComposerLayer>
      </AssistantRuntimeProvider>
    ),
    [runtime, state, agentPage, deskId, children],
  );

  return (
    <ChatContext.Provider value={state}>
      <TranscriptContext.Provider value={chat}>{drawing}</TranscriptContext.Provider>
    </ChatContext.Provider>
  );
}

export default Chat;
