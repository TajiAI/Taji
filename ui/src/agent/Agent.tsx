// The AI Agent surface, drawing the desk's `<Chat>` (`Chat.tsx`) through assistant-ui's kit
// (`src/components/assistant-ui/`): a picker, then one session whose frames fold into the transcript (`transcript.ts`).
// Every tool the agent asks to run waits on its approval in its tool call, with the agent's own "always" and what it
// grants; one that reaches a venue or destroys draws the kernel's stakes on the approval card (`ApprovalCard`), and one
// Taji asks about again itself never reaches the chat (the kernel answers it); the subagents a turn spawns are task cards in it, each stopped alone.
// The desk's history is the kit's thread list over the desk's `agent/chats` in the head's switcher, each row renamed or
// deleted in place. In the main window it floats, lies over the shown `agent` pane's slot (`place.ts`), or waits hidden:
// one element throughout, its `.cp-gates` under the head the dock of the approvals tile (`place.ts`, `Approvals.tsx`). On
// the phone it is the sheet's (`kit/ui/Sheet.tsx`), the chat's title and New chat in the sheet's head.
// As Zed's agent panel: the context ring in the composer's row once the agent reports usage, Esc stops a turn, and
// ⌘Y / ⌘⌥Y / ⌘⌥Z answer the focused or lone waiting card. A past question's Edit asks it again on a fork of the chat (`agent/edit`); `@`
// puts one of the desk's things into the question, read whole at Send and sent beside it as context; `@`, `/`, images,
// the queue and the pickers are `composer.tsx`'s. While a turn runs Enter steers it and Tab queues for its end, as Codex's. By the composer
// the agent's own modes and model options (`Options.tsx`), Auto unless the user picks another; a plan card draws the plan
// and the agent's own choices.
import { Popover } from "@base-ui/react/popover";
import { makeAssistantDataUI, SelectionToolbarPrimitive, TextMessagePartProvider, useAuiState, useThreadViewport, type ToolCallMessagePartComponent, type ToolCallMessagePartProps } from "@assistant-ui/react";
import { SentImage } from "@/components/assistant-ui/elements/attachment.aui";
import { AppWindow, PanelRight, Reply, Sparkle, SquarePen, SquareSplitHorizontal, Square, X } from "lucide-react";
import { useReducedMotion } from "motion/react";
import { createContext, memo, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent as ReactPointerEvent, type PropsWithChildren, type ReactNode } from "react";
import { Thread, type ThreadComponents, type ThreadGroupPart } from "@/components/assistant-ui/elements/thread.aui";
import { ToolGroupContent, ToolGroupRoot, ToolGroupTrigger } from "@/components/assistant-ui/elements/tool-group.aui";
import { ThreadActions, ThreadList } from "@/components/assistant-ui/elements/thread-list.aui";
import { ToolFallback } from "@/components/assistant-ui/elements/tool-fallback.aui";
import { MarkdownText } from "@/components/assistant-ui/elements/markdown-text";
import { CodeDiff } from "@/components/assistant-ui/elements/code-diff";
import { TerminalBlock } from "@/components/assistant-ui/elements/terminal-block";
import { GuardrailNotice } from "@/components/assistant-ui/elements/guardrail-notice";
import { TodoList, type TodoStatus } from "@/components/assistant-ui/elements/todo-list";
import { TaskCard, type TaskCardState } from "@/components/assistant-ui/elements/task-card";
import { PermissionReach } from "@/components/assistant-ui/elements/permission-grant";
import { TooltipProvider } from "@/components/ui/tooltip";
import { Button } from "@/components/ui/button";
import { keep, sayRefused, setting, useNode, useOverlay, verb, type LinkNode } from "@taji/plugin";
import { downLine, useLink } from "@taji/kit/state/link";
import { BidiNote, showBidi } from "@taji/kit/ui/bidi";
import { AccountFace } from "@taji/kit/book/AccountFace";
import { addPane, focusedPaneOf, focusPane, layoutAct } from "../shell/layout";
import { dragKind, landKind } from "../shell/dragPane";
import { COMPOSER_HIDE, hides } from "../shell/hiding";
import type { LayoutNode } from "@taji/kit/shell/layout";
import "./agent.css";
import "./kit.css";
import Corner, { fit, type Size } from "@taji/kit/ui/Corner";
import { said, type Acts, type Artifact, type CardOrder, type FileDiff, type Mention, type Option, orderWords, type Output, type PlanApproval, type PlanEntry, type Steer, type Subagent, type SubagentState } from "./transcript";
import { AttachActs, ComposerChips, ComposerEnd, ComposerOver, ComposerTriggers, drawnComposer, MentionChip, panelKeys } from "./composer";
import Float, { grow, slide } from "@taji/kit/ui/Float";
import { PopoverPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import PhoneSheet, { useLayer, type Height } from "@taji/kit/ui/Sheet";
import { Updown } from "@taji/kit/ui/Select";
import { grabbed } from "@taji/kit/ui/drag";
import IconAct from "@taji/kit/ui/IconAct";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Unserved } from "@taji/plugin";
import { Quiet } from "./HandStrip";
import { agentWindow } from "./popout";
import { useChat, useTranscript, type Agent as Offer } from "./Chat";
import { PaneCard } from "./cards";
import Changed from "./Changed";
import { useChats } from "./chats";
import { firstLeft, floatAt, keepPosition, keptPosition, publishGates, showAgent, useAnswerEdge, usePlacedPane, useSlot, type Point } from "./place";
import Act from "@taji/kit/ui/Act";
import { Dots } from "./Dots";
import ApprovalCard from "../shell/ApprovalCard";
import { tipKeys } from "@taji/kit/shell/keymap";
import { ComposerDrawn } from "./VoiceBar";

/** The link's row of account handle `id`, null for none or one the link does not hold. */
function useAccount(id: string | null) {
  const rows = useNode<LinkNode>("link").data?.accounts ?? [];
  return rows.find((one) => one.id === id) ?? null;
}

/** An account by its face, never its handle: the one Taji picks where none is named. */
function Account({ id }: { id: string | null }) {
  const row = useAccount(id);
  return id === null ? "the account Taji picks" : row ? <AccountFace row={row} /> : "an account Taji has not linked";
}

/** What a tool that reaches a venue or destroys acts on, in a line: the account, its other inputs, and the stage. */
function ActsLine({ acts }: { acts: Acts }) {
  const parts: [string, ReactNode][] = [...("account" in acts ? [["account", <Account id={acts.account ?? null} />] as [string, ReactNode]] : []), ...acts.on];
  return (
    <p className="cp-acts" data-eid="agent.card.acts" data-stage={acts.stage}>
      On{" "}
      {parts.length === 0
        ? "Taji itself"
        : parts.map(([key, value], n) => (
            <span key={key}>
              {n > 0 && ", "}
              {key.replace(/_/g, " ")} <b>{value}</b>
            </span>
          ))}
      {acts.stage && <> · {acts.stage === "Live" ? <b className="cp-live">Live, real money</b> : "Paper, no real money"}</>}
    </p>
  );
}

/** An order card in a trader's words: the order the kernel resolved (`acts.order`), then the account by its face and
 *  its stage; the kernel's words where it cannot name it; the body itself behind Details. */
export function OrderCard({ order }: { order: CardOrder }) {
  const { what, lines, to } = orderWords(order);
  return (
    <div className="cp-acts cp-order" data-eid="agent.card.order" data-act={order.act}>
      <p className="cp-order-what num">{what}</p>
      {lines.map((line, n) => (
        <p key={n} className="cp-order-leg num">
          {line}
        </p>
      ))}
      {order.said && (
        <p className="cp-order-said" data-eid="agent.card.order.said">
          {order.said}
        </p>
      )}
      {order.account !== null && (
        <p className="cp-order-to">
          {to} <Account id={order.account} />
          {" · "}
          {order.live === null ? "Stage unknown" : order.live ? <b className="cp-live">Live, real money</b> : "Paper, no real money"}
        </p>
      )}
    </div>
  );
}

/** A card's input as sent, folded under Details. */
export function Details({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div data-eid="agent.card.details">
      <button type="button" className="cp-more" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? "Hide details" : "Details"}
      </button>
      {open && (
        <>
          <BidiNote text={text} className="cp-cmd-why" />
          <pre className="cp-cmd-line cp-details">{showBidi(text)}</pre>
        </>
      )}
    </div>
  );
}

/** The lines of a command's output or a file's diff shown until Show all. */
const FOLD = 8;

/** One file's change, its first lines until Show all. */
function Diff({ diff }: { diff: FileDiff }) {
  const [all, setAll] = useState(false);
  const count = (kind: string) => diff.lines.filter((line) => line.kind === kind).length;
  return (
    <div className="cp-out" data-eid="agent.tool.diff">
      <CodeDiff filename={diff.path.split("/").pop() ?? diff.path} additions={count("added")} deletions={count("removed")} lines={all ? diff.lines : diff.lines.slice(0, FOLD)} cycle={0} />
      {diff.lines.length > FOLD && (
        <button type="button" className="cp-more" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? "Show less" : `Show all ${diff.lines.length} lines`}
        </button>
      )}
    </div>
  );
}

/** A shell call's input as its command line, its description over it, as Claude Code and Codex draw one. */
export function CommandLine({ command, description }: { command: string; description: string | undefined }) {
  return (
    <div className="cp-cmd" data-eid="agent.tool.command">
      {description && <p className="cp-cmd-why">{description}</p>}
      <BidiNote text={command} className="cp-cmd-why" />
      <pre className="cp-cmd-line">$ {showBidi(command)}</pre>
    </div>
  );
}

/** Whether a tool row is drawn inside a tool group, whose summary already carries its pane card. */
const InGroup = createContext(false);

/**
 * The kit's tool call, a Taji tool's under the words for its work, with what a venue or destructive tool acts on above it, a shell call's input as its command line,
 * what its card's always grants under it, then a command's output (its last lines while it runs), the files it changes (from the moment it names them,
 * its card's wait included), any other text it returned in the kit's Result slot, and, outside a tool group, the card of a
 * pane it placed or changed.
 */
/** The waiting card of a tool that reaches a venue or destroys, where the kernel sent its stakes: the approval card in the
 *  conversation, its primary the request's `allow_once`, Decline its `reject_once`, each found by the panel's answer keys. */
export function ActsAsk({ id, acts, options, respond, argsText, agent, name }: {
  id: string;
  acts: Acts & { stakes: NonNullable<Acts["stakes"]> };
  options: readonly { id: string; kind: string }[];
  respond: (answer: { optionId: string }) => Promise<void> | void;
  argsText: string;
  agent: string | null;
  name: string;
}) {
  const [busy, setBusy] = useState(false);
  const [refused, say] = useSaid();
  const row = useAccount(acts.order?.account ?? acts.account ?? null);
  const handle = acts.order?.account ?? acts.account ?? null;
  const pick = (kind: string) => {
    const option = options.find((one) => one.kind === kind);
    if (!option || busy) return;
    setBusy(true);
    say(null);
    Promise.resolve(respond({ optionId: option.id })).catch((failed: unknown) => {
      setBusy(false);
      say(failed instanceof Error ? failed.message : String(failed));
    });
  };
  return (
    <ApprovalCard
      surface="row"
      id={id}
      eid="agent.card.ask"
      by={<Quiet agent={agent} name={name} />}
      agent={name}
      stakes={acts.stakes}
      account={handle === null ? null : (row ?? handle)}
      why={null}
      origin={[]}
      waits={acts.waits ?? null}
      minutesLeft={null}
      busy={busy}
      refused={<Said as="p" className="ask-said" data-eid="agent.card.refused" said={refused} />}
      blocked={null}
      ended={null}
      onApprove={() => pick("allow-once")}
      onDecline={() => pick("reject-once")}
      answerAttrs={{
        approve: { "data-answer": "allow_once", "data-tip": acts.stakes.verb, ...tipKeys("allowOnce") },
        decline: { "data-answer": "reject_once", "data-tip": "Decline", ...tipKeys("reject") },
      }}
    >
      {argsText && <Details text={argsText} />}
    </ApprovalCard>
  );
}

/** A call whose part is unchanged stays as drawn while the answer it is in grows. */
const TajiTool: ToolCallMessagePartComponent = memo(function TajiTool(props) {
  const { deskId, phase, name } = useChat();
  const agent = phase.at === "pick" ? null : phase.agent;
  return <ToolCall {...props} deskId={deskId} agent={agent} name={agent === null ? "Your agent" : name(agent)} />;
});

/** A tool call drawn for the chat on `deskId` whose agent is `agent`, named `name`. */
export function ToolCall({ deskId, agent, name, ...props }: ToolCallMessagePartProps & { deskId: string | null; agent: string | null; name: string }) {
  const artifact = (props.artifact ?? {}) as Artifact;
  const out = props.result as Output | undefined;
  const running = artifact.running;
  const input = props.args as { command?: unknown; description?: unknown; CommandLine?: unknown; toolSummary?: unknown } | undefined;
  // Antigravity's run_command names them `CommandLine` and `toolSummary`.
  const [line, why] = [input?.command ?? input?.CommandLine, input?.description ?? input?.toolSummary];
  const command = props.argsText && typeof line === "string" ? <CommandLine command={line} description={typeof why === "string" ? why : undefined} /> : undefined;
  const details = artifact.acts?.order && props.argsText ? <Details text={props.argsText} /> : undefined;
  const shell = (running ?? out)?.console?.replace(/\n$/, "").split("\n").slice(running ? -FOLD : 0);
  const waiting = props.approval && props.approval.approved === undefined && props.approval.resolution === undefined;
  const grants = waiting ? (props.approval?.options?.flatMap((option) => (option.grants ?? []).map((grant) => `${option.label}: ${grant}`)) ?? []) : [];
  const grouped = useContext(InGroup);
  const acts = artifact.acts;
  if (waiting && acts?.stakes && props.respondToApproval)
    return (
      <div data-eid="agent.tool">
        <ActsAsk
          id={props.toolCallId}
          acts={{ ...acts, stakes: acts.stakes }}
          options={props.approval?.options ?? []}
          respond={props.respondToApproval}
          argsText={props.argsText}
          agent={agent}
          name={name}
        />
      </div>
    );
  return (
    <div data-eid="agent.tool">
      {artifact.acts?.order ? <OrderCard order={artifact.acts.order} /> : artifact.acts ? <ActsLine acts={artifact.acts} /> : null}
      <ToolFallback {...props} work={artifact.work} result={out?.text} argsView={command ?? details} />
      {grants.length > 0 && <PermissionReach className="cp-grants" data-eid="agent.card.grants" reach={grants} />}
      {shell && (
        // An exit Claude leaves unsaid reads as its own rule does (claude-agent-acp renderer.js:254-257): 1 for a failure, else 0.
        <TerminalBlock className="cp-out" data-eid="agent.tool.console" command={(running ?? out)?.command ?? props.toolName} lines={shell} visibleCount={shell.length} done={!running} exitCode={out?.exit ?? (props.isError ? 1 : 0)} maxCollapsedLines={FOLD} />
      )}
      {artifact.diffs?.map((diff, n) => <Diff key={n} diff={diff} />)}
      {artifact.posted && deskId && !grouped && <PaneCard deskId={deskId} call={props.toolCallId} posted={artifact.posted} />}
    </div>
  );
}

/** How a plan card's pick reaches the agent, for the card, which the kit's data part draws. */
const PlanAnswer = createContext<(request: string, option: Option) => Promise<void>>(async () => {});

/**
 * A plan card as its own prompt, as Claude Code and Codex draw it: the question, the plan (where the agent's message
 * does not already hold it), the agent's choices in its own words, the first allow the primary. Answered, one quiet line.
 */
function PlanApprovalCard({ data }: { data: PlanApproval }) {
  const answer = useContext(PlanAnswer);
  const [sent, setSent] = useState(false);
  const [error, sayError] = useSaid();
  if (data.picked) {
    const said = data.picked === "cancelled" ? "Cancelled before a decision" : data.picked.kind.startsWith("allow") ? `Plan approved · ${data.picked.name}` : "Kept planning";
    return (
      <p className="cp-plan-done" data-eid="agent.plan.card" data-picked={data.picked === "cancelled" ? "cancelled" : data.picked.optionId}>
        {said}
      </p>
    );
  }
  const primary = data.options.find((one) => one.kind.startsWith("allow"));
  const pick = (option: Option) => {
    setSent(true);
    sayError(null);
    answer(data.request, option).catch((failed: unknown) => {
      setSent(false);
      sayError(failed instanceof Error ? failed.message : String(failed));
    });
  };
  return (
    <section className="cp-plan-card" data-eid="agent.plan.card" aria-label={data.question}>
      <p className="cp-plan-q">{data.question}</p>
      {data.text && (
        <div className="cp-plan-text" data-eid="agent.plan.text">
          <TextMessagePartProvider text={data.text}>
            <MarkdownText />
          </TextMessagePartProvider>
        </div>
      )}
      <div className="cp-plan-acts">
        {data.options.map((option) => (
          <Button key={option.optionId} size="sm" variant={option === primary ? "default" : "outline"} disabled={sent} data-eid={`agent.plan.${option.optionId}`} onClick={() => pick(option)}>
            {option.name}
          </Button>
        ))}
      </div>
      <Said as="p" role="alert" className="cp-plan-error" said={error} />
    </section>
  );
}

const PlanApprovalUI = makeAssistantDataUI<PlanApproval>({ name: "plan-approval", render: ({ data }) => <PlanApprovalCard data={data} /> });

/** An agent's notice, and a turn cut short, as the kit's notice: quiet unless it warns. */
const NoticeUI = makeAssistantDataUI<{ severity: string; title: string; description?: string }>({
  name: "notice",
  render: ({ data }) => (
    <GuardrailNotice data-eid="agent.notice" data-severity={data.severity} title={data.title} explanation={data.description ?? ""} policy="" alternatives={[]} />
  ),
});

/** An image in the agent's reply. */
const ImageUI = makeAssistantDataUI<{ src: string }>({
  name: "image",
  render: ({ data }) => <img className="cp-image" data-eid="agent.image" src={data.src} alt="Image from the agent" />,
});

const TODO: Record<PlanEntry["status"], TodoStatus> = { pending: "pending", in_progress: "active", completed: "done" };

/** The agent's plan as the kit's todo list, drawn again whole each time it comes. */
const PlanUI = makeAssistantDataUI<{ entries: PlanEntry[] }>({
  name: "plan",
  render: ({ data }) => (
    <TodoList data-eid="agent.plan" title="Plan" items={data.entries.map((entry: PlanEntry, n: number) => ({ id: String(n), text: entry.content, status: TODO[entry.status] }))} />
  ),
});

/** How a task card's Stop reaches the agent: ACP's `session/cancel` of that subagent alone. */
const TaskStop = createContext<(task: string) => Promise<void>>(async () => {});

const TASK: Record<SubagentState, TaskCardState> = { running: "working", waiting: "waiting", done: "done", failed: "failed", cancelled: "cancelled" };
const busyAgent = (agent: Subagent) => agent.state === "running" || agent.state === "waiting";

/** Seconds as a timer reads them: 8s, 1m 05s. */
const elapsedOf = (ms: number) => {
  const s = Math.max(0, Math.floor(ms / 1000));
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
};

/** The clock, a tick a second while `ticking`. */
function useNow(ticking: boolean) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!ticking) return;
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [ticking]);
  return now;
}

/** A turn's subagents as the kit's task cards under one line, "N agents · M running": each its task, its type, its state
 *  and time, its result once opened, a running one's stop where its agent grants one. */
function SubagentList({ agents }: { agents: Subagent[] }) {
  const stop = useContext(TaskStop);
  const running = agents.filter(busyAgent).length;
  const now = useNow(running > 0);
  return (
    <section className="cp-agents" data-eid="agent.subagents" aria-label="Subagents">
      <p className="cp-agents-head num">
        {agents.length} {agents.length === 1 ? "agent" : "agents"}
        {running > 0 && ` · ${running} running`}
      </p>
      {agents.map((agent) => (
        <TaskCard
          key={agent.id}
          data-eid="agent.subagent"
          label={agent.task ?? agent.title ?? "Subagent"}
          // claude-agent-acp titles a subagent by its name or type (`rfdLabels`); an untyped one came titled `claude`.
          meta={agent.task && agent.title !== "claude" ? agent.title : undefined}
          state={TASK[agent.state]}
          elapsed={agent.started === undefined ? undefined : elapsedOf((agent.ended ?? now) - agent.started)}
          trailing={busyAgent(agent) && agent.cancel ? <IconAct label="Stop this agent" eid="agent.subagent.stop" icon={Square} onClick={() => void stop(agent.id)} /> : undefined}
        >
          {agent.result ? <p className="cp-task-result">{agent.result}</p> : undefined}
        </TaskCard>
      ))}
    </section>
  );
}

const SubagentsUI = makeAssistantDataUI<{ agents: Subagent[] }>({ name: "subagents", render: ({ data }) => <SubagentList agents={data.agents} /> });

/**
 * The kit's tool group, open until its turn completes: a card waiting in it, or a row Stop cut short, is never folded away.
 * The pane cards of its calls sit under its summary row in call order, folded or open: they are what the turn placed.
 */
function TajiToolGroup({ group, children }: PropsWithChildren<{ group: ThreadGroupPart }>) {
  const [picked, setPicked] = useState<boolean | null>(null);
  const { deskId } = useChat();
  const parts = useAuiState((s) => s.message.parts);
  const posted = group.indices.flatMap((at) => {
    const part = parts[at];
    const artifact = part?.type === "tool-call" ? (part.artifact as Artifact | undefined) : undefined;
    return part?.type === "tool-call" && artifact?.posted ? [{ call: part.toolCallId, posted: artifact.posted }] : [];
  });
  return (
    <ToolGroupRoot variant="ghost" open={picked ?? group.status.type !== "complete"} onOpenChange={setPicked}>
      <ToolGroupTrigger count={group.indices.length} active={group.status.type === "running"} />
      {deskId && posted.map((one) => <PaneCard key={one.call} deskId={deskId} call={one.call} posted={one.posted} />)}
      <ToolGroupContent>
        <InGroup.Provider value={true}>{children}</InGroup.Provider>
      </ToolGroupContent>
    </ToolGroupRoot>
  );
}

/** A sent question's mentions, over its bubble. */
function MentionChips({ mentions }: { mentions: Mention[] | undefined }) {
  return mentions?.length ? (
    <div className="cp-mention-chips cp-mention-chips--sent">
      {mentions.map((mention) => (
        <MentionChip key={mention.uri} name={mention.name} />
      ))}
    </div>
  ) : null;
}

function SentChips() {
  const { mentions } = useAuiState((s) => s.message.metadata.custom) as { mentions?: Mention[] };
  return <MentionChips mentions={mentions} />;
}

/** A question's bubble under `line`: its mentions, its images, its words, muted while `pending`. */
function Bubble({ eid, line, data, pending }: { eid: string; line: string; data: Omit<Steer, "pending">; pending: boolean }) {
  return (
    <div className="cp-steered" data-eid={eid} data-pending={pending || undefined}>
      <p className="cp-steer">{line}</p>
      <MentionChips mentions={data.mentions} />
      {data.images.length > 0 && (
        <div className="cp-attach-row cp-attach-row--sent">
          {data.images.map((src, n) => (
            <SentImage key={n} src={src} name={`Image ${n + 1}`} />
          ))}
        </div>
      )}
      {data.text && <p className="cp-steered-q">{data.text}</p>}
    </div>
  );
}

/** A question sent into the running turn, where it landed in that turn: the user's bubble, marked. One just sent brings the view down to it. */
function Steered({ data }: { data: Steer }) {
  const pending = data.pending === true;
  const toBottom = useThreadViewport((view) => view.scrollToBottom);
  useLayoutEffect(() => void (pending && toBottom()), [pending, toBottom]);
  return <Bubble eid="agent.steer" line={pending ? "Sending…" : "Sent while working"} data={data} pending={pending} />;
}

const SteerUI = makeAssistantDataUI<Steer>({ name: "steer", render: ({ data }) => <Steered data={data} /> });

/** What the answered question changed, at its answer's end. */
function Requested({ request }: { request: string }) {
  return <Changed request={request} deskId={useChat().deskId} />;
}

const RequestUI = makeAssistantDataUI<{ request: string }>({ name: "request", render: ({ data }) => <Requested request={data.request} /> });

/** The question that waits for its chat to open, in the thread's place until there is one. */
function Waiting() {
  return useTranscript().pending?.map(({ id, item }) => (
    <Bubble key={id} eid="agent.waiting" line="Sends once the chat opens" data={{ text: item.text, mentions: item.mentions ?? [], images: item.images ?? [] }} pending />
  ));
}

/** Tells `<Chat>` whether the thread here is on screen. */
function Drawn() {
  const { setDrawn } = useChat();
  const drawn = useContext(ComposerDrawn);
  useLayoutEffect(() => {
    setDrawn(drawn);
    return () => setDrawn(false);
  }, [drawn, setDrawn]);
  return null;
}

function Welcome() {
  const { symbol } = useChat();
  return <p className="cp-welcome-t">{symbol ? `Ask about ${symbol}` : "Ask anything"}</p>;
}

/** The kit's thread on Taji's parts, one object for the window's life: every message reads it. */
const PARTS: ThreadComponents = {
  ComposerExtra: ComposerEnd,
  ComposerTop: ComposerChips,
  ComposerTrigger: ComposerTriggers,
  ComposerStart: AttachActs,
  ComposerAbove: ComposerOver,
  UserTop: SentChips,
  ToolFallback: TajiTool,
  ToolGroup: TajiToolGroup,
  Welcome,
};

/** Where to get the agents that run on a CLI of your own; Taji carries the other two's. */
const GET: Record<string, string> = {
  antigravity: "https://antigravity.google/docs/cli/install",
  grok: "https://x.ai/cli",
  cursor: "https://cursor.com/cli",
  muse: "https://dev.meta.ai/",
};

/** No agent chosen (`ensure` starts a chosen one): one sentence, Connect on the first installed agent, the rest behind Other apps, each with why it cannot start under its name. */
function Pick({ agents, error, start }: { agents: Offer[] | null; error: Error | null; start: (id: string) => void }) {
  const [more, setMore] = useState(false);
  const first = agents?.find((one) => one.installed);
  const rest = agents?.filter((one) => one !== first) ?? [];
  const listed = more || !first;
  return (
    <>
      <p className="cp-welcome-t">Connect an AI app to ask about this chart.</p>
      {!agents && error && <Unserved label="The agent list" error={error} eid="agent.agents.refused" />}
      {first && (
        <Act variant="safe" eid={`agent.agent.${first.id}`} onClick={() => start(first.id)}>
          Connect {first.name}
        </Act>
      )}
      {!listed && rest.length > 0 && (
        <Act eid="agent.more" onClick={() => setMore(true)}>
          Other apps
        </Act>
      )}
      {listed &&
        rest.map((agent) => (
          <div key={agent.id} className="cp-offer">
            <button type="button" className="cp-chip" data-eid={`agent.agent.${agent.id}`} disabled={!agent.installed} onClick={() => start(agent.id)}>
              <Sparkle size={16} strokeWidth={1.75} />
              {agent.name}
            </button>
            {agent.why && (
              <p className="cp-why" data-eid={`agent.why.${agent.id}`}>
                {agent.why}{" "}
                {!agent.installed && GET[agent.id] && (
                  <a href={GET[agent.id]} target="_blank" rel="noreferrer">
                    Get {agent.name}
                  </a>
                )}
              </p>
            )}
          </div>
        ))}
    </>
  );
}

type SigningIn = Offer & { sign_in: NonNullable<Offer["sign_in"]> };
const signingIn = (agent: Offer | undefined): SigningIn | null => (agent?.sign_in ? (agent as SigningIn) : null);

/** A start refused for want of a sign-in its CLI opens in the browser (`agent/adapters`' `sign_in`): one act runs it with no
 *  window (`agent/sign_in`), which opens its page, then opens that page again; the run's landing reads as connected. */
function SignIn({ agent, start, pick }: { agent: SigningIn; start: () => void; pick: () => void }) {
  const [refused, setRefused] = useState<string | null>(null);
  const { name, sign_in: run } = agent;
  const open = async () => {
    const { status, body } = await verb("agent/sign_in", { agent: agent.id });
    setRefused(status === 200 ? null : said(body, status));
  };
  const going = run.state === "opening" || run.state === "open";
  const line =
    run.state === "landed"
      ? `${name} is connected.`
      : run.state === "failed"
        ? (run.why ?? "The sign-in ended.")
        : going
          ? "Finish signing in on the page in your browser. This updates once you have."
          : `${name} signs in on its own page in your browser.`;
  return (
    <>
      <p className="cp-welcome-t">{run.state === "landed" ? `Signed in to ${name}` : run.state === "failed" ? `${name} did not sign in` : `Sign in to ${name}`}</p>
      <p className="cp-why" data-eid="agent.signin" data-state={run.state}>
        {refused ?? line}
      </p>
      <div className="acts">
        {run.state === "landed" ? (
          <Act variant="safe" eid="agent.signin.start" onClick={start}>
            Start {name}
          </Act>
        ) : (
          <Act variant="safe" eid="agent.signin.open" disabled={run.state === "opening"} onClick={() => void open()}>
            {going ? "Open again" : "Open sign-in page"}
          </Act>
        )}
        <Act onClick={pick}>Pick another agent</Act>
      </div>
    </>
  );
}

/** The desk's chats under the current one's title, the history list on Taji glass: a pick reopens one, New chat starts one. */
export function Switcher() {
  const { deskId, session, phase, history, showHistory, rowActions } = useChat();
  const named = useId();
  const title = useChats(deskId).find((one) => one.session === session)?.title ?? "Untitled chat";
  // In the phone's sheet the list is modal, as a phone's menus are: a tap beside it only closes it.
  const inSheet = useLayer() !== undefined;
  if (phase.at === "pick") return null;
  return (
    <Popover.Root open={history} onOpenChange={(open) => open !== history && showHistory()} modal={inSheet}>
      <PopoverTrigger className="select cp-switch" data-eid="agent.switch" aria-labelledby={`${named}-word ${named}-shown`}>
        <span id={`${named}-word`} hidden>
          Chat
        </span>
        <span className="select-v" id={`${named}-shown`}>
          {title}
        </span>
        <Updown />
      </PopoverTrigger>
      <PopoverPop className="cp-chats" data-eid="agent.history.list">
        <ThreadActions.Provider value={rowActions}>
          <ThreadList />
        </ThreadActions.Provider>
      </PopoverPop>
    </Popover.Root>
  );
}

/** Where the surface is: the main window's conversation (floating, or over its `agent` pane), the phone's (its sheet),
 *  or its own window (`popout.ts`). */
export type Surface = "float" | "sheet" | "window";

export default function Agent({
  at,
  canDock = true,
  onAt,
  onClose,
  onShown,
  shown = true,
}: {
  at: Surface;
  /** In its own window: the main page has a place for it (a desk). */
  canDock?: boolean;
  /** Pop out (`"window"`), and in its own window Dock (`"float"`). */
  onAt?: (at: "float" | "window") => void;
  /** Its own `✕`: hides the float or the sheet, or closes its own window. */
  onClose?: () => void;
  /** Told the session on show, `null` once it is not. */
  onShown?: (session: string | null) => void;
  /** The main window's conversation stays mounted while neither placed nor floating (nor its sheet open), hidden and inert. */
  shown?: boolean;
}) {
  const floating = at === "float";
  const sheet = at === "sheet";
  const popped = at === "window";
  // Over its pane the host's head carries its acts (`plugin.tsx`).
  const placed = usePlacedPane(true) !== null && floating;
  const chatState = useChat();
  const {
    deskId,
    symbol,
    agents,
    agentsError,
    name,
    phase,
    setPhase,
    chat,
    session,
    ensure,
    start,
    editing,
    refused,
    planAnswer,
    taskStop,
  } = chatState;
  const keys = panelKeys(chatState);
  const placeholder = editing ? "Editing…" : chat.ended ? "This chat has ended. Ask to reopen it" : `Ask anything${symbol ? ` about ${symbol}` : ""}...`;
  const editRefused = editing ? "Editing…" : phase.at === "live" ? (phase.edit ?? undefined) : undefined;
  const words = useMemo(() => ({ placeholder, editRefused, sendRefused: refused }), [placeholder, editRefused, refused]);
  const signIn = phase.at === "failed" && phase.code === "login" ? signingIn(agents?.find((one) => one.id === phase.agent)) : null;
  // On the phone with the link down the composer keeps the words, sending nothing (`Chat.tsx`); its card says why.
  const waits = downLine(useLink(), "A message waits here until your device answers.");

  // Shown, or the adapters arrive: a chat already running is left as it is.
  const ensuredAt = useRef<string | null>(null);
  useEffect(() => {
    const at = `${shown} ${agents !== null}`;
    if (ensuredAt.current === at) return;
    ensuredAt.current = at;
    if (shown) ensure();
  });
  // The phone's sheet opens at half: put back there once it is closed.
  const [height, setHeight] = useState<Height>("half");
  useEffect(() => void (!shown && setHeight("half")), [shown]);

  useEffect(() => {
    onShown?.(shown ? session : null);
    return () => onShown?.(null);
  }, [session, shown]);

  // Read whatever the phase: Place as pane drags over its tree.
  const layout = useNode<LayoutNode>(deskId && `desk/${deskId}/layout`).data;
  // The approvals tile docks here while the main window's surface is drawn; the OS window's never takes it.
  const gates = useRef<HTMLDivElement>(null);
  const drawn = (floating || sheet) && shown;
  // Esc closes the floating picker; in a live chat it cancels the turn instead (`panelKeys`).
  useOverlay(() => onClose?.(), floating && shown && !placed && phase.at === "pick");
  useLayoutEffect(() => {
    if (!drawn) return;
    publishGates(gates.current);
    return () => publishGates(null);
  }, [drawn]);
  // The thread's sticky footer (the composer) is its floor while the docked column is drawn, so the column yields first:
  // the footer's height is `.cp-body`'s `--cp-need` (agent.css), which only a non-empty `.cp-gates` applies.
  // The footer is the live `<Thread>`'s, one element for its life (`thread.aui.tsx` observes it once).
  const thread = useRef<HTMLDivElement>(null);
  const live = phase.at === "live";
  useLayoutEffect(() => {
    const root = thread.current!;
    const footer = live ? root.querySelector<HTMLElement>('[data-slot="aui_thread-viewport-footer"]') : null;
    if (!footer) return void root.style.removeProperty("--cp-need");
    const hold = () => root.style.setProperty("--cp-need", `${footer.offsetHeight}px`);
    hold();
    const watch = new ResizeObserver(hold);
    watch.observe(footer);
    return () => watch.disconnect();
  }, [live]);
  // Placed in a pane, the float is cleared, so the pane's `✕` hides the conversation; a pin in the dock places nothing.
  const landed = (line: string | null, pinned = false) => (line ? sayRefused(line) : !pinned && showAgent(""));

  const body = (
    <>
      <Drawn />
      {!placed && !sheet && (
        <header className="cp-head" data-drag={floating || undefined}>
          <h2 className="cp-name">{phase.at === "pick" ? "AI Agent" : <Quiet agent={phase.agent} name={name(phase.agent)} />}</h2>
          <Switcher />
          {floating && deskId && (
            <button
              type="button"
              className="cp-btn"
              data-eid="agent.place"
              aria-label="Place as pane"
              data-tip="Place as pane; drag to choose where"
              // Pressed and dragged, it lands by the canvas's zones, as the popup's Place does; clicked, where the kernel puts a new pane.
              onPointerDown={(event) =>
                event.button === 0 &&
                dragKind({ start: event, kind: "agent", label: "Agent", tree: layout?.layout.kind === "tree" ? layout.layout.value : null, onDrop: (hit) => void landKind(deskId, "agent", hit).then((line) => landed(line, "pin" in hit)) })
              }
              onClick={() => void layoutAct(deskId, addPane(deskId, "agent")).then((line) => landed(line))}
            >
              <SquareSplitHorizontal size={16} strokeWidth={1.75} />
            </button>
          )}
          {popped && canDock && (
            <button type="button" className="cp-btn" data-eid="agent.dock" aria-label="Dock to main window" data-tip="Dock to main window" onClick={() => onAt?.("float")}>
              <PanelRight size={16} strokeWidth={1.75} />
            </button>
          )}
          {floating && agentWindow() && (
            <button type="button" className="cp-btn" data-eid="agent.window" aria-label="Pop out" data-tip="Pop out" onClick={() => onAt?.("window")}>
              <AppWindow size={16} strokeWidth={1.75} />
            </button>
          )}
          <button type="button" className="cp-btn" data-eid="agent.close" aria-label="Close AI Agent" onClick={onClose}>
            <X size={16} strokeWidth={1.75} />
          </button>
        </header>
      )}
      {sheet && waits && (
        <p className="ph-refusal cp-down" role="status" data-eid="agent.down">
          {waits}
        </p>
      )}
      <div className="cp-gates" ref={gates} />
      <NoticeUI />
      <ImageUI />
      <PlanUI />
      <PlanApprovalUI />
      <SubagentsUI />
      <SteerUI />
      <RequestUI />
      <TooltipProvider>
        <PlanAnswer.Provider value={planAnswer}>
        <TaskStop.Provider value={taskStop}>
        <div className="cp-body" ref={thread}>
          {phase.at === "live" ? (
            <>
              <Thread components={PARTS} words={words} />
              <SelectionToolbarPrimitive.Root asChild className="cp-reply-bar" role="toolbar" aria-label="Selection actions">
                <Float>
                  <SelectionToolbarPrimitive.Quote
                    className="cp-reply"
                    data-eid="agent.reply"
                    onClick={() => drawnComposer("field")?.focus()}
                  >
                    <Reply size={16} strokeWidth={1.75} aria-hidden="true" />
                    <span>Reply</span>
                  </SelectionToolbarPrimitive.Quote>
                </Float>
              </SelectionToolbarPrimitive.Root>
            </>
          ) : (
            <div className="cp-welcome" data-eid={`agent.${phase.at === "pick" ? "picker" : phase.at}`}>
              {phase.at === "pick" && <Pick agents={agents} error={agentsError} start={(id) => void start(id)} />}
              {phase.at === "starting" && (
                <>
                  <Waiting />
                  <p className="cp-welcome-t">
                    Starting {name(phase.agent)} <Dots />
                  </p>
                  <p className="cp-why">The first start downloads its adapter, which can take a couple of minutes.</p>
                </>
              )}
              {phase.at === "failed" && signIn && <SignIn agent={signIn} start={() => void start(phase.agent)} pick={() => setPhase({ at: "pick" })} />}
              {phase.at === "failed" && !signIn && (
                <>
                  <p className="cp-welcome-t">{name(phase.agent)} did not start</p>
                  <p className="cp-why">{phase.why}</p>
                  <div className="acts">
                    <Act variant="safe" onClick={() => void start(phase.agent)}>
                      Try again
                    </Act>
                    <Act onClick={() => setPhase({ at: "pick" })}>
                      Pick another agent
                    </Act>
                  </div>
                </>
              )}
            </div>
          )}
        </div>
        </TaskStop.Provider>
        </PlanAnswer.Provider>
      </TooltipProvider>
    </>
  );
  if (sheet)
    return (
      <PhoneSheet
        open={shown}
        height={height}
        onHeight={setHeight}
        onClose={() => onClose?.()}
        title={phase.at === "pick" ? "AI Agent" : <Switcher />}
        head={
          <button type="button" className="ks-act" data-eid="agent.new" aria-label="New chat" data-tip="New chat" disabled={phase.at === "pick"} onClick={() => void (phase.at !== "pick" && start(phase.agent, { fresh: true }))}>
            <SquarePen size={16} strokeWidth={1.75} aria-hidden="true" />
          </button>
        }
      >
        <section className="agent" data-eid="agent" aria-label="AI Agent" onKeyDown={keys}>
          <ComposerDrawn.Provider value={shown}>{body}</ComposerDrawn.Provider>
        </section>
      </PhoneSheet>
    );
  return floating ? (
    <Card shown={shown} onKeyDown={keys} onPane={(id) => void (deskId && layout && focusedPaneOf(layout.layout) !== id && focusPane(deskId, id))}>
      {body}
    </Card>
  ) : (
    <section className="agent" data-eid="agent" aria-label="AI Agent" onKeyDown={keys}>
      {body}
    </section>
  );
}

const SIZE_KEY = "taji.agent.size";
/** assistant-ui's modal (`modal-size.ts`): its default and its floor. */
const CARD: Size = { w: 420, h: 560 };
const LEAST: Size = { w: 320, h: 400 };

function keptSize(): Size | null {
  const held = setting<unknown>(SIZE_KEY, null) as Partial<Size> | null;
  return typeof held?.w === "number" && typeof held.h === "number" ? { w: held.w, h: held.h } : null;
}

/**
 * The main window's conversation, one element wherever it is drawn. Over the drawn `agent` pane's slot while the desk
 * view shows it (`useSlot`) it takes that body's rectangle, the pane its chrome. Else, `shown`, it floats on Taji glass
 * (a sibling drawn only then, as a popup's is in `Canvas`) at its kept top left (`taji.agent.at`, first centred on the
 * chart card with its foot `--frame-gap` over the window's composer, aside while an answer is open there), moved by its head and resized by its bottom-right corner,
 * both held to the window as read, never written back. Neither, it stays where it floats, hidden and inert. A press on
 * it over a pane is a press on that pane (`onPane`: its focus ring, and Ask and the keys act on it); a float focuses nothing.
 */
export function Card({ shown, onKeyDown, onPane, children }: { shown: boolean; onKeyDown: (event: KeyboardEvent<HTMLElement>) => void; onPane?: (paneId: number) => void; children: ReactNode }) {
  const pane = useRef<HTMLDivElement | null>(null);
  const glass = useRef<HTMLDivElement | null>(null);
  const published = useSlot();
  const slot = published?.shown ? published : null;
  const floats = shown && !slot;
  const still = useReducedMotion() ?? false;
  const [kept, setKept] = useState(keptSize);
  // The window, measured before the first paint: a hidden conversation renders on the server's pass too.
  const [measured, setView] = useState<Size | null>(null);
  const view = measured ?? CARD;
  const [live, setLive] = useState<Size | null>(null);
  const size = live ?? fit(kept ?? CARD, LEAST, view);
  // Where a float with no kept place opens: on the chart card (`firstLeft`), its foot a gap over the window's composer.
  const [first, setFirst] = useState<{ left: number; centre: number; gap: number; foot: number } | null>(null);
  const edge = useAnswerEdge();
  const [moving, setMoving] = useState<Point | null>(null);
  const at = moving ?? floatAt(keptPosition(), first ? { x: firstLeft(first, size.w, edge), y: first.foot - size.h } : { x: 0, y: 0 }, size, view);

  useLayoutEffect(() => {
    const chart = document.querySelector(".fr-center")!.getBoundingClientRect();
    const style = getComputedStyle(pane.current!);
    const gap = parseFloat(style.getPropertyValue("--frame-gap"));
    // The window's composer's top: its resting height (`--prompt-h`, not measured, as it is not drawn while the
    // conversation is) over the canvas's foot, and with Hiding on a gap more, as it lies over the canvas.
    const composer = parseFloat(style.getPropertyValue("--prompt-h")) + (hides(COMPOSER_HIDE) ? gap : 0);
    setFirst({ left: chart.left, centre: chart.left + chart.width / 2, gap, foot: chart.bottom - composer - gap });
    const sized = () => setView({ w: innerWidth, h: innerHeight });
    sized();
    addEventListener("resize", sized);
    return () => removeEventListener("resize", sized);
  }, []);
  // A float opens out of the window's composer, where its `prompt.thread` was, the card and its glass as one, once it is
  // placed: the commit that measures the window draws it at its unplaced box.
  const placed = first !== null;
  useLayoutEffect(() => {
    if (!floats || !placed) return;
    const moving = grow([glass.current, pane.current], document.querySelector(".prompt"), still);
    return () => moving.forEach((one) => one.complete());
  }, [floats, placed]);

  // An answer opening or closing moves it aside and back.
  const stood = useRef({ edge, x: at.x });
  useLayoutEffect(() => {
    const was = stood.current;
    stood.current = { edge, x: at.x };
    if (floats && was.edge !== edge && was.x !== at.x) slide([glass.current, pane.current], was.x - at.x, still);
  }, [edge, at.x, floats, still]);

  const commit = (next: Size | null) => {
    setKept(next);
    keep(SIZE_KEY, next);
  };
  // The room right of and below the card's top left, so the corner stays in the window.
  const room = (): Size => ({ w: innerWidth - at.x, h: innerHeight - at.y });
  // Its head moves it 1:1, held in the window; the place is kept on release.
  const press = (event: ReactPointerEvent<HTMLDivElement>) => {
    const head = !floats || event.button !== 0 ? null : (grabbed(event.target as Element) as HTMLElement | null);
    if (!head) return;
    event.preventDefault();
    const from = at;
    let last = from;
    const move = (next: PointerEvent) => setMoving((last = floatAt({ x: from.x + next.clientX - event.clientX, y: from.y + next.clientY - event.clientY }, from, size, view)));
    const end = () => {
      head.removeEventListener("pointermove", move);
      head.removeEventListener("lostpointercapture", end);
      if (last !== from) keepPosition(last);
      setMoving(null);
    };
    head.setPointerCapture(event.pointerId);
    head.addEventListener("pointermove", move);
    head.addEventListener("lostpointercapture", end);
  };

  const box: CSSProperties = slot ? { left: slot.rect.x, top: slot.rect.y, width: slot.rect.w, height: slot.rect.h } : { left: at.x, top: at.y, width: size.w, height: size.h };
  return (
    <>
      {floats && <Float ref={glass} className="agent-glass" corner="--r-glass-dialog" aria-hidden style={box} />}
      <div
        ref={pane}
        className="agent float"
        data-eid="agent"
        data-place={slot ? (slot.popup ? "popup" : "pane") : undefined}
        role="region"
        aria-label="AI Agent"
        inert={!slot && !shown}
        tabIndex={-1}
        onKeyDown={onKeyDown}
        // Over its pane's slot a press is a press on that pane, ahead of the transcript's own handlers; a float or a popup focuses nothing.
        onPointerDownCapture={() => slot && !slot.popup && onPane?.(slot.paneId)}
        onPointerDown={press}
        style={{ ...box, visibility: slot || shown ? undefined : "hidden" }}
      >
        <ComposerDrawn.Provider value={!!slot || shown}>{children}</ComposerDrawn.Provider>
        {floats && <Corner eid="agent.size" name="Resize AI Agent" size={() => size} least={LEAST} room={room} onLive={setLive} onCommit={commit} />}
      </div>
    </>
  );
}
