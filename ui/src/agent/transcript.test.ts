import { expect, test } from "bun:test";
import { until } from "@taji/kit/test/until";
import wire from "../../../schema/wire.json";
import { asked, contentOf, diffLines, drawingOf, EMPTY, fold, follow, lastPick, messages, orderWords, output, panesNamed, pend, postedOf, questionAt, replayed, retired, said, subagentLabels, taken, tokens, toolName, unpend, type Artifact, type CardOrder, type Subagent, type Output, type Phase, type Tool, type Transcript } from "./transcript";
import { workOf } from "./work";

const update = (update: object) => ({ sessionId: "s", update });
const run = (frames: [string, unknown][], from: Transcript = asked(EMPTY, "What symbol?")) => frames.reduce((at, [event, data]) => fold(at, event, data), from);

test("chunks of one kind join; a tool row takes its updates by id", () => {
  const at = run([
    ["update", update({ sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "Read " } })],
    ["update", update({ sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "the chart." } })],
    [
      "update",
      update({
        sessionUpdate: "tool_call",
        toolCallId: "t1",
        title: "taji: read",
        status: "pending",
        _meta: { claudeCode: { toolName: "mcp__taji__read" } },
      }),
    ],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "t1", status: "completed" })],
    ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "AAPL" } })],
    ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: " on 1D." } })],
    ["update", update({ sessionUpdate: "usage_update", used: 1, size: 2 })],
    ["done", { stopReason: "end_turn" }],
  ]);
  expect(at).toEqual({
    busy: false,
    items: [
      { kind: "user", text: "What symbol?" },
      { kind: "thought", text: "Read the chart." },
      { kind: "tool", id: "t1", title: "read", status: "completed" },
      { kind: "message", text: "AAPL on 1D." },
    ],
    usage: { used: 1, size: 2, cost: null },
  });
});

test("an agent's two messages in a row stay two: Codex's commentary, then its answer", () => {
  // codex-acp stamps each chunk with its item's `messageId` (2.18.0, ContentChunks.ts:31-37) ("…what it prints.Output:" run on).
  const chunk = (messageId: string, text: string): [string, unknown] => ["update", update({ sessionUpdate: "agent_message_chunk", messageId, content: { type: "text", text } })];
  const at = run([chunk("m1", "I'll run it"), chunk("m1", "."), chunk("m2", "Output:"), chunk("m2", " ok")]);
  expect(at.items.slice(1)).toEqual([
    { kind: "message", text: "I'll run it.", id: "m1" },
    { kind: "message", text: "Output: ok", id: "m2" },
  ]);
  expect(messages(at, "claude").at(-1)!.content).toEqual([
    { type: "text", text: "I'll run it." },
    { type: "text", text: "Output: ok" },
  ]);
});

test("a reopened chat's history folds the user's chunks into questions; a prompt frame is the user's question", () => {
  const at = run(
    [
      ["update", update({ sessionUpdate: "user_message_chunk", content: { type: "text", text: "What " } })],
      ["update", update({ sessionUpdate: "user_message_chunk", content: { type: "text", text: "symbol?" } })],
      ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "SPY." } })],
      ["turn", { busy: false, done: null }],
      ["prompt", { text: "And the trend?" }],
    ],
    EMPTY,
  );
  expect(at).toEqual({
    busy: true,
    items: [
      { kind: "user", text: "What symbol?" },
      { kind: "message", text: "SPY." },
      { kind: "user", text: "And the trend?" },
    ],
  });
});

const options = [
  { optionId: "allow", name: "Allow", kind: "allow_once" },
  { optionId: "reject", name: "Reject", kind: "reject_once" },
];
const call = update({ sessionUpdate: "tool_call", toolCallId: "t2", title: "mcp__taji__call", status: "pending" });
const card = { request: "1", toolCall: { toolCallId: "t2", title: "taji: call", rawInput: { price: 200 } }, options };
const tool = (at: Transcript) => at.items.find((item): item is Tool => item.kind === "tool")!;

test("a card folds into its tool call and takes the kernel's answer", () => {
  const waiting = run([
    ["update", call],
    ["permission", card],
  ]);
  expect(waiting.items.slice(1)).toEqual([
    { kind: "tool", id: "t2", title: "call", status: "pending", ask: { request: "1", input: { price: 200 }, acts: null, options: options as never, picked: null } },
  ]);
  expect(tool(fold(waiting, "answered", { request: "1", option: "reject" })).ask?.picked).toBe("reject");
  expect(tool(fold(waiting, "done", { stopReason: "cancelled" })).ask?.picked).toBe("cancelled");
});

test("a stop while an allowed order call has not finished says it may have reached the venue", () => {
  const order = update({ sessionUpdate: "tool_call", toolCallId: "t3", title: "mcp__taji__order", status: "in_progress" });
  const asking = { ...card, request: "3", toolCall: { toolCallId: "t3", title: "taji: order" } };
  const stopped = (...frames: [string, unknown][]) => run([["update", order], ["permission", asking], ...frames, ["done", { stopReason: "cancelled" }]]).items.at(-1);
  const MAY = /may have reached the venue/;
  expect((stopped(["answered", { request: "3", option: "allow" }]) as { text: string }).text).toMatch(MAY);
  expect(stopped(["answered", { request: "3", option: "reject" }])).toEqual({ kind: "note", text: "Stopped." });
  // A card still unanswered at the stop is cancelled with it: nothing was allowed.
  expect(stopped()).toEqual({ kind: "note", text: "Stopped." });
  expect(stopped(["update", update({ sessionUpdate: "tool_call_update", toolCallId: "t3", status: "completed" })])).toEqual({ kind: "note", text: "Stopped." });
  // A steer joins the running turn: an order sent before it is still this turn's.
  const steered = run([["update", order], ["prompt", { text: "also check AAPL", steer: true }], ["done", { stopReason: "cancelled" }]]);
  expect((steered.items.at(-1) as { text: string }).text).toMatch(MAY);
});

test("the transcript reads as assistant-ui's messages: a card its tool call's approval, a stop its status", () => {
  const at = run([
    ["update", update({ sessionUpdate: "agent_thought_chunk", content: { type: "text", text: "Draw it." } })],
    ["update", call],
    ["permission", card],
    ["answered", { request: "1", option: "reject" }],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "t2", status: "failed" })],
    ["done", { stopReason: "cancelled" }],
  ]);
  expect(messages(at, "claude")).toEqual([
    { id: "m0", role: "user", content: [{ type: "text", text: "What symbol?" }] },
    {
      id: "m1",
      role: "assistant",
      status: { type: "incomplete", reason: "cancelled" },
      content: [
        { type: "reasoning", text: "Draw it." },
        {
          type: "tool-call",
          toolCallId: "t2",
          toolName: "call",
          args: { price: 200 } as never,
          argsText: JSON.stringify({ price: 200 }, null, 2),
          result: {},
          isError: true,
          artifact: { work: { now: "Working in Taji", done: "Worked in Taji" } },
          approval: {
            id: "1",
            options: [
              { id: "allow", kind: "allow-once", label: "Allow" },
              { id: "reject", kind: "reject-once", label: "Reject" },
            ],
            approved: false,
            optionId: "reject",
          },
        },
      ],
    },
  ]);
  expect(messages(fold(asked(EMPTY, "Hi"), "error", { error: "Limit reached." }), "claude").at(-1)).toMatchObject({ role: "assistant", content: [], status: { type: "incomplete", reason: "error", error: "Limit reached." } });
  expect(messages(run([["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "SPY" } })]]), "claude").at(-1)?.status).toEqual({ type: "running" });
  expect(messages(run([["permission", card]]), "claude").at(-1)?.status).toEqual({ type: "requires-action", reason: "interrupt" });
});

test("an error or a quit mid-turn ends the turn in words", () => {
  expect(run([["error", { error: "Internal error" }]]).items.at(-1)).toEqual({ kind: "note", text: "Internal error", error: true });
  expect(run([["closed", {}]])).toMatchObject({ busy: false, items: [{ kind: "user" }, { kind: "note", text: "The agent has quit.", error: true }] });
});

test("a note frame is a plain note and does not end the turn", () => {
  expect(run([["note", { note: "Claude Code no longer offers x, so this chat runs Opus 5.5." }]]).items.at(-1)).toEqual({ kind: "note", text: "Claude Code no longer offers x, so this chat runs Opus 5.5." });
});

test("a card replayed to a new stream is held once; a card before its tool call is a row of its own", () => {
  const card = {
    request: "3",
    toolCall: { toolCallId: "t3", title: "mcp__taji__commit", rawInput: { venue: "alpaca" } },
    acts: { stage: "Paper", on: [["venue", "alpaca"]] },
    options: [{ optionId: "allow-once", name: "Yes", kind: "allow_once" }],
  };
  const at = run([
    ["permission", card],
    ["permission", card],
  ]);
  expect(at.items.slice(1)).toEqual([
    {
      kind: "tool",
      id: "t3",
      title: "commit",
      status: "pending",
      ask: { request: "3", input: { venue: "alpaca" }, acts: { stage: "Paper", on: [["venue", "alpaca"]] }, options: card.options as never, picked: null },
    },
  ]);
});

test("a closed session ends the chat", () => {
  expect(
    run([
      ["done", { stopReason: "end_turn" }],
      ["closed", {}],
    ]),
  ).toMatchObject({ busy: false, ended: true });
});

test("a moved frame lands the panel on the desk's new chat only while it is live on the chat that moved", () => {
  const to = { session: "s2", agent: "codex", edit: null, images: true, config: [] };
  const on = (session: string): Phase => ({ at: "live", agent: "claude", session, edit: null, images: true, config: [] });
  expect(follow(on("s1"), "s1", to)).toEqual({ at: "live", agent: "codex", session: "s2", edit: null, images: true, config: [] });
  expect(follow(on("s3"), "s1", to)).toEqual(on("s3"));
  const starting: Phase = { at: "starting", agent: "claude" };
  expect(follow(starting, "s1", to)).toBe(starting);
});

test("a reconnected stream's turn state settles a turn whose done it missed, and marks a running one busy", () => {
  const card = { request: "4", toolCall: { title: "mcp__taji__read" }, options: [] };
  const missed = run([
    ["permission", card],
    ["turn", { busy: false, done: { stopReason: "end_turn" } }],
  ]);
  expect(missed.busy).toBe(false);
  expect(missed.items[1]).toMatchObject({ kind: "tool", ask: { picked: "cancelled" } });
  expect(run([["turn", { busy: true, done: null }]], EMPTY).busy).toBe(true);
  expect(run([["turn", { busy: false, done: null }]], EMPTY)).toEqual(EMPTY);
});

test("a card the kernel no longer holds is retired with a sentence", () => {
  const card = { request: "5", toolCall: { title: "mcp__taji__read" }, options: [] };
  const at = retired(run([["permission", card]]), "5", "The agent has quit.");
  expect(at.items.slice(1)).toMatchObject([
    { kind: "tool", ask: { picked: "cancelled" } },
    { kind: "note", text: "The agent has quit.", error: true },
  ]);
});

test("an order allowed after its session ended reads declined, and why", () => {
  const card = { request: "5", toolCall: { title: "mcp__taji__order" }, options: [{ optionId: "no", kind: "reject_once", name: "Deny" }] };
  const missed = "Regular hours ended before this was allowed; nothing was sent";
  for (const [option, picked] of [["no", "no"], [null, "cancelled"]] as const)
    expect(run([["permission", card], ["answered", { request: "5", option, missed }]]).items.slice(1)).toMatchObject([
      { kind: "tool", ask: { picked } },
      { kind: "note", text: missed, error: true },
    ]);
});

test("an answer that comes back 404 after the card was allowed leaves it allowed", () => {
  const allowed = run([["permission", card], ["answered", { request: "1", option: "allow" }]]);
  expect(retired(allowed, "1", "This request is no longer waiting.")).toBe(allowed);
  expect(allowed.items.find((item) => item.kind === "tool")).toMatchObject({ ask: { picked: "allow" } });
});

const choice = (...names: string[]) => names.map((name) => ({ const: name, title: name }));
const question = {
  request: "7",
  message: "Which?",
  toolCallId: "t9",
  requestedSchema: {
    type: "object",
    properties: {
      question_0: { type: "string", title: "Symbol", description: "Which symbol?", oneOf: choice("SPY", "QQQ") },
      question_0_custom: { type: "string", title: "Other" },
      question_1: { type: "string", title: "Why" },
      question_2: { type: "array", title: "Frames", items: { anyOf: choice("1D", "1W") } },
    },
  },
};
const approval = (at: Transcript) => (messages(at, "claude").at(-1)!.content as unknown as { approval: unknown }[])[0]!.approval;
const toolCall = update({ sessionUpdate: "tool_call", toolCallId: "t9", title: "AskUserQuestion", status: "in_progress" });

test("a question folds into its tool call, else a row titled by its message, and reads as questions", () => {
  const into = run([["update", toolCall], ["question", question], ["question", question]]);
  expect(into.items.length).toBe(2);
  expect(tool(into)).toMatchObject({ id: "t9", title: "AskUserQuestion", ask: { request: "7", options: [], picked: null } });
  expect(run([["question", { ...question, toolCallId: undefined }]]).items[1]).toMatchObject({ kind: "tool", id: "7", title: "Which?" });
  expect(approval(into)).toEqual({
    id: "7",
    display: "questions",
    dismissible: true,
    questions: [
      { id: "question_0", prompt: "Which symbol?", header: "Symbol", options: [{ id: "SPY", label: "SPY" }, { id: "QQQ", label: "QQQ" }], allowFreeform: true },
      { id: "question_1", prompt: "Which?", header: "Why" },
      { id: "question_2", prompt: "Which?", header: "Frames", options: [{ id: "1D", label: "1D" }, { id: "1W", label: "1W" }], multiple: true },
    ],
  });
  expect(messages(into, "claude").at(-1)?.status).toEqual({ type: "requires-action", reason: "interrupt" });
  expect(tool(fold(into, "answered", { request: "7", action: "accept" })).ask?.picked).toBe("accept");
  expect(approval(fold(into, "answered", { request: "7", action: "decline" }))).toMatchObject({ approved: false });
  expect(tool(fold(into, "answered", { request: "7" })).ask?.picked).toBe("cancelled");
});

test("the kit's answers go back into the form's content", () => {
  const form = tool(run([["update", toolCall], ["question", question]])).ask!.form!;
  expect(contentOf(form, { question_0: { optionIds: ["QQQ"] }, question_1: { text: "trend" }, question_2: { optionIds: ["1D", "1W"] } })).toEqual({
    question_0: "QQQ",
    question_1: "trend",
    question_2: ["1D", "1W"],
  });
  expect(contentOf(form, { question_0: { text: "IWM" } })).toEqual({ question_0_custom: "IWM" });
});

test("questions follow the form's required order, the rest in natural order, each note beside its question", () => {
  const plain = (title: string) => ({ type: "string", title });
  const codex = {
    ...question,
    requestedSchema: {
      properties: { why: { ...plain("Why"), oneOf: choice("Trend") }, why_note: plain("Note"), symbol: { ...plain("Symbol"), oneOf: choice("SPY") }, symbol_note: plain("Note") },
      required: ["symbol", "why"],
    },
  };
  const ids = (at: Transcript) => (approval(at) as { questions: { id: string; allowFreeform?: boolean }[] }).questions.map((one) => [one.id, one.allowFreeform ?? false]);
  expect(ids(run([["question", codex]]))).toEqual([["symbol", true], ["why", true]]);
  const form = tool(run([["question", codex]])).ask!.form!;
  expect(contentOf(form, { symbol: { optionIds: ["SPY"], text: "or QQQ" } })).toEqual({ symbol: "SPY", symbol_note: "or QQQ" });
  const claude = { ...question, requestedSchema: { properties: { question_10: plain("Ten"), question_2: plain("Two"), question_2_custom: plain("Other"), question_1: plain("One") } } };
  expect(ids(run([["question", claude]]))).toEqual([["question_1", false], ["question_2", false], ["question_2_custom", false], ["question_10", false]]);
});

const planCard = (title: string, plan: string, options: object[]) => ({ request: "8", toolCall: { toolCallId: "p1", title, kind: "switch_mode", rawInput: { plan } }, acts: null, options });
const exitPlan = [
  { optionId: "exit-plan-default", name: "Yes, manually approve edits", kind: "allow_once" },
  { optionId: "exit-plan-auto", name: "Yes, and use auto mode", kind: "allow_always" },
  { optionId: "reject", name: "No, keep planning", kind: "reject_once" },
];

test("a plan card is its own part, never a tool row: its question, the plan unless said, the agent's choices, then the pick", () => {
  const at = run([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "p1", title: "Approve Plan", kind: "switch_mode", status: "pending", _meta: { claudeCode: { toolName: "ExitPlanMode" } } })],
    ["permission", planCard("Approve Plan", "## Plan\n1. Write plan.txt", exitPlan)],
  ]);
  const parts = () => messages(at, "claude").at(-1)!.content as unknown as { type: string; data: unknown }[];
  expect(parts()).toEqual([{ type: "data-plan-approval", data: { question: "Approve Plan", text: "## Plan\n1. Write plan.txt", request: "8", options: exitPlan, picked: null } }]);
  expect(messages(at, "claude").at(-1)?.status).toEqual({ type: "requires-action", reason: "interrupt" });
  const approved = fold(at, "answered", { request: "8", option: "exit-plan-default" });
  expect((messages(approved, "claude").at(-1)!.content as unknown as { data: { picked: unknown } }[])[0]!.data.picked).toEqual(exitPlan[0]);
  const codex = [
    { optionId: "implement_plan", name: "Yes, implement this plan", kind: "allow_once" },
    { optionId: "revise_plan", name: "No, and tell Codex what to do differently", kind: "reject_once" },
  ];
  const said = run([
    ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Here is the plan:\n\n1. Write plan.txt\n" } })],
    ["permission", planCard("Implement this plan?", "1. Write plan.txt", codex)],
  ]);
  expect((messages(said, "claude").at(-1)!.content as unknown as { type: string; data?: { question: string; text: string | null } }[]).at(-1)).toMatchObject({
    type: "data-plan-approval",
    data: { question: "Implement this plan?", text: null },
  });
});

test("starts run one at a time and only the last pick lands, its result the only one kept", async () => {
  const pick = lastPick();
  const ran: string[] = [];
  let release!: () => void;
  const gate = new Promise<void>((open) => (release = open));
  const start = (agent: string, held: boolean) =>
    pick(async () => {
      ran.push(agent);
      if (held) await gate;
      return agent;
    });
  const first = start("first", true);
  await until(() => ran.length > 0);
  const landed = Promise.all([first, start("second", false), start("third", false)]);
  release();
  await landed;
  expect(ran).toEqual(["first", "third"]);
  expect(await landed).toEqual([null, null, "third"]);
});

const chunk = (text: string): [string, unknown] => ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text } })];
const row = (frame: object) => messages(run([["update", update({ toolCallId: "t9", ...frame })]]), "claude").at(-1)!.content.at(-1) as unknown as { artifact?: Artifact };
const posts = (route: string, body: object = {}) => row({ sessionUpdate: "tool_call", title: "mcp__taji__call", status: "in_progress", rawInput: { route, body } }).artifact?.work;

test("a Taji call says the work its route does, running then done, and never \"call\"", () => {
  expect(posts("verb/plugins/gap-scanner/write", { files: {} })).toEqual({ now: "Building Gap scanner", done: "Built Gap scanner" });
  expect(posts("verb/desk/d1/chart/1/set_symbol", { symbol: "AAPL" })?.now).toBe("Changing the symbol");
  expect(row({ sessionUpdate: "tool_call", title: "mcp__taji__read", status: "in_progress", rawInput: { route: "get/bars?symbol=SPY" } }).artifact?.work).toEqual({ now: "Reading bars", done: "Read bars" });
  // The route comes with a later update: until then the tool's own words.
  expect(row({ sessionUpdate: "tool_call", title: "mcp__taji__call", status: "pending" }).artifact?.work?.now).toBe("Working in Taji");
  expect(row({ sessionUpdate: "tool_call", title: "Bash", status: "pending" }).artifact).toBeUndefined();
});

test("an account's call is only asked for: its words never say an order was placed", () => {
  expect(posts("verb/trading/paper/orders/place")).toEqual({ now: "Asking to place an order", done: "Asked to place an order" });
  expect(posts("verb/trading/paper/orders/018f2a11-0000/cancel")?.done).toBe("Asked to cancel an order");
});

for (const [route, body, now, done] of [
  ["verb/trading/paper/positions/SPY261016P00500000/exercise", { action: "exercise" }, "Asking to exercise an option", "Asked to exercise an option"],
  ["verb/trading/paper/positions/SPY261016P00500000/exercise", { action: "do_not_exercise" }, "Asking not to exercise an option", "Asked not to exercise an option"],
  ["verb/data/cache/set", { id: "h1", target_from: "2026-01-02", dry_run: true }, "Checking what keeping more data takes", "Checked what keeping more data takes"],
  ["verb/desks/new", { name: "Gaps", dry: true }, "Checking a new desk", "Checked a new desk"],
] as const)
  test(`an act its body turns around says what it then is: ${route} ${JSON.stringify(body)}`, () => {
    expect(posts(route, body)).toEqual({ now, done });
  });

test("every route Taji serves reads as work, none of them a call", () => {
  const routes = Object.keys(wire.paths).map((path) => path.slice(1).replace("{pane}", "1").replace(/\{[^}]+\}/g, "018f2a11-0000"));
  expect(routes.length).toBeGreaterThan(100);
  for (const route of routes) {
    const work = workOf("call", { route })!;
    for (const words of [work.now, work.done]) {
      expect([route, words]).toEqual([route, expect.stringMatching(/^[A-Z][a-z]+( \S+)+$/)]);
      expect([route, words]).toEqual([route, expect.not.stringMatching(/\bcalls?\b|undefined/i)]);
    }
  }
});

test("a running command draws the end of its output so far, and its result once it ends", () => {
  const shell: [string, unknown] = ["update", update({ sessionUpdate: "tool_call", toolCallId: "t9", title: "Shell", status: "in_progress", rawInput: { command: "make" } })];
  const delta = (data: string): [string, unknown] => ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "t9", _meta: { terminal_output_delta: { data } } })];
  const part = (...frames: [string, unknown][]) => messages(run([shell, ...frames]), "codex").at(-1)!.content.at(-1) as unknown as { artifact?: Artifact; result?: Output };
  expect(part(delta("compiling\n"), delta("linking\n"))).toMatchObject({ artifact: { running: { command: "make", console: "compiling\nlinking\n" } } });
  expect(part(delta("x".repeat(9000)), delta("\nlast"))!.artifact!.running!.console).toMatch(/^x{4091}\nlast$/);
  const ended = part(delta("linking\n"), ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "t9", status: "completed" })]);
  expect(ended.artifact).toBeUndefined();
  expect(ended.result).toMatchObject({ console: "linking\n" });
});

test("a token leaves every message but its own as it was, the unchanged parts of its own too", () => {
  const tool: [string, unknown] = ["update", update({ sessionUpdate: "tool_call", toolCallId: "t9", title: "mcp__taji__read", status: "completed", rawInput: { route: "get/bars" } })];
  const was = run([chunk("SPY"), ["done", { stopReason: "end_turn" }], ["prompt", { text: "And the trend?" }], tool, chunk("Up")]);
  const now = fold(was, ...chunk(" today"));
  const [before, after] = [messages(was, "claude"), messages(now, "claude")];
  expect(after.map((message, n) => message === before[n])).toEqual([true, true, true, false]);
  expect(after[3]!.content[0]).toBe(before[3]!.content[0] as never);
  expect(after[3]!.content.at(-1)).toEqual({ type: "text", text: "Up today" });
  expect(messages(now, "claude").every((message, n) => message === after[n])).toBe(true);
});

const roles = (at: Transcript) => messages(at, "claude").map((message) => [message.role, (message.metadata?.custom as { pending?: true } | undefined)?.pending ?? false]);

test("a sent question is the last message until its frame takes its place", () => {
  const was = run([chunk("SPY."), ["done", { stopReason: "end_turn" }]]);
  const sent = pend(was, 1, "And the trend?", [], []);
  expect(roles(sent)).toEqual([["user", false], ["assistant", false], ["user", true]]);
  expect(messages(sent, "claude")[1]).toBe(messages(was, "claude")[1]!);
  const framed = fold(taken(sent, 1), "prompt", { text: "And the trend?" });
  expect(framed.pending).toEqual([]);
  expect(roles(framed)).toEqual([["user", false], ["assistant", false], ["user", false]]);
  expect(messages(framed, "claude")[2]!.id).toBe(messages(sent, "claude")[2]!.id!);
  // Two of the same words are two questions: each frame takes one.
  expect(fold(pend(sent, 2, "And the trend?", [], []), "prompt", { text: "And the trend?" }).pending?.map((one) => one.id)).toEqual([2]);
  expect(roles(unpend(sent, 1))).toEqual(roles(was));
});

test("a question sent into a running turn waits inside it, a queued one in the queue alone, an edited one over what it asks again", () => {
  const busy = run([chunk("SPY")]);
  expect(messages(pend(busy, 1, "also AAPL", [], []), "claude").at(-1)!.content.at(-1)).toEqual({ type: "data-steer", data: { text: "also AAPL", mentions: [], images: [], pending: true } } as never);
  const queued = pend(busy, 1, "then QQQ", [], [], { next: true });
  expect(messages(queued, "claude")).toEqual(messages(busy, "claude"));
  expect(fold(queued, "queue", { queue: [{ id: "q1", text: "then QQQ" }] }).pending).toEqual([]);
  const done = run([chunk("SPY"), ["done", { stopReason: "end_turn" }], ["prompt", { text: "Why?" }], chunk("Because"), ["done", { stopReason: "end_turn" }]]);
  expect(messages(pend(done, 1, "Why now?", [], [], { from: 2 }), "claude").map((message) => message.content)).toEqual([[{ type: "text", text: "What symbol?" }], [{ type: "text", text: "SPY" }], [{ type: "text", text: "Why now?" }]]);
});

test("a replay takes the place of the whole transcript but a question it does not hold yet", () => {
  const was = pend(run([chunk("SPY")]), 1, "And the trend?", [], []);
  const whole = run([chunk("SPY, on 1D")]);
  expect(replayed(was, whole)).toEqual({ ...whole, pending: was.pending! });
  expect(replayed(was, fold(whole, "prompt", { text: "And the trend?" })).pending).toEqual([]);
  // Answered 200, its frame went out: a replay without it is the kernel's word.
  expect(replayed(taken(was, 1), whole).pending ?? []).toEqual([]);
});

test("token counts read as the panels show them", () => {
  expect([tokens(812), tokens(41000), tokens(355256), tokens(1000000), tokens(1250000)]).toEqual(["812", "41k", "355k", "1M", "1.3M"]);
});

test("a question's mentions are its chips, sent or replayed, and never its words", () => {
  const chart = { uri: "taji://desk/d1/chart/1/view", name: "SPY" };
  const sent = fold(EMPTY, "prompt", { text: "Trend?", mentions: [chart] });
  expect(sent.items).toEqual([{ kind: "user", text: "Trend?", mentions: [chart] }]);
  expect(messages(sent, "claude")[0]!.metadata).toEqual({ custom: { mentions: [chart] } });
  const user = (text: string) => ["update", update({ sessionUpdate: "user_message_chunk", content: { type: "text", text } })] as [string, unknown];
  const replayed = run([user("Trend?"), user(chart.uri), user(`\n<context ref="${chart.uri}">\n{"symbol":"SPY"}\n</context>`)], EMPTY);
  expect(replayed.items).toEqual([{ kind: "user", text: "Trend?", mentions: [{ uri: chart.uri, name: "desk/d1/chart/1/view" }] }]);
  expect(fold(EMPTY, "prompt", { text: "No chips" }).items).toEqual([{ kind: "user", text: "No chips" }]);
});

test("a question's place is its index among the user's messages, as agent/edit counts them", () => {
  const answer = ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "a" } })] as [string, unknown];
  const thread = messages(run([answer, ["done", {}], ["prompt", { text: "two" }], ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "b" } })]]), "claude");
  expect(thread.map((message) => message.role)).toEqual(["user", "assistant", "user", "assistant"]);
  expect(questionAt(thread, thread[2]!.id!)).toBe(1);
  expect(questionAt(thread, thread[0]!.id!)).toBe(0);
  expect(questionAt(thread, "nope")).toBe(-1);
});

test("a refused agent verb says the kernel's reason, else its code, and never words 2xx as a refusal", () => {
  expect(said({ error: "login", reason: "Sign in to Claude Code in a terminal, then start again." }, 401)).toBe("Sign in to Claude Code in a terminal, then start again.");
  expect(said({ error: "no_chat", reason: "" }, 404)).toBe("no_chat");
  expect(said(null, 500)).toBe("The agent refused (500).");
  expect(said({}, 200)).not.toContain("refused");
  expect(said({}, 200)).not.toContain("200");
  expect(said(null, 204)).not.toContain("refused");
});

// Frames as the pinned adapters send them to a client like Taji's (no AIR, no terminal, no `_meta.terminal_output`):
// Claude `@agentclientprotocol/claude-agent-acp@0.119.2` dist/, Codex `codex-acp` v2.18.0 src/.
const toolOf = (frames: [string, unknown][]) => tool(run(frames));
const part = (at: Transcript) => messages(at, "claude").at(-1)!.content as unknown as Record<string, unknown>[];

test("a Codex shell command's streamed output and exit code are its console", () => {
  // CommandReporter.ts:143-154 the start; AcpToolCallRenderer.ts:96-101 and ClientCapabilities.ts:107-110 each chunk as
  // `_meta.terminal_output_delta`; AcpToolCallRenderer.ts:43 the end's `terminal_exit`.
  const shell = toolOf([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "c1", kind: "execute", title: "ls -1", status: "in_progress", rawInput: { command: "/bin/zsh -lc 'ls -1'", cwd: "/w" }, content: [{ type: "terminal", terminalId: "c1" }], _meta: { terminal_info: { cwd: "/w", terminal_id: "c1" } } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "c1", _meta: { terminal_output_delta: { data: "a.txt\n", terminal_id: "c1" } } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "c1", _meta: { terminal_output_delta: { data: "b.txt\n", terminal_id: "c1" } } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "c1", status: "completed", _meta: { terminal_exit: { exit_code: 0, signal: null, terminal_id: "c1" } } })],
  ]);
  expect(shell).toMatchObject({ title: "ls -1", toolKind: "execute", status: "completed", output: "a.txt\nb.txt\n", exit: 0 });
  // The `terminal` content names a terminal Taji never created: nothing of it is drawn.
  expect(output(shell)).toEqual({ console: "a.txt\nb.txt\n", exit: 0, command: "/bin/zsh -lc 'ls -1'" });
  // AcpToolCallRenderer.ts:35-41: where the chunks missed part of it, the end carries the whole output as text.
  const whole = toolOf([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "c2", kind: "execute", title: "make", status: "in_progress", content: [{ type: "terminal", terminalId: "c2" }] })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "c2", _meta: { terminal_output_delta: { data: "two\n", terminal_id: "c2" } } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "c2", status: "completed", content: [{ type: "content", content: { type: "text", text: "one\ntwo\n" } }], _meta: { terminal_exit: { exit_code: 0, signal: null, terminal_id: "c2" } } })],
  ]);
  expect(output(whole)).toEqual({ console: "one\ntwo\n", exit: 0 });
});

test("Claude's command output without the terminal capability is a console fence, under its command", () => {
  // tool-calls/renderer.js:295-307, its fence longer than any the output holds (tool-calls/content.js:164-172).
  for (const [text, console] of [
    ["```console\na.txt\nb.txt\n```", "a.txt\nb.txt"],
    ["````console\n# Notes\n```\nls\n```\n````", "# Notes\n```\nls\n```"],
  ]) {
    const bash = toolOf([
      ["update", update({ sessionUpdate: "tool_call", toolCallId: "b1", kind: "execute", title: "ls", status: "pending", _meta: { claudeCode: { toolName: "Bash" } } })],
      ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "b1", rawInput: { command: "ls", description: "List files" } })],
      ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "b1", status: "completed", content: [{ type: "content", content: { type: "text", text } }] })],
    ]);
    expect(output(bash)).toEqual({ console, command: "ls" });
  }
});

test("a patch is a diff per hunk, a new file all added, drawn from its card on and its input's JSON not drawn", () => {
  // FileChangeReporter.ts:152-155 an update's hunk, :116-122 an added file (`oldText: null`); codex-acp's card names no input (:63-71).
  const named = run([
    [
      "update",
      update({
        sessionUpdate: "tool_call",
        toolCallId: "p1",
        title: "Editing files",
        kind: "edit",
        status: "in_progress",
        content: [
          { type: "diff", oldText: "a\nb\nc\n", newText: "a\nB\nc\n", path: "/w/x.py", _meta: { kind: "update" } },
          { type: "diff", oldText: null, newText: "new\n", path: "/w/y.py", _meta: { kind: "add" } },
        ],
      }),
    ],
    ["permission", { request: "9", toolCall: { toolCallId: "p1", title: "Edit files", rawInput: {} }, options }],
  ]);
  const diffs = [
    {
      path: "/w/x.py",
      lines: [
        { kind: "context", text: "a" },
        { kind: "removed", text: "b" },
        { kind: "added", text: "B" },
        { kind: "context", text: "c" },
      ],
    },
    { path: "/w/y.py", lines: [{ kind: "added", text: "new" }] },
  ];
  expect(part(named)[0]).toMatchObject({ argsText: "", artifact: { diffs } });
  expect(part(named)[0]!.result).toBeUndefined();
  const done = fold(named, "update", update({ sessionUpdate: "tool_call_update", toolCallId: "p1", status: "completed" }));
  expect(part(done)[0]).toMatchObject({ argsText: "", artifact: { diffs }, result: {} });
  // A card with no diff and an input still shows its JSON; one with no input shows none.
  expect(part(run([["permission", card]]))[0]!.argsText).toBe(JSON.stringify({ price: 200 }, null, 2));
  expect(part(run([["permission", { ...card, toolCall: { ...card.toolCall, rawInput: {} } }]]))[0]!.argsText).toBe("");
  expect(diffLines("", "")).toEqual([]);
});

test("a tool's diffs are computed once, however many chunks re-fold the transcript", () => {
  const edit = run([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "p1", title: "Editing files", kind: "edit", status: "in_progress", content: [{ type: "diff", oldText: "a\nb\n", newText: "a\nB\n", path: "/w/x.py" }] })],
  ]);
  const diffs = () => (part(edit)[0] as unknown as { artifact: { diffs: unknown } }).artifact.diffs;
  const first = diffs();
  expect(diffs()).toBe(first);
  // Another item's chunk and the same call's output delta rebuild the transcript; its content is unchanged.
  const chunk = fold(edit, "update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "x" } }));
  const delta = fold(chunk, "update", update({ sessionUpdate: "tool_call_update", toolCallId: "p1", _meta: { terminal_output_delta: { data: "o" } } }));
  expect((part(delta)[0] as unknown as { artifact: { diffs: unknown } }).artifact.diffs).toBe(first);
  // New content is a new diff.
  const edited = fold(delta, "update", update({ sessionUpdate: "tool_call_update", toolCallId: "p1", content: [{ type: "diff", oldText: "a\n", newText: "b\n", path: "/w/x.py" }] }));
  expect((part(edited)[0] as unknown as { artifact: { diffs: unknown } }).artifact.diffs).not.toBe(first);
});

test("a Taji tool's text result is its text, Codex's in rawOutput and Claude's in its content", () => {
  // Codex McpToolReporter.ts:9 and :35 (`rawOutput = {result, error}`, no content), AcpToolCallRenderer.ts:24.
  const codex = toolOf([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "m1", kind: "execute", title: "taji: read", status: "in_progress", rawInput: { server: "taji", tool: "read", arguments: { path: "desk" } }, _meta: { is_mcp_tool_call: true } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "m1", status: "completed", rawOutput: { result: { content: [{ type: "text", text: '{"symbol":"SPY"}' }] }, error: null } })],
  ]);
  expect(codex.title).toBe("read");
  expect(output(codex)).toEqual({ text: '{"symbol":"SPY"}' });
  // Claude tool-calls/content.js:60-92 the content, tool-calls/renderer.js:342-345 the MCP blocks again as rawOutput.
  const claude = toolOf([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "m2", title: "taji: read", status: "pending", locations: [{ path: "/w" }], _meta: { claudeCode: { toolName: "mcp__taji__read" } } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "m2", status: "completed", content: [{ type: "content", content: { type: "text", text: "SPY" } }], rawOutput: [{ type: "text", text: "SPY" }] })],
  ]);
  expect(claude.locations).toEqual([{ path: "/w" }]);
  expect(output(claude)).toEqual({ text: "SPY" });
  const failed = run([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "m3", title: "taji: read", status: "in_progress" })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "m3", status: "failed", rawOutput: { result: null, error: { message: "No such node." } } })],
  ]);
  expect(part(failed)).toMatchObject([{ result: { text: "No such node." }, isError: true }]);
  // A raw output with no text in it is compact JSON.
  expect(output({ ...tool(failed), rawOutput: { rows: 2, ok: true } })).toEqual({ text: '{"rows":2,"ok":true}' });
});

test("an image chunk is an image part", () => {
  // sdk-to-acp.js:209-218: base64 `data` and `mimeType`, or a `uri`.
  const at = run([
    ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "image", data: "iVBOR", mimeType: "image/png" } })],
    ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "image", data: "", mimeType: "", uri: "https://x/y.png" } })],
  ]);
  expect(part(at)).toEqual([
    { type: "data-image", data: { src: "data:image/png;base64,iVBOR" } },
    { type: "data-image", data: { src: "https://x/y.png" } },
  ]);
});

test("a notice is a note drawn as a notice, and does not end the turn", () => {
  // session-notices.js:11-18 (sent once the client advertises `session.notices`, :7-10).
  const at = run([["update", update({ sessionUpdate: "notice", severity: "warning", title: "Auto mode unavailable", description: "This chat asks before each tool." })]]);
  expect(at.items.at(-1)).toEqual({ kind: "note", text: "Auto mode unavailable", severity: "warning", description: "This chat asks before each tool." });
  expect(part(at)).toEqual([{ type: "data-notice", data: { severity: "warning", title: "Auto mode unavailable", description: "This chat asks before each tool." } }]);
  expect(messages(at, "claude").at(-1)!.status).toEqual({ type: "running" });
});

test("a refusal, a cut-off answer and a step limit end the turn incomplete, in the user's words", () => {
  // ACP StopReason (schema v1): refusal, max_tokens, max_turn_requests, sent as the prompt's result (`done`).
  for (const [stopReason, reason] of [
    ["refusal", "content-filter"],
    ["max_tokens", "length"],
    ["max_turn_requests", "other"],
  ] as const) {
    const at = run([
      ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Part" } })],
      ["done", { stopReason }],
    ]);
    const last = messages(at, "claude").at(-1)!;
    const words = (at.items.at(-1) as { text: string }).text;
    expect(last.status).toEqual({ type: "incomplete", reason, error: words });
    expect(part(at).at(-1)).toEqual({ type: "data-notice", data: { severity: "warning", title: words } });
  }
  expect(run([["done", { stopReason: "end_turn" }]]).items.at(-1)).toEqual({ kind: "user", text: "What symbol?" });
});

test("a reopened chat's replayed tool calls fold as the live ones did", () => {
  // CommandReporter.ts:129-134: history sends the start then the end, its whole output in one chunk (AcpToolCallRenderer.ts:37-38).
  const frames: [string, unknown][] = [
    ["update", update({ sessionUpdate: "user_message_chunk", content: { type: "text", text: "List" } })],
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "c1", kind: "execute", title: "ls", status: "completed", content: [{ type: "terminal", terminalId: "c1" }] })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "c1", status: "completed", _meta: { terminal_output_delta: { data: "a.txt\n", terminal_id: "c1" }, terminal_exit: { exit_code: 2, signal: null, terminal_id: "c1" } } })],
  ];
  expect(part(run(frames, EMPTY))).toMatchObject([{ type: "tool-call", toolName: "ls", result: { console: "a.txt\n", exit: 2 } }]);
});

// Claude Code's to-do list as a `plan` update, sent whole each time (claude-agent-acp plans.js:26-28).
const plan = (...statuses: string[]) => update({ sessionUpdate: "plan", entries: statuses.map((status, n) => ({ content: `Step ${n + 1}`, status, priority: "medium" })) });

test("a plan folds to one item; a second in the turn replaces it in place, and an empty one removes it", () => {
  const first = run([["update", plan("in_progress", "pending", "pending")]]);
  expect(first.items[1]).toEqual({ kind: "plan", entries: [
    { content: "Step 1", status: "in_progress", priority: "medium" },
    { content: "Step 2", status: "pending", priority: "medium" },
    { content: "Step 3", status: "pending", priority: "medium" },
  ] });
  const second = run([
    ["update", plan("in_progress", "pending", "pending")],
    ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Reading bars." } })],
    ["update", plan("completed", "in_progress", "pending")],
  ]);
  expect(second.items.map((item) => item.kind)).toEqual(["user", "plan", "message"]);
  expect(second.items[1]).toMatchObject({ entries: [{ status: "completed" }, { status: "in_progress" }, { status: "pending" }] });
  expect(messages(second, "claude")[1]!.content[0]).toEqual({ type: "data-plan", data: { entries: (second.items[1] as { entries: unknown }).entries } });
  expect(run([["update", plan("pending")], ["update", plan()]]).items).toEqual([{ kind: "user", text: "What symbol?" }]);
  // A steer joins the running turn, so the plan it follows is replaced, not doubled.
  const steered = run([["update", plan("pending")], ["prompt", { text: "also AAPL", steer: true }], ["update", plan("completed")]]);
  expect(steered.items.filter((item) => item.kind === "plan")).toHaveLength(1);
});

test("a later turn's plan is its own; Codex's update_plan folds the same", () => {
  const at = run([
    ["update", plan("completed")],
    ["done", { stopReason: "end_turn" }],
    ["prompt", { text: "Next?" }],
    // codex-acp sends `turn/plan/updated` as the same ACP `plan` update (CodexPlanStream.ts:22).
    ["update", plan("pending", "pending")],
  ]);
  expect(at.items.map((item) => item.kind)).toEqual(["user", "plan", "user", "plan"]);
});

test("the agent's commands, a steer, images sent and replayed, and the kernel's queue fold in", () => {
  const png = { mimeType: "image/png", data: "AAAA" };
  const at = run([
    ["update", update({ sessionUpdate: "available_commands_update", availableCommands: [{ name: "review", description: "Review changes", input: null }] })],
    ["prompt", { text: "Also end with BANANA.", mentions: [], images: [png], steer: true }],
    ["queue", { queue: [{ id: "q1", text: "Then QUEUED.", mentions: [], images: [] }] }],
  ]);
  expect(at.commands).toEqual([{ name: "review", description: "Review changes", input: null }]);
  expect(at.items[1]).toEqual({ kind: "user", text: "Also end with BANANA.", images: ["data:image/png;base64,AAAA"], steer: true });
  expect(at.queue).toEqual([{ id: "q1", text: "Then QUEUED.", mentions: [], images: [] }]);
  // A steer is drawn inside the turn it landed in, and counted as a question as the kernel's edit counts them.
  const thread = messages(fold(fold(EMPTY, "prompt", { text: "Trend?" }), "prompt", { text: "Also end with BANANA.", images: [png], steer: true }), "claude");
  expect(thread.map((message) => message.role)).toEqual(["user", "assistant"]);
  expect(thread[1]!.content).toEqual([{ type: "data-steer", data: { text: "Also end with BANANA.", mentions: [], images: ["data:image/png;base64,AAAA"] } }]);
  const after = messages(fold(at, "prompt", { text: "Next." }), "claude");
  expect(questionAt(after, after.at(-1)!.id!)).toBe(2);
  // An image sent alone is a bubble of its image, no empty text.
  expect(messages(fold(EMPTY, "prompt", { text: "", images: [png] }), "claude")[0]).toMatchObject({ role: "user", content: [], attachments: [{ id: "m0.0" }] });
  // A reopened chat's question replays its image as a chunk of its own.
  const replayed = run(
    [
      ["update", update({ sessionUpdate: "user_message_chunk", content: { type: "text", text: "Which number?" } })],
      ["update", update({ sessionUpdate: "user_message_chunk", content: { type: "image", ...png } })],
    ],
    EMPTY,
  );
  expect(replayed.items).toEqual([{ kind: "user", text: "Which number?", images: ["data:image/png;base64,AAAA"] }]);
  expect(fold(at, "queue", { queue: [] }).queue).toEqual([]);
});

// The frames, the kernel's `at` stamps added.
const spawn = (child: string, at: number, fields: object) => ({ sessionId: "s", at, update: { sessionUpdate: "subagent_update", sessionId: child, ...fields } });
const between = (from: string, to: string, text: string, on: string) => ({
  sessionId: on,
  update: { sessionUpdate: "session_message", messageId: "toolu_1", senderSessionId: from, recipientSessionId: to, content: [{ type: "text", text }] },
});

test("Claude's subagents fold into the turn's one list: title, type, task, state, times, and the result its message sent back", () => {
  const at = run([
    ["update", spawn("a1", 1000, { title: "Reply ALPHA", description: "general-purpose", capabilities: { cancel: {} }, state: { state: "running" } })],
    ["update", between("s", "a1", "Reply with the single word ALPHA.", "s")],
    ["update", spawn("b1", 1200, { title: "Reply BETA", description: "Explore", capabilities: { cancel: {} }, state: { state: "running" } })],
    // The child's own options and its copy of the messages are its own.
    ["update", { sessionId: "a1", update: { sessionUpdate: "config_option_update", configOptions: [] } }],
    ["update", between("a1", "s", "ALPHA", "a1")],
    ["update", between("a1", "s", "ALPHA", "s")],
    ["update", spawn("a1", 4000, { state: { state: "idle", stopReason: "end_turn" } })],
    ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "ALPHA and" } })],
  ]);
  expect(at.items).toEqual([
    { kind: "user", text: "What symbol?" },
    {
      kind: "subagents",
      agents: [
        { id: "a1", title: "Reply ALPHA", role: "general-purpose", task: "Reply with the single word ALPHA.", state: "done", result: "ALPHA", started: 1000, ended: 4000, cancel: true },
        { id: "b1", title: "Reply BETA", role: "Explore", state: "running", result: "", started: 1200, cancel: true },
      ],
    },
    { kind: "message", text: "ALPHA and" },
  ]);
  const labels = (at.items[1] as { agents: Subagent[] }).agents.map(subagentLabels);
  expect(labels).toEqual([{ label: "Reply ALPHA", meta: "general-purpose" }, { label: "Reply BETA", meta: "Explore" }]);
  // `claude` is its catch-all type; Codex types a child only by the role it assigned, so without one what it was sent leads.
  expect(subagentLabels({ title: "Reply ALPHA", role: "claude", task: "Reply." })).toEqual({ label: "Reply ALPHA", meta: undefined });
  expect(subagentLabels({ title: "Alpha", task: "Reply ALPHA" })).toEqual({ label: "Reply ALPHA", meta: "Alpha" });
  expect(subagentLabels({ role: "explorer", task: "Find the bug" })).toEqual({ label: "Find the bug", meta: "explorer" });
  expect(subagentLabels({ title: "Alpha" })).toEqual({ label: "Alpha", meta: undefined });
  expect(messages(at, "claude").at(-1)?.content).toEqual([{ type: "data-subagents", data: { agents: (at.items[1] as { agents: unknown }).agents } }, { type: "text", text: "ALPHA and" }]);
});

test("Codex's subagents: a name, partial updates, and the child's own words as its result; a failed or stopped one says so", () => {
  const child = "s:subagent:t1";
  const at = run([
    ["update", spawn(child, 10, { title: "Alpha", capabilities: {} })],
    ["update", spawn(child, 11, { state: { state: "running" } })],
    ["update", spawn(child, 12, { capabilities: { cancel: {} } })],
    ["update", { sessionId: child, update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "AL" } } }],
    ["update", { sessionId: child, update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text: "PHA" } } }],
    ["update", { sessionId: child, update: { sessionUpdate: "tool_call", toolCallId: "c9", title: "ls", status: "pending" } }],
    ["update", spawn(child, 2010, { state: { state: "idle", stopReason: "end_turn" } })],
    ["update", spawn(child, 2011, { capabilities: { cancel: null } })],
  ]);
  expect(at.items.slice(1)).toEqual([{ kind: "subagents", agents: [{ id: child, title: "Alpha", state: "done", result: "ALPHA", started: 10, ended: 2010, cancel: false }] }]);
  const ended = (stopReason: string) => run([["update", spawn("x", 1, { state: { state: "running" } })], ["update", spawn("x", 2, { state: { state: "idle", stopReason } })]]);
  expect((ended("error").items[1] as { agents: { state: string }[] }).agents[0]!.state).toBe("failed");
  expect((ended("cancelled").items[1] as { agents: { state: string }[] }).agents[0]!.state).toBe("cancelled");
});

test("a subagent's card is the chat's card, and its call moves on once allowed; a later turn's subagents are its own list", () => {
  const child = "a1";
  const at = run([
    ["update", spawn(child, 1, { title: "Reply ALPHA", description: "general-purpose", state: { state: "running" } })],
    ["update", { sessionId: child, update: { sessionUpdate: "tool_call", toolCallId: "c1", title: "Bash", status: "pending" } }],
    ["permission", { sessionId: child, request: "1", toolCall: { toolCallId: "c1", title: "ls", _meta: { claudeCode: { toolName: "Bash" } } }, options }],
    ["answered", { request: "1", option: "allow" }],
    ["update", { sessionId: child, update: { sessionUpdate: "tool_call_update", toolCallId: "c1", status: "completed" } }],
    ["done", { stopReason: "end_turn" }],
    ["prompt", { text: "Again." }],
    ["update", spawn("a2", 5, { title: "Reply BETA", description: "general-purpose", state: { state: "running" } })],
  ]);
  expect(at.items.map((item) => item.kind)).toEqual(["user", "subagents", "tool", "user", "subagents"]);
  expect(tool(at)).toMatchObject({ id: "c1", title: "Bash", status: "completed", ask: { picked: "allow" } });
});

test("a card's agent always reads Always allow and carries what it grants; several say each on their buttons", () => {
  const always = [
    { optionId: "allow-once", name: "Yes", kind: "allow_once" },
    { optionId: "allow-with-updates", name: "Yes, and don't ask again for npm --version commands", kind: "allow_always" },
    { optionId: "reject", name: "No", kind: "reject_once" },
  ];
  const approval = (opts: object[]) => {
    const part = messages(run([["permission", { ...card, options: opts }]]), "claude").at(-1)?.content as unknown as { approval?: { options: object[] } }[];
    return part.find((one) => one.approval)!.approval!.options;
  };
  expect(approval(always)).toEqual([
    { id: "allow-once", kind: "allow-once", label: "Allow" },
    { id: "allow-with-updates", kind: "allow-always", label: "Always allow", grants: ["don't ask again for npm --version commands"] },
    { id: "reject", kind: "reject-once", label: "Reject" },
  ]);
  const codex = [
    { optionId: "allow_once", name: "Allow", kind: "allow_once" },
    { optionId: "allow_session", name: "Allow for this session", kind: "allow_always" },
    { optionId: "allow_always", name: "Always allow", kind: "allow_always" },
  ];
  expect(approval(codex)).toEqual([
    { id: "allow_once", kind: "allow-once", label: "Allow" },
    { id: "allow_session", kind: "allow-always", label: "Allow for this session" },
    { id: "allow_always", kind: "allow-always", label: "Always allow" },
  ]);
});

test("a Taji tool reads as its own name from each agent", () => {
  expect(["mcp__taji__read", "taji: read", "Run mcp_taji_read", "taji__read", "read"].map(toolName)).toEqual(Array(5).fill("read"));
});

test("Grok's use_tool reads as the Taji tool it calls, from its first update and on its card", () => {
  // grok 1.0.77: the `tool_call` is titled `use_tool`, its update and its card `taji__read`.
  const meta = { "x.ai/tool": { name: "use_tool", kind: "use_tool" } };
  const at = run([["update", update({ sessionUpdate: "tool_call", toolCallId: "g1", title: "use_tool", rawInput: { tool_name: "taji__read", tool_input: { path: "" } }, _meta: meta })]]);
  expect(tool(at).title).toBe("read");
  const carded = run([
    ["permission", { request: "1", toolCall: { toolCallId: "g2", kind: "other", title: "taji__order_place", rawInput: { variant: "UseTool", tool_name: "taji__order_place", tool_input: {} }, _meta: meta }, options }],
  ]);
  expect(tool(carded).title).toBe("order_place");
});

test("Grok's shell output is its console, under its command", () => {
  const shell = toolOf([
    ["update", update({ sessionUpdate: "tool_call", toolCallId: "r1", title: "run_terminal_command", rawInput: { command: "ls", description: "List files" }, _meta: { "x.ai/tool": { name: "run_terminal_command", kind: "execute" } } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "r1", kind: "execute", title: "Execute `ls`", content: [{ type: "content", content: { type: "text", text: "List files" } }], rawInput: { variant: "Bash", command: "ls", description: "List files" } })],
    ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "r1", status: "completed", content: [{ type: "content", content: { type: "text", text: "a.txt\nb.txt\n" } }], rawOutput: { type: "Bash", output: [], output_for_prompt: "exit: 0\na.txt\nb.txt\n", exit_code: 0, command: "ls" } })],
  ]);
  expect(output(shell)).toEqual({ console: "a.txt\nb.txt\n", exit: 0, command: "ls" });
});

test("a Taji verb's tool call names its route, its body and its answer's pane ids, in its own adapter's input shape alone", () => {
  const input = { route: "/verb/desk/d/layout/add_pane", body: { kind: "chain" } };
  const answer = [{ type: "content", content: { type: "text", text: '{"node":"desk/d/layout","pane_ids":[7]}' } }, { type: "content", content: { type: "text", text: "seq: 4" } }];
  const posted = (rawInput: unknown, agent = "claude", content: unknown = answer) =>
    postedOf(toolOf([["update", update({ sessionUpdate: "tool_call", toolCallId: "a", title: "mcp__taji__call", status: "completed", rawInput, content })]]), agent);
  const want = { route: "desk/d/layout/add_pane", body: { kind: "chain" }, panes: [7] };
  expect(posted(input)).toEqual(want);
  expect(posted({ server: "taji", tool: "call", arguments: input }, "codex")).toEqual(want);
  expect(posted({ tool_name: "taji__call", tool_input: input }, "grok")).toEqual(want);
  expect(posted({ providerIdentifier: "taji", toolName: "call", args: input }, "cursor")).toEqual(want);
  // Claude Code's `rawInput` is the model's own arguments: another adapter's shape in it is not that adapter's word.
  expect(posted({ ...input, providerIdentifier: "taji", toolName: "read", args: {} })).toEqual(want);
  expect(posted({ server: "taji", tool: "call", arguments: input })).toBeNull();
  expect(posted({ route: "verb/desk/d/chart/1/set_symbol" }, "claude", [])).toEqual({ route: "desk/d/chart/1/set_symbol", body: {} });
  expect(posted({ route: "read/desk/d/layout" })).toBeNull();
  expect(posted({ command: "ls" })).toBeNull();
});

test("a tool call names the desk's panes its route charts, its body's pane_id and a verb's answered pane_ids, whatever the tool", () => {
  const added = [{ type: "content", content: { type: "text", text: '{"node":"desk/d/layout","pane_ids":[7]}' } }];
  const named = (title: string, rawInput: unknown, desk = "d", agent = "claude", content: unknown = []) =>
    panesNamed(toolOf([["update", update({ sessionUpdate: "tool_call", toolCallId: "a", title, status: "completed", rawInput, content })]]), agent, desk);
  const read = { route: "/read/desk/d/chart/2/indicators" };
  const kind = { route: "verb/desk/d/layout/set_kind", body: { pane_id: 4, kind: "chain" } };
  const add = { route: "verb/desk/d/layout/add_pane", body: { kind: "chain" } };
  expect(named("mcp__taji__read", read)).toEqual([2]);
  expect(named("mcp__taji__commit", kind)).toEqual([4]);
  expect(named("mcp__taji__call", add, "d", "claude", added)).toEqual([7]);
  expect(named("mcp__taji__commit", { route: "verb/desk/d/layout/set_props", body: { pane: 6, props: {} } })).toEqual([6]);
  expect(named("mcp__taji__commit", { route: "verb/desk/d/layout/keep", body: { pane: 6 } })).toEqual([6]);
  expect(named("mcp__taji__read", read, "e")).toEqual([]);
  expect(named("mcp__taji__commit", kind, "e")).toEqual([]);
  expect(named("mcp__taji__call", add, "e", "claude", added)).toEqual([]);
  expect(named("taji.read", { server: "taji", tool: "read", arguments: read }, "d", "codex")).toEqual([2]);
  expect(named("mcp__taji__call", { route: "verb/desk/d/chart/3/focus", body: { pane_id: 3 } }, "d", "claude", [{ type: "content", content: { type: "text", text: '{"pane_ids":[5,3]}' } }])).toEqual([3, 5]);
  expect(named("mcp__taji__read", { route: "read/desk/d/chart/2/indicators", body: { pane_id: 1.5 } }, "d", "claude", added)).toEqual([2]);
});

const LEG = { side: "buy", qty: "100", symbol: "MSFT", effect: null, type: "limit", limit: "410", stop: null, trail: null, offset: null, notional: null } as const;
const ORDER: CardOrder = {
  act: "place",
  account: "schwab_live_0000",
  live: true,
  routed: false,
  legs: [LEG],
  net: null,
  exits: [],
  filled: false,
  tif: "day",
  session: null,
  constraints: [],
  chase: null,
  to: null,
  replaces: [],
  withdraws: null,
  item: null,
  said: null,
};

test("an order card reads the kernel's order, never the body: its acts' order is the artifact's, and no body is parsed", () => {
  const acts = { on: [["route", "verb/trading/orders/equity/place"]], order: ORDER };
  const asking = { request: "1", toolCall: { toolCallId: "o1", title: "mcp__taji__order", rawInput: { route: "verb/trading/orders/equity/place", body: { kind: { Order: { side: "Sell" } } } } }, acts, options };
  expect(part(run([["permission", asking]]))[0]).toMatchObject({ artifact: { acts: { order: ORDER } } });
  const bare = { ...asking, acts: { on: acts.on } };
  expect((part(run([["permission", bare]]))[0]!.artifact as { acts: object }).acts).toEqual({ on: acts.on });
});

test("each order card shape in a trader's words", () => {
  expect(orderWords(ORDER)).toEqual({ what: "Place · Buy 100 MSFT · Limit @ 410.00 · DAY", lines: [], to: "To" });
  const stopLimit = { ...ORDER, legs: [{ ...LEG, side: "sell", qty: "10", symbol: "AAPL", type: "stop_limit", stop: "189", limit: "190" }] } as CardOrder;
  expect(orderWords(stopLimit).what).toBe("Place · Sell 10 AAPL · Stop limit · stop 189.00 · limit 190.00 · DAY");
  const spread: CardOrder = {
    ...ORDER,
    legs: [
      { ...LEG, qty: "1", symbol: "SPY261016P00500000", type: null, limit: null },
      { ...LEG, side: "sell", qty: "1", symbol: "SPY261016P00495000", type: null, limit: null },
    ],
    net: { word: "debit", price: "1.25" },
  };
  expect(orderWords(spread)).toEqual({ what: "Place · Spread · Net 1.25 debit · DAY", lines: ["Buy 1 SPY261016P00500000", "Sell 1 SPY261016P00495000"], to: "To" });
  const bracket = { ...ORDER, exits: [{ qty: "100", take: "420", stop: "400", limit: null }] };
  expect(orderWords(bracket).lines).toEqual(["Exit 100 · take 420.00 · stop 400.00"]);
  expect(orderWords({ ...ORDER, act: "replace", to: { price: "409.5", leg: null, tranche: null } }).lines).toEqual(["Reprice to 409.50"]);
  expect(orderWords({ ...ORDER, act: "replace", to: { price: "395", leg: "stop", tranche: 1 } }).lines).toEqual(["Reprice exit 2 stop to 395.00"]);
  expect(orderWords({ ...ORDER, act: "cancel" }).what).toBe("Cancel · Buy 100 MSFT · Limit @ 410.00 · DAY");
  const close = { ...ORDER, act: "close", legs: [{ ...LEG, side: "sell", type: "market", limit: null }], tif: null } as CardOrder;
  expect(orderWords(close).what).toBe("Close all MSFT · 100 now");
  // Unresolved, the card says the act alone; the kernel's words are its `said`.
  expect(orderWords({ ...ORDER, legs: [], tif: null, said: "no draft is staged to place" })).toEqual({ what: "Place", lines: [], to: "To" });
  expect(orderWords({ ...ORDER, legs: [{ ...LEG, qty: "0", notional: "500", type: "market", limit: null }] }).what).toBe("Place · Buy $500.00 of MSFT · Market · DAY");
});

test("an order card says what else its verb does: the door routing again at send, a filled entry's exits, the order a draft replaces, what a close withdraws first", () => {
  expect(orderWords({ ...ORDER, routed: true }).to).toBe("Taji routes it at send; now to");
  const exits = [
    { ...LEG, side: "sell", limit: "430" },
    { ...LEG, side: "sell", type: "stop", limit: null, stop: "400" },
  ] as CardOrder["legs"];
  expect(orderWords({ ...ORDER, act: "cancel", legs: exits, filled: true, tif: "gtc" })).toEqual({
    what: "Cancel · GTC",
    lines: ["The entry filled; the venue holds its exits", "Sell 100 MSFT · Limit @ 430.00", "Sell 100 MSFT · Stop @ 400.00"],
    to: "To",
  });
  const replace = { ...ORDER, act: "replace", legs: [{ ...LEG, limit: "407" }], replaces: [{ ...LEG, limit: "409" }] } as CardOrder;
  expect(orderWords(replace)).toEqual({ what: "Replace · Buy 100 MSFT · Limit @ 407.00 · DAY", lines: ["Replaces Buy 100 MSFT · Limit @ 409.00"], to: "To" });
  const close = { ...ORDER, act: "close", legs: [{ ...LEG, side: "sell", symbol: "SPY", qty: "30", type: "market", limit: null }], tif: null } as CardOrder;
  expect(orderWords({ ...close, withdraws: 2 }).lines).toEqual(["Withdraws every working order and exit on SPY first · 2 working now"]);
  expect(orderWords(close).lines).toEqual(["Withdraws every working order and exit on SPY first"]);
  expect(orderWords({ ...close, legs: [], said: "nothing is held on SPY" }).lines).toEqual([]);
});

test("an order card names every term that changes what is sent: the chase first, the constraints, the session, the effect and a trail", () => {
  const chase = { every_secs: 10, step: "0.05", cap: "411", then: "cross" } as const;
  expect(orderWords({ ...ORDER, chase }).lines).toEqual(["Chase 0.05 every 10 s to 411.00, then crosses to the natural"]);
  expect(orderWords({ ...ORDER, chase: { ...chase, then: "hold" } }).lines).toEqual(["Chase 0.05 every 10 s to 411.00, then rests there"]);
  expect(orderWords({ ...ORDER, chase, constraints: ["all_or_none", "activate_at"], exits: [{ qty: "100", take: "420", stop: "400", limit: null }] }).lines).toEqual([
    "Chase 0.05 every 10 s to 411.00, then crosses to the natural",
    "Constraints: all or none, activate at",
    "Exit 100 · take 420.00 · stop 400.00",
  ]);
  expect(orderWords({ ...ORDER, session: "24h" }).what).toBe("Place · Buy 100 MSFT · Limit @ 410.00 · DAY · 24 hours");
  expect(orderWords({ ...ORDER, session: "extended" }).what).toBe("Place · Buy 100 MSFT · Limit @ 410.00 · DAY · Extended hours");
  expect(orderWords({ ...ORDER, legs: [{ ...LEG, side: "sell", effect: "Open" }] }).what).toBe("Place · Sell to open 100 MSFT · Limit @ 410.00 · DAY");
  const trailing = { ...LEG, side: "sell", type: "trailing_stop_limit", limit: null, trail: { Amount: "1.5" }, offset: "0.1" } as const;
  expect(orderWords({ ...ORDER, legs: [trailing] }).what).toBe("Place · Sell 100 MSFT · Trailing stop limit · trail 1.50 · limit offset 0.10 · DAY");
  expect(orderWords({ ...ORDER, legs: [{ ...trailing, type: "trailing_stop", trail: { Percent: "2" }, offset: null }] }).what).toBe("Place · Sell 100 MSFT · Trailing stop · trail 2% · DAY");
  expect(orderWords({ ...ORDER, legs: [{ ...trailing, type: "trailing_stop", trail: { Ticks: "3" }, offset: null }], tif: "gtc" }).what).toBe("Place · Sell 100 MSFT · Trailing stop · trail 3 ticks · GTC");
});

test("every order verb's card says what it sends: a reverse's two market orders, an exercise's contracts, a cancel-all's count, an arm's and an adopt's item", () => {
  const sell = { ...LEG, side: "sell", qty: "10", symbol: "AAPL", type: "market", limit: null } as const;
  expect(orderWords({ ...ORDER, act: "reverse", legs: [sell, sell], tif: null, withdraws: 0 })).toEqual({
    what: "Reverse · Sell 10 AAPL · Market",
    lines: ["Then Sell 10 AAPL · Market, once flat", "Withdraws every working order and exit on AAPL first · 0 working now"],
    to: "To",
  });
  const contracts = { ...LEG, side: "sell", qty: "3", symbol: "SPY261016P00500000", type: null, limit: null } as const;
  expect(orderWords({ ...ORDER, act: "exercise", legs: [contracts], tif: null }).what).toBe("Exercise · 3 SPY261016P00500000");
  expect(orderWords({ ...ORDER, act: "do_not_exercise", legs: [contracts], tif: null }).what).toBe("Do not exercise · 3 SPY261016P00500000");
  expect(orderWords({ ...ORDER, act: "cancel_all", legs: [], tif: null, withdraws: 2 }).what).toBe("Cancel all · 2 working now");
  expect(orderWords({ ...ORDER, act: "cancel_all", legs: [], tif: null }).what).toBe("Cancel all");
  expect(orderWords({ ...ORDER, act: "arm", legs: [], tif: null, item: "equity:AAPL" }).what).toBe("Arm · the plan on equity:AAPL");
  expect(orderWords({ ...ORDER, act: "adopt", legs: [], tif: null, item: "AAPL" }).what).toBe("Adopt · the venue's position on AAPL");
});

test("the desk's drawing is the turn's first provisional view not answered yet, until its call fails or another question follows", () => {
  const props = { title: "Gap days", root: { type: "stack", children: [] } };
  const body = { kind: "taji.view", provisional: true, props };
  const call = (toolCallId: string, more: object): [string, unknown] => ["update", { update: { sessionUpdate: "tool_call", toolCallId, title: "mcp__taji__call", status: "pending", ...more } }];
  const written = (toolCallId: string, over: object = {}, route = "verb/desk/d1/layout/add_pane") => call(toolCallId, { rawInput: { route, body: { ...body, ...over } } });
  const drawn = (frames: [string, unknown][], held: string | null = null, answered: string[] = []) =>
    drawingOf(frames.reduce((at, [event, data]) => fold(at, event, data), asked(EMPTY, "Show me gap days")), "d1", held, (id) => answered.includes(id));
  expect(drawn([written("t1"), written("t2")])).toEqual({ call: "t1", title: "Gap days", props });
  expect(drawn([written("t1"), written("t2")], null, ["t1"])?.call).toBe("t2");
  expect(drawn([written("t1", {}, "/verb/desk/d1/layout/add_pane")])?.call).toBe("t1");

  const others: [string, unknown][] = [
    written("t1", {}, "verb/desk/d2/layout/add_pane"),
    written("t1", {}, "verb/desk/d1/layout/popup"),
    written("t1", { kind: "taji.table" }),
    written("t1", { provisional: undefined }),
    written("t1", { props: undefined }),
    // Codex sends its input whole, wrapped: its view opens as its answer alone.
    call("t1", { rawInput: { server: "taji", tool: "call", arguments: { route: "verb/desk/d1/layout/add_pane", body } } }),
  ];
  for (const one of others) expect(drawn([one])).toBeNull();

  const moved = (status: string, text: string): [string, unknown] => ["update", { update: { sessionUpdate: "tool_call_update", toolCallId: "t1", status, content: [{ type: "content", content: { type: "text", text } }] } }];
  expect(drawn([written("t1"), moved("failed", "{}")], "t1")).toBeNull();
  // Ended, it is still read: what you set in it goes on its answer.
  expect(drawn([written("t1"), ["done", { stopReason: "end_turn" }]], "t1")?.call).toBe("t1");
  expect(drawn([written("t1"), ["prompt", { text: "Another" }]], "t1")).toBeNull();
  expect(drawn([written("t1"), moved("completed", '{"pane_ids":[10]}')], "t1")).toEqual({ call: "t1", title: "Gap days", props, panes: [10] });
  expect(drawn([written("t1"), moved("completed", '{"pane_ids":[10]}')])).toBeNull();
  expect(drawn([written("t1"), moved("completed", "Refused")], "t1")).toBeNull();
});

test("an ended answer closes with its question's request, stopped and failed ones too; a running or a reopened one has none", () => {
  const words: [string, unknown] = ["update", update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "Marked." } })];
  const requests = (at: Transcript) =>
    messages(at, "claude").map((message) => (message.content as { type: string; data?: unknown }[]).flatMap((part, n, all) => (part.type === "data-request" ? [[part.data, n === all.length - 1]] : [])));
  const running = run([["prompt", { text: "Mark the levels", request: "r1" }], words], EMPTY);
  expect(running.items[0]).toEqual({ kind: "user", text: "Mark the levels", request: "r1" });
  expect(requests(running)).toEqual([[], []]);
  // Drawn while it ran, then ended: the answer is made again with its request last.
  const own = [[{ request: "r1" }, true]];
  expect(requests(fold(running, "done", { stopReason: "end_turn" }))).toEqual([[], own]);
  expect(requests(fold(running, "done", { stopReason: "cancelled" }))).toEqual([[], own]);
  expect(requests(fold(running, "done", { stopReason: "refusal" }))).toEqual([[], own]);
  expect(requests(fold(running, "error", { error: "The agent exited" }))).toEqual([[], own]);
  // A question sent into the turn is part of it: the answer keeps the request the turn began under.
  const steered = run([["prompt", { text: "And the high", steer: true, request: "r2" }], words, ["done", { stopReason: "end_turn" }]], running);
  expect(requests(steered)).toEqual([[], own]);
  // The next turn runs: the answer before keeps its own, the running one has none until it ends.
  const next = run([["prompt", { text: "Now QQQ", request: "r3" }], words], steered);
  expect(requests(next)).toEqual([[], own, [], []]);
  expect(requests(fold(next, "done", { stopReason: "end_turn" }))).toEqual([[], own, [], [[{ request: "r3" }, true]]]);
  // A reopened chat's history carries no request.
  const reopened = run([["update", update({ sessionUpdate: "user_message_chunk", content: { type: "text", text: "Mark the levels" } })], words, ["done", { stopReason: "end_turn" }]], EMPTY);
  expect(requests(reopened)).toEqual([[], []]);
});

test("a call cut off by the output limit leaves no half-drawn view, and the call sent again draws", () => {
  const props = { title: "Gap days", root: { type: "stack", children: [{ type: "stat" }] } };
  const input = (props: object) => ({ route: "verb/desk/d1/layout/add_pane", body: { kind: "taji.view", provisional: true, props } });
  const moved = (rawInput: object): [string, unknown] => ["update", update({ sessionUpdate: "tool_call_update", toolCallId: "t1", rawInput })];
  const call = (toolCallId: string, rawInput: object): [string, unknown] => ["update", update({ sessionUpdate: "tool_call", toolCallId, title: "mcp__taji__call", status: "pending", rawInput })];
  const drawn = (frames: [string, unknown][]) => drawingOf(run(frames), "d1", null, () => false);
  // The kernel's update as the props are written; the block's stop frames nothing, its JSON being broken.
  const cut = [call("t1", {}), moved(input(props))];
  expect(drawn(cut)).toEqual({ call: "t1", title: "Gap days", props });
  // The adapter's update then carries this marker for the input it could not parse, with no `body`.
  const marker = moved({ __unparsedToolInput: { raw: JSON.stringify(input(props)).slice(0, -9), len: 120 } });
  expect(drawn([...cut, marker])).toBeNull();
  expect(drawn([...cut, marker, call("t2", input(props))])?.call).toBe("t2");
});
