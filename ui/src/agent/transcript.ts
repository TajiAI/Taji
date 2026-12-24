// The conversation's transcript, folded off the kernel's `/ws/agent` frames: ACP's own `session/update` kinds as
// the agent sent them (`engine/crates/taji/src/agent.rs`, a reopened chat's history among them), the user's questions,
// the kernel's permission cards, each folded into the tool call it asks for, each subagent (its session's messages the
// kernel frames on the chat) into its turn's list, and each turn's end. `messages` hands it to
// assistant-ui's external store as its messages.
import type { ThreadMessageLike, ToolApprovalAnswer, ToolApprovalQuestion } from "@assistant-ui/react";
import { price, qty, sentence } from "@taji/kit/book/rows";
import type { Config } from "./Options";
import { workOf, type Work } from "./work";
import type { components } from "@taji/wire";

export type Option = { optionId: string; name: string; kind: "allow_once" | "allow_always" | "reject_once" | "reject_always" };
/**
 * What the kernel reads off the input of a tool that reaches a venue or destroys: `account` (null when Taji picks it)
 * for a tool that takes one, `stage` for one that takes `live` and for an `order` route on an account with no `order`,
 * `on`, its other required inputs, and `order`, what an `order` call's verb sends, as the kernel resolves it
 * (`order_of`, `agent.rs`).
 */
export type Acts = {
  account?: string | null;
  stage?: "Paper" | "Live";
  on: [string, string][];
  order?: CardOrder;
  /** What the act puts at stake, in the kernel's words. */
  stakes?: components["schemas"]["Stakes"];
  /** Where Taji asks again before the act goes out; `null` where this prompt is the only gate. */
  waits?: string | null;
};
/** `said` is the kernel's words where it cannot name the order in full; `account` the row it goes to (when `routed`,
 *  where the door routes it now: it routes again at send), `live` whether that row trades real money, each null where
 *  the kernel cannot say; `filled`, the entry filled and `legs` are its exits; `session` off regular alone;
 *  `constraints` every condition the order sets; `replaces`, the working order a replacing draft withdraws or moves;
 *  `withdraws`, a close's or a reverse's count of working orders on the symbol it withdraws first, a cancel-all's on
 *  every symbol (null unread); `item`, what an arm or an adopt acts on. */
export type CardOrder = {
  act: "place" | "replace" | "cancel" | "close" | "reverse" | "exercise" | "do_not_exercise" | "cancel_all" | "arm" | "adopt";
  account: string | null;
  live: boolean | null;
  routed: boolean;
  legs: CardLeg[];
  net: { word: "debit" | "credit" | "even"; price: string } | null;
  exits: { qty: string; take: string | null; stop: string; limit: string | null }[];
  filled: boolean;
  tif: string | null;
  session: "extended" | "24h" | "pre" | "post" | null;
  constraints: string[];
  chase: { every_secs: number; step: string; cap: string; then: "hold" | "cancel" | "cross" } | null;
  to: { price: string; leg: "take" | "stop" | null; tranche: number | null } | null;
  replaces: CardLeg[];
  withdraws: number | null;
  item: string | null;
  said: string | null;
};
/** A spread leg has no `type`: the net prices it. `offset` is a trailing stop limit's limit offset. */
export type CardLeg = {
  side: "buy" | "sell";
  qty: string;
  symbol: string;
  effect: "Open" | "Close" | null;
  type: string | null;
  limit: string | null;
  stop: string | null;
  trail: { Amount: string } | { Percent: string } | { Ticks: string } | null;
  offset: string | null;
  notional: string | null;
};
export type ToolStatus = "pending" | "in_progress" | "completed" | "failed";
/** An ACP form's property (`elicitation/create`'s `requestedSchema`): a select's options are `oneOf`, a multi select's `items.anyOf`. */
type Choice = { const: string; title?: string; description?: string };
type Property = { type?: string; title?: string; description?: string; oneOf?: Choice[]; items?: { anyOf?: Choice[]; oneOf?: Choice[] } };
/** What the agent asks the user: the request's `message`, its form's properties, and the ones it requires, in question order. */
export type Form = { message: string; properties: Record<string, Property>; required?: string[] };
/**
 * A permission the tool waits on, or a question (`form`, no `options`): the kernel's card, `picked` its answer (a
 * card's option id, a question's `accept` or `decline`), `cancelled` when none came. `plan` marks a plan card (ACP's
 * `switch_mode`): its question and the plan's text, null where the agent's last message already said it.
 */
export type Ask = { request: string; input: unknown; acts: Acts | null; options: Option[]; picked: string | null; form?: Form; plan?: Plan };
export type Plan = { question: string; text: string | null };
/** ACP's `ToolCallContent`: a content block, a file's diff (`oldText` null for a new file), or a terminal Taji never
 * creates. */
type ToolContent =
  | { type: "content"; content: { type: string; text?: string } }
  | { type: "diff"; path: string; oldText?: string | null; newText: string }
  | { type: "terminal"; terminalId: string };
/**
 * A tool call as the agent last reported it: `toolKind` ACP's kind, `content`, `rawInput`, `rawOutput` and `locations` as sent;
 * `output` a command's text as Codex streams it (`_meta.terminal_output_delta`), `exit` its `terminal_exit` code.
 */
export type Tool = {
  kind: "tool";
  id: string;
  title: string;
  status: ToolStatus;
  ask?: Ask;
  toolKind?: string;
  content?: ToolContent[];
  rawInput?: unknown;
  rawOutput?: unknown;
  locations?: { path: string; line?: number | null }[];
  output?: string;
  exit?: number | null;
};

/** ACP's `PlanEntry`: Claude Code's to-do list (claude-agent-acp plans.js:26-28), Codex's `update_plan`. */
export type PlanEntry = { content: string; status: "pending" | "in_progress" | "completed"; priority: "high" | "medium" | "low" };

/** `waiting` is ACP's `requires_action` (its card waits); an end no stop reason explains (`idle` bare, `unknown`,
 * `disconnected`) reads as done, which claims no failure. */
export type SubagentState = "running" | "waiting" | "done" | "failed" | "cancelled";
const stateOf = ({ state, stopReason }: { state: string; stopReason?: string }): SubagentState =>
  state === "running" ? "running" : state === "requires_action" ? "waiting" : stopReason === "error" ? "failed" : stopReason === "cancelled" ? "cancelled" : "done";

/**
 * A subagent as its agent reports it (ACP's `subagent_update`, merged): `title` Claude's name or short description of it,
 * or Codex's name, `role` its type as `description` says it, `task` what it was sent, `result` what it sent back
 * (Claude's `session_message`, its own message chunks), `started`/`ended` the kernel's `at` stamps, `cancel` whether it may be
 * stopped now.
 */
export type Subagent = {
  id: string;
  title?: string;
  role?: string;
  task?: string;
  state: SubagentState;
  result: string;
  started?: number;
  ended?: number;
  cancel: boolean;
};

/** One of the desk's things put into a question as context: `uri` `taji://<tree path>`, `name` its chip. */
export type Mention = { uri: string; name: string };

/** `steer` marks a question sent while a turn ran, into that turn; `images` are data URLs; `pending` one the stream has not framed yet; `request` the id under which the kernel holds what its turn changed (`Changed.tsx`). */
export type Question = { kind: "user"; text: string; mentions?: Mention[]; images?: string[]; steer?: true; pending?: true; request?: string };
export type Item =
  | Question
  /** `id` the agent's message it is part of: Codex says a turn's commentary and its answer as two. */
  | { kind: "message"; text: string; id?: string }
  | { kind: "thought"; text: string }
  | { kind: "image"; src: string }
  /** The turn's plan, as the agent last sent it whole. */
  | { kind: "plan"; entries: PlanEntry[] }
  /** The subagents spawned in a turn, from where the first was. */
  | { kind: "subagents"; agents: Subagent[] }
  | Tool
  /** `severity` marks an agent's notice (`text` its title) or a turn cut short (`stop`), drawn as a notice. */
  | { kind: "note"; text: string; error?: true; severity?: string; description?: string; stop?: Stop };

/** The stop reasons that end a turn short of its answer, as the kit's incomplete reasons and in the user's words. */
type Stop = "refusal" | "max_tokens" | "max_turn_requests";
const STOPS: Record<Stop, ["content-filter" | "length" | "other", string]> = {
  refusal: ["content-filter", "The agent declined to answer. This question and its answer are left out of what it remembers."],
  max_tokens: ["length", "The answer was cut off: it reached the agent's output limit."],
  max_turn_requests: ["other", "The agent stopped: it reached its limit of steps for one question."],
};

/** ACP's `usage_update`: the context window's tokens used of its size, and the session's cost so far. */
export type Usage = { used: number; size: number; cost?: { amount: number; currency: string } | null };

/** An agent's slash command (ACP's `AvailableCommand`), run by sending `/name` and its input as the question. */
export type Command = { name: string; description: string; input?: { hint: string } | null };
/** An image as the wire carries it. */
export type Picture = { mimeType: string; data: string };
/** A question waiting for the running turn's end (the kernel's `queue` frame); `pending` one the kernel has not queued yet. */
export type Queued = { id: string; text: string; mentions?: Mention[]; images?: Picture[]; pending?: true };
/** A question sent into the running turn, as a part of that turn's answer: its images as data URLs. */
export type Steer = { text: string; mentions: Mention[]; images: string[]; pending?: true };
/** A question sent and not on the stream yet, drawn where the kernel will frame it: `next` for the queue, else as `item`; `from`
 *  an edited one's, the item it asks again, drawn over with all that followed. The kernel frames it with no id, so the
 *  first frame of its words is its own; `taken` once its post answered 200. */
export type Pending = { id: number; item: Question; next?: true; from?: number; taken?: true };

/** `ended` once the session is gone: the composer takes no more. `usage` only once the agent reports one, `commands` its
 * last `available_commands_update`, `queue` the kernel's last `queue` frame. */
export type Transcript = { items: Item[]; busy: boolean; ended?: true; usage?: Usage; commands?: Command[]; queue?: Queued[]; pending?: Pending[] };

/** Tokens as people read them: 355k, 1M. */
export function tokens(n: number): string {
  if (n >= 1e6) return `${+(n / 1e6).toFixed(1)}M`;
  if (n >= 1e3) return `${Math.round(n / 1e3)}k`;
  return String(n);
}

export const EMPTY: Transcript = { items: [], busy: false };

/** `edit` why the adapter cannot edit a question (it cannot fork, or is not the version Taji pins), else null; `images` whether it takes images. */
export type Phase =
  | { at: "pick" }
  | { at: "starting"; agent: string }
  | { at: "failed"; agent: string; why: string; code: string | null }
  | { at: "live"; agent: string; session: string; edit: string | null; images: boolean; config: Config };

/** `agent/start`'s 200 body, which a `moved` frame carries too. */
export type Started = { session: string; agent: string; edit?: string | null; images?: boolean; config?: Config };

export const live = (started: Started): Phase => ({ at: "live", agent: started.agent, session: started.session, edit: started.edit ?? null, images: started.images !== false, config: started.config ?? [] });

/** A `moved` frame on chat `from` lands the panel on the desk's new chat only while it shows `from`. */
export const follow = (at: Phase, from: string, to: Started): Phase => (at.at === "live" && at.session === from ? live(to) : at);

type Update = {
  sessionUpdate: string;
  messageId?: string;
  content?: { type: string; text?: string; data?: string; mimeType?: string; uri?: string | null } | ToolContent[];
  toolCallId?: string;
  title?: string;
  status?: ToolStatus;
  kind?: string;
  rawInput?: unknown;
  rawOutput?: unknown;
  locations?: Tool["locations"];
  used?: number;
  size?: number;
  cost?: Usage["cost"];
  severity?: string;
  description?: string | null;
  entries?: PlanEntry[];
  availableCommands?: Command[];
  /** A `subagent_update`'s subagent session, and its state and capabilities when they move. */
  sessionId?: string;
  state?: { state: string; stopReason?: string };
  capabilities?: { cancel?: object | null };
  /** A `session_message` between a subagent and its parent: its task one way, its result the other. */
  senderSessionId?: string;
  recipientSessionId?: string;
  _meta?: {
    claudeCode?: { toolName?: string };
    "x.ai/tool"?: { name?: string };
    terminal_output_delta?: { data: string };
    terminal_exit?: { exit_code: number | null };
  };
};

/** A tool call's fields an update carries, over what the row held: each replaces, Codex's output chunks append. */
function merged(was: Tool, update: Update): Tool {
  const delta = update._meta?.terminal_output_delta?.data;
  const exit = update._meta?.terminal_exit;
  return {
    ...was,
    ...(update.kind !== undefined && { toolKind: update.kind }),
    ...(Array.isArray(update.content) && { content: update.content }),
    ...(update.rawInput !== undefined && { rawInput: update.rawInput }),
    ...(update.rawOutput !== undefined && { rawOutput: update.rawOutput }),
    ...(update.locations !== undefined && { locations: update.locations }),
    ...(delta !== undefined && { output: (was.output ?? "") + delta }),
    ...(exit !== undefined && { exit: exit.exit_code }),
  };
}

/** One file's change as the kit's diff draws it. */
export type DiffLine = { kind: "context" | "added" | "removed"; text: string };
export type FileDiff = { path: string; lines: DiffLine[] };
/** What a tool returned: its text, a command's output and exit code, or the files it changed. `command` is the call's
 * `rawInput.command` when it is a string. */
export type Output = { text?: string; console?: string; exit?: number | null; command?: string };
/** What a call acts on, drawn from the moment it is named, its card's wait included: what a venue or destructive tool acts
 *  on, the files it changes, the Taji verb it posted, its work in words, and a running command's output so far (its end). */
export type Artifact = { acts?: Acts; diffs?: FileDiff[]; posted?: Posted; work?: Work; running?: Output };
/** How much of a running command's output is drawn: past its last lines, a long one is not split again each frame. */
const TAIL = 4096;
/** A Taji verb a tool call posted: `route` past `verb/`, `body` `{}` when it sent none, `panes` its answer's `pane_ids`
 *  where the result carries them. */
export type Posted = { route: string; body: Record<string, unknown>; panes?: number[] };

const record = (value: unknown): Record<string, unknown> | null => (value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : null);

/** The tool's own input, in adapter `agent`'s shape alone as `input_of` in `agent.rs` reads it: Cursor's `args`, Codex's
 *  `arguments`, Grok's `tool_input`, else `rawInput` (Claude Code's is the model's own arguments, whatever their shape). */
function inputOf(raw: unknown, agent: string | null): Record<string, unknown> | null {
  const input = record(raw);
  if (agent === "cursor" && typeof input?.providerIdentifier === "string") return record(input.args);
  if (agent === "codex" && typeof input?.server === "string" && "arguments" in input) return record(input.arguments);
  if (agent === "grok" && typeof input?.tool_name === "string") return record(input.tool_input);
  return input;
}

/** The answer's `pane_ids` off the result's first line, the answer's JSON as `taji-mcp`'s `act` returns it. */
function paneIdsOf(text: string | undefined): number[] | undefined {
  let answer: unknown;
  try {
    answer = JSON.parse(text?.split("\n")[0] ?? "");
  } catch {
    return undefined;
  }
  const ids = record(answer)?.pane_ids;
  return Array.isArray(ids) && ids.every((id) => typeof id === "number") ? ids : undefined;
}

/** The Taji verb a tool call of adapter `agent` posted, off its input's `route` and `body`; null for any other call. */
export function postedOf(tool: Tool, agent: string | null): Posted | null {
  const input = inputOf(tool.rawInput, agent);
  const route = typeof input?.route === "string" ? input.route.replace(/^\//, "") : "";
  if (!route.startsWith("verb/")) return null;
  const panes = paneIdsOf(output(tool).text);
  return { route: route.slice("verb/".length), body: record(input!.body) ?? {}, ...(panes && { panes }) };
}

/** A view being opened on a desk: its call, its title once written, its props as far as they are, and once the call has
 *  completed its answer's `pane_ids`. */
export type Drawing = { call: string; title: string | null; props: Record<string, unknown>; panes?: number[] };

/** What followed the last question, a running turn's or the last one's. */
const turnOf = (at: Transcript) => at.items.slice(at.items.findLastIndex((item) => item.kind === "user" && !item.steer) + 1);

/** Whether `call` is one of the turn's. */
export const inTurn = (at: Transcript, call: string): boolean => turnOf(at).some((item) => item.kind === "tool" && item.id === call);

/** Desk `desk`'s drawing: the turn's first call opening a provisional view on it whose answer is not in the layout
 *  yet (`answered`). A completed one is it only while it was already (`held`). The
 *  input is read bare, as the kernel frames a call being written; an agent that wraps it sends it whole and draws nothing. */
export function drawingOf(at: Transcript, desk: string, held: string | null, answered: (call: string) => boolean): Drawing | null {
  for (const item of turnOf(at)) {
    if (item.kind !== "tool" || item.status === "failed" || (item.status === "completed" && item.id !== held)) continue;
    const input = record(item.rawInput);
    const body = record(input?.body);
    const props = record(body?.props);
    if (!props || body!.kind !== "taji.view" || body!.provisional !== true || typeof input!.route !== "string" || input!.route.replace(/^\//, "") !== `verb/desk/${desk}/layout/add_pane` || answered(item.id)) continue;
    const drawing = { call: item.id, title: typeof props.title === "string" ? props.title : null, props };
    if (item.status !== "completed") return drawing;
    const panes = paneIdsOf(output(item).text);
    if (panes) return { ...drawing, panes };
  }
  return null;
}

/** The panes of desk `desk` a tool call of adapter `agent` names, whatever the tool: its route's `chart/<pane>`, its
 *  body's integer `pane_id` or `pane` (`set_props`, `keep`), and a `verb/` call's answered `pane_ids`, in that order, once each; [] for a route outside
 *  `read/desk/<desk>/` and `verb/desk/<desk>/`. A `chart` route naming no pane names `chart`, the desk's one chart where non-null. */
export function panesNamed(tool: Tool, agent: string | null, desk: string, chart: number | null = null): number[] {
  const input = inputOf(tool.rawInput, agent);
  const route = typeof input?.route === "string" ? input.route.replace(/^\//, "") : "";
  if (!route.startsWith(`read/desk/${desk}/`) && !route.startsWith(`verb/desk/${desk}/`)) return [];
  const named = route.match(/\/chart\/(\d+)(?:\/|$)/);
  const body = record(input!.body);
  const id = body?.pane_id ?? body?.pane;
  const sole = chart !== null && !named && !Number.isInteger(id) && /\/chart(?:\/|$)/.test(route);
  const panes = [
    ...(named ? [Number(named[1])] : []),
    ...(sole ? [chart] : []),
    ...(Number.isInteger(id) ? [id as number] : []),
    ...((route.startsWith("verb/") && paneIdsOf(output(tool).text)) || []),
  ];
  return [...new Set(panes)];
}

const ACT = {
  place: "Place",
  replace: "Replace",
  cancel: "Cancel",
  close: "Close",
  reverse: "Reverse",
  exercise: "Exercise",
  do_not_exercise: "Do not exercise",
  cancel_all: "Cancel all",
  arm: "Arm",
  adopt: "Adopt",
} as const;
const SESSION = { extended: "Extended hours", "24h": "24 hours", pre: "Pre-market", post: "After hours" } as const;
const THEN = { hold: "rests there", cancel: "cancels", cross: "crosses to the natural" } as const;

/** A leg's type and prices: `Limit @ 410.00`, `Stop @ 186.00`, a stop limit's both, a trail and its limit offset. */
function pricedWords(leg: CardLeg): string | null {
  if (leg.type === null) return null;
  const type = sentence(leg.type);
  if (leg.limit !== null && leg.stop !== null) return `${type} · stop ${price(leg.stop)} · limit ${price(leg.limit)}`;
  const at = leg.limit ?? leg.stop;
  const trail = leg.trail && ("Amount" in leg.trail ? `trail ${price(leg.trail.Amount)}` : "Percent" in leg.trail ? `trail ${leg.trail.Percent}%` : `trail ${leg.trail.Ticks} ticks`);
  const offset = leg.offset !== null && `limit offset ${price(leg.offset)}`;
  return [at === null ? type : `${type} @ ${price(at)}`, trail, offset].filter(Boolean).join(" · ");
}

/** An order card's words: the act and, for one leg, the order in one line with its session; a close the whole net at
 *  send, which the card reads as of its making; a spread's net with a line
 *  per leg; a filled entry's exits a line each; a reverse's close, then the net it sends the other way; an exercise's
 *  contracts, a cancel-all's count, an arm's or an adopt's item; then the chase, the constraints, a line per exit, a
 *  reprice's new price, the order a draft replaces and what a close or a reverse withdraws first; `to`, the words before
 *  the account. */
export function orderWords(order: CardOrder): { what: string; lines: string[]; to: string } {
  const tif = order.tif?.replace(/_/g, " ").toUpperCase();
  const session = order.session && SESSION[order.session];
  const effect = (one: CardLeg) => (one.effect === null ? "" : ` to ${one.effect.toLowerCase()}`);
  const leg = (one: CardLeg) => `${sentence(one.side)}${effect(one)} ${one.notional === null ? qty(one.qty) : `$${price(one.notional)} of`} ${one.symbol}`;
  const priced = (one: CardLeg) => [leg(one), pricedWords(one)].filter(Boolean).join(" · ");
  const [only, then] = order.legs;
  const spread = order.net !== null;
  const reverse = order.act === "reverse";
  const count = order.withdraws === null ? "" : ` · ${order.withdraws} working now`;
  const what = spread
    ? [ACT[order.act], "Spread", order.net && `Net ${price(order.net.price)} ${order.net.word}`, tif, session]
    : order.act === "exercise" || order.act === "do_not_exercise"
      ? [ACT[order.act], only && `${qty(only.qty)} ${only.symbol}`]
      : order.act === "cancel_all"
        ? [ACT[order.act], order.withdraws !== null && `${order.withdraws} working now`]
        : order.act === "arm" || order.act === "adopt"
          ? [ACT[order.act], order.item && (order.act === "arm" ? `the plan on ${order.item}` : `the venue's position on ${order.item}`)]
          : order.act === "close" && only
            ? [`${ACT.close} all ${only.symbol}`, `${qty(only.qty)} now`]
            : only && (order.legs.length === 1 || reverse)
            ? [ACT[order.act], leg(only), pricedWords(only), tif, session]
            : [ACT[order.act], only && tif, only && session];
  const withdraws = (order.act === "close" || reverse) && only ? [`Withdraws every working order and exit on ${only.symbol} first${count}`] : [];
  const chase = order.chase && `Chase ${price(order.chase.step)} every ${order.chase.every_secs} s to ${price(order.chase.cap)}, then ${THEN[order.chase.then]}`;
  const lines = [
    ...(chase ? [chase] : []),
    ...(order.constraints.length > 0 ? [`Constraints: ${order.constraints.map((word) => word.replace(/_/g, " ")).join(", ")}`] : []),
    ...(order.filled ? ["The entry filled; the venue holds its exits"] : []),
    ...(reverse ? (then ? [`Then ${priced(then)}, once flat`] : []) : spread ? order.legs.map(leg) : order.legs.length > 1 ? order.legs.map(priced) : []),
    ...order.exits.map((exit) =>
      [`Exit ${qty(exit.qty)}`, exit.take !== null && `take ${price(exit.take)}`, `stop ${price(exit.stop)}`, exit.limit !== null && `limit ${price(exit.limit)}`].filter(Boolean).join(" · "),
    ),
    ...(order.to ? [["Reprice", order.to.tranche ? `exit ${order.to.tranche + 1}` : null, order.to.leg, `to ${price(order.to.price)}`].filter(Boolean).join(" ")] : []),
    ...order.replaces.map((one) => `Replaces ${priced(one)}`),
    ...withdraws,
  ];
  return { what: what.filter(Boolean).join(" · "), lines, to: order.routed ? "Taji routes it at send; now to" : "To" };
}

const lines = (text: string) => (text === "" ? [] : text.replace(/\n$/, "").split("\n"));
/** Past this many cells the line match is skipped: the old lines read as removed, the new as added. */
const DIFF_CELLS = 1_000_000;

/** `before` to `after` line by line, along their longest common run of lines. */
export function diffLines(before: string | null | undefined, after: string): DiffLine[] {
  const a = lines(before ?? "");
  const b = lines(after);
  if (a.length * b.length > DIFF_CELLS) return [...a.map((text) => ({ kind: "removed" as const, text })), ...b.map((text) => ({ kind: "added" as const, text }))];
  // common[i][j]: the longest common run of a[i..] and b[j..].
  const common = Array.from({ length: a.length + 1 }, () => new Array<number>(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i--) for (let j = b.length - 1; j >= 0; j--) common[i]![j] = a[i] === b[j] ? common[i + 1]![j + 1]! + 1 : Math.max(common[i + 1]![j]!, common[i]![j + 1]!);
  const out: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length || j < b.length) {
    if (i < a.length && j < b.length && a[i] === b[j]) {
      out.push({ kind: "context", text: a[i++]! });
      j++;
    } else if (j < b.length && (i === a.length || common[i]![j + 1]! > common[i + 1]![j]!)) out.push({ kind: "added", text: b[j++]! });
    else out.push({ kind: "removed", text: a[i++]! });
  }
  return out;
}

/** A text wholly inside one fence: the fence, its language and its inside. Claude sends a command's output as ```console,
 *  the fence longer than any the output holds. */
const FENCED = /^(`{3,})(\w*)\n([\s\S]*)\n\1$/;

/** The text of an MCP result as Codex reports it (`rawOutput = {result, error}`): its text blocks, else its error. */
function mcpText(raw: unknown): string | undefined {
  const { result, error } = (raw ?? {}) as { result?: { content?: { type: string; text?: string }[] } | null; error?: { message?: string } | null };
  const texts = result?.content?.filter((block) => block.type === "text").map((block) => block.text ?? "");
  if (texts?.length) return texts.join("\n");
  return error?.message;
}

const diffed = new WeakMap<ToolContent[], FileDiff[]>();
const NONE: FileDiff[] = [];

/** The files a tool call changes, a diff each, off its content. Every chunk re-folds the transcript, so a content list's
 *  diffs are computed once: the next update that carries content is a new list. */
function diffsOf(tool: Tool): FileDiff[] {
  const content = tool.content;
  if (!content) return NONE;
  let diffs = diffed.get(content);
  if (!diffs) diffed.set(content, (diffs = content.flatMap((item) => (item.type === "diff" ? [{ path: item.path, lines: diffLines(item.oldText, item.newText) }] : []))));
  return diffs;
}

/** What a tool call returned, off its content, Codex's streamed output and its raw output; a diff is what it acts on. */
export function output(tool: Tool): Output {
  const out: Output = {};
  const texts: string[] = [];
  for (const item of tool.content ?? []) {
    if (item.type === "content" && item.content.type === "text" && item.content.text) {
      const fenced = FENCED.exec(item.content.text);
      if (fenced?.[2] === "console") out.console = fenced[3];
      else texts.push(fenced ? fenced[3]! : item.content.text);
    }
  }
  // Codex ends a command whose chunks missed part of its output with the whole of it as text.
  if (tool.output) out.console = texts.splice(0).join("\n") || tool.output;
  // Grok's shell (`rawOutput.type` `Bash`) returns its output as plain text content.
  if ((tool.rawOutput as { type?: unknown } | null | undefined)?.type === "Bash") out.console = texts.splice(0).join("\n");
  const command = (tool.rawInput as { command?: unknown } | null | undefined)?.command;
  if (typeof command === "string") out.command = command;
  const exit = tool.exit ?? (tool.rawOutput as { exit_code?: number } | null)?.exit_code;
  if (exit !== undefined) out.exit = exit;
  if (texts.length) out.text = texts.join("\n");
  else if (!out.console && !diffsOf(tool).length && tool.rawOutput != null && !(typeof tool.rawOutput === "object" && "exit_code" in tool.rawOutput)) {
    out.text = typeof tool.rawOutput === "string" ? tool.rawOutput : (mcpText(tool.rawOutput) ?? JSON.stringify(tool.rawOutput));
  }
  return out;
}

/** A tool's words: Claude Code's `mcp__taji__read`, Codex's `taji: read`, Antigravity's `Run mcp_taji_read`
 *  and Grok's `taji__read` as `read`. */
export function toolName(title: string): string {
  return title.replace(/^mcp__taji__|^taji: |^Run mcp_taji_|^taji__/, "");
}

/** What names a call: Claude Code's tool name, the tool Grok's `use_tool` calls (`rawInput.tool_name`), else its title. */
const named = (call: Update) =>
  call._meta?.claudeCode?.toolName ?? (call._meta?.["x.ai/tool"]?.name === "use_tool" ? (call.rawInput as { tool_name?: string } | undefined)?.tool_name : undefined) ?? call.title;

/** Each tool row's card `request` answered `picked` (`null`: every open one). */
function answer(items: Item[], request: string | null, picked: string): Item[] {
  return items.map((item) =>
    item.kind === "tool" && item.ask && (request === null ? item.ask.picked === null : item.ask.request === request) ? { ...item, ask: { ...item.ask, picked } } : item,
  );
}

const dataUrl = (one: Picture) => `data:${one.mimeType};base64,${one.data}`;

const question = (text: string, mentions: Mention[], images: Picture[], steer: boolean, request?: string): Question => ({ kind: "user", text, ...(mentions.length ? { mentions } : {}), ...(images.length ? { images: images.map(dataUrl) } : {}), ...(steer ? { steer } : {}), ...(request ? { request } : {}) });

/** The user's own words, before the agent answers; a steer joins the running turn. */
export function asked(at: Transcript, text: string, mentions: Mention[] = [], images: Picture[] = [], steer = false, request?: string): Transcript {
  return { ...at, ...landed(at.pending, [], [text]), items: [...at.items, question(text, mentions, images, steer, request)], busy: true };
}

/** Question `id` on its way, drawn from the press: into the running turn, into its queue with `next`, over item `from`, else as the next question. */
export function pend(at: Transcript, id: number, text: string, mentions: Mention[], images: Picture[], { next, from }: { next?: boolean; from?: number } = {}): Transcript {
  const item: Question = { ...question(text, mentions, images, at.busy && !next), pending: true };
  return { ...at, pending: [...(at.pending ?? []), { id, item, ...(next && { next }), ...(from !== undefined && { from }) }] };
}

export const pends = (at: Transcript, id: number) => at.pending?.some((one) => one.id === id) === true;
/** Question `id` refused or never sent: no longer drawn. */
export const unpend = (at: Transcript, id: number): Transcript => (pends(at, id) ? { ...at, pending: at.pending!.filter((one) => one.id !== id) } : at);
/** Question `id`'s post answered 200: its frame is out, though it may not be folded yet. */
export const taken = (at: Transcript, id: number): Transcript => (pends(at, id) ? { ...at, pending: at.pending!.map((one) => (one.id === id ? { ...one, taken: true } : one)) } : at);

/** The pending questions less, for each text `now` holds more often than `was`, the first of those words. */
function landed(pending: Pending[] | undefined, was: string[], now: string[]): Pick<Transcript, "pending"> {
  if (!pending?.length) return {};
  const minus = (from: string[], one: string) => {
    const at = from.indexOf(one);
    if (at >= 0) from.splice(at, 1);
    return at >= 0;
  };
  const old = [...was];
  const fresh = now.filter((text) => !minus(old, text));
  return { pending: pending.filter((one) => !minus(fresh, one.item.text)) };
}

/** Every question's words, the queued ones' last. */
const wordsIn = (at: Transcript) => [...at.items.flatMap((item) => (item.kind === "user" ? [item.text] : [])), ...(at.queue ?? []).map((one) => one.text)];

/** The whole chat as a connection replayed it, in place of what was drawn: a question still on its way stays drawn. */
export const replayed = (at: Transcript, whole: Transcript): Transcript => ({ ...whole, ...landed(at.pending?.filter((one) => !one.taken), wordsIn(at), wordsIn(whole)) });

/** What the adapter makes of a mention in a reopened chat's question: its bare URI, then its text as context. */
const MENTIONED = /^taji:\/\/\S+$/;
const CONTEXT = /^\s*<context ref="taji:\/\//;

/** A card the kernel no longer holds (its answer came back 404 or 410): settled, and the reason in words. A card already
 * answered keeps its answer, and nothing is said: a late second answer is no news. */
export function retired(at: Transcript, request: string, why: string): Transcript {
  const waiting = (item: Item) => item.kind === "tool" && item.ask?.request === request && item.ask.picked === null;
  if (!at.items.some(waiting)) return at;
  const items = at.items.map((item) => (item.kind === "tool" && waiting(item) ? { ...item, ask: { ...item.ask!, picked: "cancelled" } } : item));
  return { ...at, items: [...items, { kind: "note", text: why, error: true }] };
}

/** The kernel starts one chat at a time: each call runs after the one before it settles, and only the latest call runs and
 * has its result; any other resolves `null`. A pick made mid-start is the one the panel lands on. */
export function lastPick() {
  let calls = 0;
  let queue: Promise<unknown> = Promise.resolve();
  return <T>(run: () => Promise<T>): Promise<T | null> => {
    const mine = ++calls;
    const result = queue.then(() => (mine === calls ? run() : null));
    queue = result.catch(() => null);
    return result.then((value) => (mine === calls ? value : null));
  };
}

/** A plan card's question, and its plan unless the agent's last message holds it (Codex sends the plan as text first). */
function planOf(call: Update, items: Item[]): Plan {
  const said = (call.rawInput as { plan?: unknown } | null)?.plan;
  const text = typeof said === "string" && said.trim() ? said : null;
  const last = items.findLast((item) => item.kind === "message");
  return { question: call.title ?? "Start on the plan?", text: text && last?.kind === "message" && last.text.includes(text.trim()) ? null : text };
}

/** `ask` on the tool row `id` names, else on a row of its own titled `title`. */
function asking(at: Transcript, id: string | undefined, title: string, ask: Ask): Transcript {
  const held = at.items.findIndex((item) => item.kind === "tool" && item.id === id);
  if (held >= 0) return { ...at, items: at.items.map((item, n) => (n === held ? { ...(item as Tool), ask } : item)) };
  return { ...at, items: [...at.items, { kind: "tool", id: id ?? ask.request, title, status: "pending", ask }] };
}

const holds = (items: Item[], id: string) => items.some((item) => item.kind === "subagents" && item.agents.some((agent) => agent.id === id));

/** The subagent `id` changed by `change`, in the list that holds it. */
function changed(at: Transcript, id: string, change: (agent: Subagent) => Subagent): Transcript {
  return {
    ...at,
    items: at.items.map((item) => (item.kind === "subagents" && item.agents.some((agent) => agent.id === id) ? { ...item, agents: item.agents.map((agent) => (agent.id === id ? change(agent) : agent)) } : item)),
  };
}

/** What a subagent's row says: its title, or what it was sent, beside its type where its agent gives one, else what it was sent beside its name.
 *  `claude`, Claude Code's catch-all type, names nothing and is not shown. */
export const subagentLabels = ({ title, role, task }: Pick<Subagent, "title" | "role" | "task">) => ({
  label: (role ? (title ?? task) : (task ?? title)) ?? "Subagent",
  meta: role === "claude" ? undefined : (role ?? (task ? title : undefined)),
});

/** A `subagent_update` merged into its subagent, a new one joining the turn's list (one per turn, where the first came). */
function spawned(at: Transcript, update: Update, stamp: number | undefined): Transcript {
  const id = update.sessionId!;
  const merge = (was: Subagent): Subagent => {
    const next: Subagent = {
      ...was,
      ...(update.state && { state: stateOf(update.state) }),
      ...(update.title != null && { title: update.title }),
      ...(update.description != null && { role: update.description }),
      ...(update.capabilities && { cancel: Boolean(update.capabilities.cancel) }),
      ...(was.started === undefined && stamp !== undefined && { started: stamp }),
    };
    // A subagent asked again runs anew.
    if (next.state === "running" || next.state === "waiting") delete next.ended;
    else if (next.ended === undefined && stamp !== undefined) next.ended = stamp;
    return next;
  };
  if (holds(at.items, id)) return changed(at, id, merge);
  const agent = merge({ id, state: "running", result: "", cancel: false });
  const turn = at.items.findLastIndex((item) => item.kind === "user" && !item.steer);
  const list = at.items.findLastIndex((item, n) => n > turn && item.kind === "subagents");
  if (list < 0) return { ...at, items: [...at.items, { kind: "subagents", agents: [agent] }] };
  return { ...at, items: at.items.map((item, n) => (n === list && item.kind === "subagents" ? { ...item, agents: [...item.agents, agent] } : item)) };
}

/** A content block list's text. */
const textIn = (content: Update["content"]) => (Array.isArray(content) ? content.map((block) => (block as { text?: string }).text ?? "").join("") : "");

/** One frame folded in; `lagged` and the kinds the panel does not show leave it as it was. */
export function fold(at: Transcript, event: string, data: unknown): Transcript {
  const items = at.items;
  const last = items[items.length - 1];
  if (event === "update") {
    const { update, sessionId, at: stamp } = data as { update: Update; sessionId?: string; at?: number };
    const block = Array.isArray(update.content) ? undefined : update.content;
    const text = block?.type === "text" ? (block.text ?? "") : "";
    if (update.sessionUpdate === "subagent_update" && update.sessionId) return spawned(at, update, stamp);
    // Claude's task and result travel between the sessions, a copy on each.
    if (update.sessionUpdate === "session_message") {
      const said = textIn(update.content);
      if (update.senderSessionId && holds(items, update.senderSessionId)) return changed(at, update.senderSessionId, (agent) => ({ ...agent, result: said }));
      if (update.recipientSessionId && holds(items, update.recipientSessionId)) return changed(at, update.recipientSessionId, (agent) => ({ ...agent, task: agent.task ?? said }));
      return at;
    }
    // A subagent's own session: its words are its result, and a call it carded moves on; the rest is its own.
    if (sessionId && holds(items, sessionId)) {
      if (update.sessionUpdate === "agent_message_chunk") return changed(at, sessionId, (agent) => ({ ...agent, result: agent.result + text }));
      if (update.sessionUpdate !== "tool_call_update") return at;
    }
    if (update.sessionUpdate === "usage_update" && update.used !== undefined && update.size) {
      // A compaction's update carries no cost: the last one stands.
      return { ...at, usage: { used: update.used, size: update.size, cost: update.cost ?? at.usage?.cost ?? null } };
    }
    if (update.sessionUpdate === "available_commands_update") return { ...at, commands: update.availableCommands ?? [] };
    // A reopened chat's history arrives as chunks; the user's own are its questions, a mention's URI its chip, an image
    // its thumbnail.
    if (update.sessionUpdate === "user_message_chunk" && last?.kind === "user" && CONTEXT.test(text)) return at;
    if (update.sessionUpdate === "user_message_chunk" && last?.kind === "user" && MENTIONED.test(text)) {
      const mention = { uri: text, name: text.slice("taji://".length) };
      return { ...at, items: [...items.slice(0, -1), { ...last, mentions: [...(last.mentions ?? []), mention] }] };
    }
    if ((update.sessionUpdate === "agent_message_chunk" || update.sessionUpdate === "user_message_chunk") && block?.type === "image") {
      const src = block.data ? dataUrl({ mimeType: block.mimeType ?? "", data: block.data }) : block.uri;
      if (!src) return at;
      if (update.sessionUpdate === "agent_message_chunk") return { ...at, items: [...items, { kind: "image", src }] };
      const user = last?.kind === "user" ? last : { kind: "user" as const, text: "" };
      return { ...at, items: [...(last === user ? items.slice(0, -1) : items), { ...user, images: [...(user.images ?? []), src] }] };
    }
    // Each plan comes whole: it replaces the turn's last, and an empty one removes it.
    if (update.sessionUpdate === "plan") {
      const turn = items.findLastIndex((item) => item.kind === "user" && !item.steer);
      const held = items.findLastIndex((item, n) => n > turn && item.kind === "plan");
      const entries = update.entries ?? [];
      const rest = held < 0 ? items : items.filter((_, n) => n !== held);
      if (!entries.length) return { ...at, items: rest };
      const plan = { kind: "plan" as const, entries };
      return { ...at, items: held < 0 ? [...items, plan] : items.map((item, n) => (n === held ? plan : item)) };
    }
    if (update.sessionUpdate === "notice") {
      return { ...at, items: [...items, { kind: "note", text: update.title ?? "", severity: update.severity ?? "info", ...(update.description ? { description: update.description } : {}) }] };
    }
    if (update.sessionUpdate === "agent_message_chunk" || update.sessionUpdate === "agent_thought_chunk" || update.sessionUpdate === "user_message_chunk") {
      const kind = update.sessionUpdate === "agent_message_chunk" ? "message" : update.sessionUpdate === "agent_thought_chunk" ? "thought" : "user";
      const id = kind === "message" ? update.messageId : undefined;
      if (last?.kind === kind && (last.kind !== "message" || last.id === id)) return { ...at, items: [...items.slice(0, -1), { ...last, text: last.text + text }] };
      return { ...at, items: [...items, kind === "message" && id ? { kind, text, id } : { kind, text }] };
    }
    if (update.sessionUpdate === "tool_call" || update.sessionUpdate === "tool_call_update") {
      const id = update.toolCallId ?? "";
      const held = items.findIndex((item) => item.kind === "tool" && item.id === id);
      const title = named(update);
      if (held < 0) {
        if (update.sessionUpdate !== "tool_call") return at;
        return { ...at, items: [...items, merged({ kind: "tool", id, title: toolName(title ?? "Tool"), status: update.status ?? "pending" }, update)] };
      }
      const was = items[held] as Tool;
      const now = merged({ ...was, title: title ? toolName(title) : was.title, status: update.status ?? was.status }, update);
      return { ...at, items: items.map((item, n) => (n === held ? now : item)) };
    }
    return at;
  }
  if (event === "prompt") {
    const { text, mentions, images, steer, request } = data as { text: string; mentions?: Mention[]; images?: Picture[]; steer?: boolean; request?: string };
    return asked(at, text, mentions, images, steer, request);
  }
  if (event === "queue") {
    const { queue } = data as { queue: Queued[] };
    const words = (rows: Queued[] = []) => rows.map((one) => one.text);
    return { ...at, ...landed(at.pending, words(at.queue), words(queue)), queue };
  }
  if (event === "permission") {
    const card = data as { request: string; toolCall: Update; acts?: Acts | null; options: Option[] };
    // A stream that opens while a card waits gets it first, and may hear it live too.
    if (items.some((item) => item.kind === "tool" && item.ask?.request === card.request)) return at;
    const ask: Ask = {
      request: card.request,
      input: card.toolCall.rawInput ?? null,
      acts: card.acts ?? null,
      options: card.options,
      picked: null,
      ...(card.toolCall.kind === "switch_mode" && { plan: planOf(card.toolCall, items) }),
    };
    const title = toolName(named(card.toolCall) ?? "Tool");
    return asking(at, card.toolCall.toolCallId, title, ask);
  }
  if (event === "question") {
    const asked = data as { request: string; message: string; toolCallId?: string; requestedSchema?: { properties?: Record<string, Property>; required?: string[] } };
    if (items.some((item) => item.kind === "tool" && item.ask?.request === asked.request)) return at;
    const schema = asked.requestedSchema;
    const form = { message: asked.message, properties: schema?.properties ?? {}, ...(schema?.required && { required: schema.required }) };
    return asking(at, asked.toolCallId, asked.message, { request: asked.request, input: null, acts: null, options: [], picked: null, form });
  }
  if (event === "answered") {
    const { request, option, action, missed } = data as { request: string; option?: string; action?: string; missed?: string };
    const settled = answer(items, request, option ?? action ?? "cancelled");
    return { ...at, items: missed ? [...settled, { kind: "note", text: missed, error: true }] : settled };
  }
  // A stream opening mid-chat hears whether a turn runs and how the last one ended, so a `done` it missed cannot leave
  // the panel busy.
  if (event === "turn") {
    const { busy, done } = data as { busy: boolean; done: unknown };
    if (busy) return { ...at, busy: true };
    return at.busy ? fold(at, "done", done ?? {}) : at;
  }
  if (event === "done") {
    const reason = (data as { stopReason?: string }).stopReason;
    const settled = { ...at, items: answer(items, null, "cancelled"), busy: false };
    if (reason === "cancelled") {
      // The host lets a call already sent run on: an allowed `order` still open at the stop may have reached the venue.
      const turn = items.findLastIndex((item) => item.kind === "user" && !item.steer);
      const sent = items.some(
        (item, n) =>
          n > turn &&
          item.kind === "tool" &&
          item.title === "order" &&
          (item.status === "pending" || item.status === "in_progress") &&
          (!item.ask || item.ask.options.find((option) => option.optionId === item.ask?.picked)?.kind.startsWith("allow")),
      );
      const text = sent ? "Stopped. An order the agent had already sent may have reached the venue: check the account's orders." : "Stopped.";
      return { ...settled, items: [...settled.items, { kind: "note", text }] };
    }
    if (reason && reason in STOPS) return { ...settled, items: [...settled.items, { kind: "note", text: STOPS[reason as Stop][1], severity: "warning", stop: reason as Stop }] };
    return settled;
  }
  if (event === "note") return { ...at, items: [...items, { kind: "note", text: (data as { note: string }).note }] };
  if (event === "error") return { ...at, items: [...items, { kind: "note", text: (data as { error: string }).error, error: true }], busy: false };
  if (event === "closed") {
    const quit = at.busy ? [...items, { kind: "note" as const, text: "The agent has quit.", error: true as const }] : items;
    return { items: quit, busy: false, ended: true, ...(at.pending && { pending: at.pending }) };
  }
  return at;
}

/** ACP's option kinds as assistant-ui's approval kinds, in Taji's words. */
const KIND: Record<Option["kind"], [string, string]> = {
  allow_once: ["allow-once", "Allow"],
  allow_always: ["allow-always", "Always allow"],
  reject_once: ["reject-once", "Reject"],
  reject_always: ["reject-always", "Always reject"],
};

/** A form's property read as a question: `key` the property it answers, `companion` the free-text property beside it. */
type Asking = { key: string; question: ToolApprovalQuestion; companion?: string };

/** A property's prompt: its description, else the request's message (Claude carries a lone question there, its header the title); the title is the header unless it is the prompt. */
const words = (property: Property, form: Form) => {
  const prompt = property.description ?? form.message;
  return { prompt, ...(property.title && property.title !== prompt ? { header: property.title } : {}) };
};

const natural = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true });

/**
 * The form's property names in question order: as its `required` lists them, the rest in natural order (`question_2`
 * before `question_10`), each `<id>_…` note (Claude's `_custom`, Codex's note field) right after its question.
 */
function order(form: Form): string[] {
  const keys = Object.keys(form.properties);
  const required = form.required ?? [];
  const owner = (key: string) => (required.includes(key) ? undefined : keys.find((id) => id !== key && key.startsWith(`${id}_`)));
  const rank = (key: string) => (required.includes(key) ? required.indexOf(key) : required.length);
  const heads = keys.filter((key) => !owner(key)).sort((a, b) => rank(a) - rank(b) || natural(a, b));
  return heads.flatMap((head) => [head, ...keys.filter((key) => owner(key) === head)]);
}

/**
 * The form's questions in order: a select (`oneOf`, or `items.anyOf` for several) takes the plain string right after it
 * as its free-text companion; any other plain string is a text-only question.
 */
function questionsOf(form: Form): Asking[] {
  const out: Asking[] = [];
  let open: Asking | undefined;
  for (const key of order(form)) {
    const property = form.properties[key]!;
    const choices = property.oneOf ?? property.items?.anyOf ?? property.items?.oneOf;
    if (!choices) {
      if (open) {
        open.companion = key;
        open.question = { ...open.question, allowFreeform: true };
      } else out.push({ key, question: { id: key, ...words(property, form) } });
      open = undefined;
      continue;
    }
    const multiple = property.type === "array";
    open = {
      key,
      question: {
        id: key,
        ...words(property, form),
        options: choices.map((choice) => ({ id: choice.const, label: choice.title ?? choice.const, ...(choice.description ? { description: choice.description } : {}) })),
        ...(multiple ? { multiple } : {}),
      },
    };
    out.push(open);
  }
  return out;
}

/** The kit's answers as the form's `content`: a select's option, a multi select's options, typed text in its companion. */
export function contentOf(form: Form, answers: Readonly<Record<string, ToolApprovalAnswer>>): Record<string, string | string[]> {
  const content: Record<string, string | string[]> = {};
  for (const { key, question, companion } of questionsOf(form)) {
    const answer = answers[key];
    if (!answer) continue;
    const ids = answer.optionIds ?? [];
    if (ids.length) content[key] = question.multiple ? [...ids] : ids[0]!;
    if (answer.text !== undefined) content[companion ?? key] = answer.text;
  }
  return content;
}

/** What an agent's "always" grants, in its own words as a clause: Claude's "Yes, and don't ask again for npm --version
 *  commands" as "don't ask again for npm --version commands". */
const grantOf = (option: Option) => {
  const said = option.name.replace(/^Yes, and /, "");
  return said.charAt(0).toLowerCase() + said.slice(1);
};

/** A card option's button: its kind's word, but an "always" among several says what it grants. */
const labelOf = (option: Option, options: Option[]) => {
  if (option.kind !== "allow_always" || options.filter((one) => one.kind === "allow_always").length < 2) return KIND[option.kind][1];
  const grant = grantOf(option);
  return grant.charAt(0).toUpperCase() + grant.slice(1);
};

/** A tool call as assistant-ui's part: its card the approval (each "always" with what it grants, the kit's `grants`), what
 *  it acts on the artifact, what it returned the result. A card's input is its JSON only where no diff draws it. */
function toolPart(tool: Tool, agent: string | null) {
  const ask = tool.ask;
  const picked = ask?.options.find((option) => option.optionId === ask.picked);
  const input = (ask?.input ?? {}) as Record<string, unknown>;
  const diffs = diffsOf(tool);
  const posted = postedOf(tool, agent);
  const ended = tool.status === "completed" || tool.status === "failed";
  const out = output(tool);
  const work = workOf(tool.title, inputOf(tool.rawInput ?? ask?.input, agent));
  const artifact: Artifact = {
    ...(ask?.acts && { acts: ask.acts }),
    ...(diffs.length && { diffs }),
    ...(posted && { posted }),
    ...(work && { work }),
    ...(!ended && out.console && { running: { ...out, console: out.console.slice(-TAIL) } }),
  };
  return {
    type: "tool-call" as const,
    toolCallId: tool.id,
    toolName: tool.title,
    args: input as never,
    argsText: ask && !ask.form && !diffs.length && Object.keys(input).length ? JSON.stringify(input, null, 2) : "",
    ...(ended ? { result: out } : {}),
    ...(tool.status === "failed" && { isError: true }),
    ...(Object.keys(artifact).length ? { artifact } : {}),
    ...(ask?.form && {
      approval: {
        id: ask.request,
        display: "questions" as const,
        dismissible: true,
        questions: questionsOf(ask.form).map((one) => one.question),
        ...(ask.picked === "accept" || ask.picked === "decline" ? { approved: ask.picked === "accept" } : {}),
        ...(ask.picked === "cancelled" ? { resolution: "cancelled" as const } : {}),
      },
    }),
    ...(ask && !ask.form && {
      approval: {
        id: ask.request,
        options: ask.options.map((option) => {
          const label = labelOf(option, ask.options);
          // Only where the words say more than the button: Codex's "Allow for this session" is its own label.
          const grant = option.kind === "allow_always" && grantOf(option).toLowerCase() !== label.toLowerCase();
          return { id: option.optionId, kind: KIND[option.kind][0], label, ...(grant && { grants: [grantOf(option)] }) };
        }),
        ...(picked ? { approved: picked.kind.startsWith("allow"), optionId: picked.optionId } : {}),
        ...(ask.picked === "cancelled" ? { resolution: "cancelled" as const } : {}),
      },
    }),
  };
}

/** A plan card as the panel draws it: its question, the plan, the agent's choices in its own words, and the pick. */
export type PlanApproval = Plan & { request: string; options: Option[]; picked: Option | "cancelled" | null };
const planApproval = (ask: Ask): PlanApproval => ({
  ...ask.plan!,
  request: ask.request,
  options: ask.options,
  picked: ask.picked === "cancelled" ? "cancelled" : (ask.options.find((one) => one.optionId === ask.picked) ?? null),
});

type Part = Exclude<ThreadMessageLike["content"], string>[number];
type Status = NonNullable<ThreadMessageLike["status"]>;

/** Each item's part, and each message by its first item, as last made: the kit renders a message again only for a new
 *  object, so what a frame did not touch must be the object it was. */
const parts = new WeakMap<Item, { agent: string | null; part: Part }>();
const made = new WeakMap<Item, { items: Item[]; agent: string | null; message: ThreadMessageLike }>();

/** What an item of an answer draws, but a note that only ends the turn. */
function partOf(item: Item, agent: string | null): Part | null {
  const held = parts.get(item);
  if (held?.agent === agent) return held.part;
  const part = ((): Part | null => {
    if (item.kind === "user") return { type: "data-steer", data: { text: item.text, mentions: item.mentions ?? [], images: item.images ?? [], ...(item.pending && { pending: true }) } satisfies Steer };
    if (item.kind === "message") return { type: "text", text: item.text };
    if (item.kind === "thought") return { type: "reasoning", text: item.text };
    if (item.kind === "image") return { type: "data-image", data: { src: item.src } };
    if (item.kind === "plan") return { type: "data-plan", data: { entries: item.entries } };
    if (item.kind === "subagents") return { type: "data-subagents", data: { agents: item.agents } };
    // A plan card is its own prompt, as Claude Code and Codex draw it: never a tool row.
    if (item.kind === "tool") return item.ask?.plan ? { type: "data-plan-approval", data: planApproval(item.ask) } : toolPart(item, agent);
    return item.severity ? { type: "data-notice", data: { severity: item.severity, title: item.text, ...(item.description ? { description: item.description } : {}) } } : null;
  })();
  if (part) parts.set(item, { agent, part });
  return part;
}

/** How an item ends its turn, if it does. */
function endOf(item: Item): Status | null {
  if (item.kind !== "note" || (item.severity && !item.stop)) return null;
  if (item.stop) return { type: "incomplete", reason: STOPS[item.stop][0], error: item.text };
  return item.error ? { type: "incomplete", reason: "error", error: item.text } : { type: "incomplete", reason: "cancelled" };
}

const DONE: Status = { type: "complete", reason: "stop" };
const RUNS: Status = { type: "running" };
/** A card waiting stops the kit's run there: only an `interrupt` status opens the tool on its approval. */
const WAITS: Status = { type: "requires-action", reason: "interrupt" };

/** `items`, one question or one answer, as message `id`; null for an answer with nothing to draw. `live` is a running turn's status, `request` the answered question's. */
function messageOf(items: Item[], id: string, agent: string | null, live: Status | null, request?: string): ThreadMessageLike | null {
  const [first] = items as [Item];
  const held = made.get(first);
  const asks = first.kind === "user" && !first.steer;
  const status = asks ? undefined : (live ?? items.reduce<Status>((was, item) => endOf(item) ?? was, DONE));
  const same = held && held.agent === agent && held.message.id === id && held.message.status?.type === status?.type && held.items.length === items.length && items.every((item, n) => item === held.items[n]);
  if (same) return held.message;
  let message: ThreadMessageLike;
  if (asks) {
    const custom = { ...(first.mentions && { mentions: first.mentions }), ...(first.pending && { pending: true }) };
    const attachments = first.images?.map((image, n) => ({ id: `${id}.${n}`, type: "image", name: `Image ${n + 1}`, status: { type: "complete" as const }, content: [{ type: "image" as const, image }] }));
    message = { id, role: "user", content: first.text ? [{ type: "text", text: first.text }] : [], ...(attachments && { attachments }), ...(Object.keys(custom).length ? { metadata: { custom } } : {}) };
  } else {
    const content = items.flatMap((item) => partOf(item, agent) ?? []);
    if (!content.length && status!.type !== "incomplete") return null;
    if (request && !live) content.push({ type: "data-request", data: { request } });
    message = { id, role: "assistant", content, status };
  }
  made.set(first, { items, agent, message });
  return message;
}

/**
 * The transcript as assistant-ui's messages: each question a user message, what the agent did until the next one an
 * assistant message (thoughts its reasoning, tool calls its parts, read in adapter `agent`'s shape), a stop or an error
 * its status, the last one running while the turn runs, or waiting on its card. A question sent into the running turn is
 * drawn inside it, where it landed: it starts no run, and the kit pins a run's last question to the top, which would move
 * the view off the turn. An ended answer closes with its question's request, what it changed. The pending questions come last.
 */
export function messages(at: Transcript, agent: string | null): ThreadMessageLike[] {
  const out: ThreadMessageLike[] = [];
  let run: Item[] = [];
  let request: string | undefined;
  const flush = (live: Status | null = null) => {
    const message = run.length ? messageOf(run, `m${out.length}`, agent, live, request) : null;
    if (message) out.push(message);
    run = [];
  };
  const pending = (at.pending ?? []).filter((one) => !one.next);
  const over = pending.find((one) => one.from !== undefined)?.from;
  for (const item of over === undefined ? at.items : at.items.slice(0, over)) {
    const asks = item.kind === "user" && !item.steer;
    if (asks) flush();
    run.push(item);
    if (!asks) continue;
    flush();
    request = item.request;
  }
  run.push(...pending.flatMap((one) => (one.item.steer ? [one.item] : [])));
  const waiting = at.items.some((item) => item.kind === "tool" && item.ask?.picked === null);
  flush(at.busy ? (waiting ? WAITS : RUNS) : null);
  for (const { item } of pending) {
    if (!item.steer) run = [item];
    flush();
  }
  return out;
}

/** The 0-based question `id` is in `thread`, as the kernel's `agent/edit` counts them (a steer one); `-1` for none. */
export function questionAt(thread: ThreadMessageLike[], id: string): number {
  let asked = 0;
  for (const message of thread) {
    if (message.role === "user") {
      if (message.id === id) return asked;
      asked += 1;
    } else if (typeof message.content !== "string") asked += message.content.filter((part) => part.type === "data-steer").length;
  }
  return -1;
}

/** A refused agent verb in the kernel's words: its `reason`, else its code; a 2xx is never worded as a refusal. */
export const said = (body: unknown, status: number) => {
  const reply = body as { reason?: string; error?: string } | null;
  if (reply?.reason) return reply.reason;
  if (reply?.error) return reply.error;
  return status >= 200 && status < 300 ? "The agent returned no chat." : `The agent refused (${status}).`;
};
