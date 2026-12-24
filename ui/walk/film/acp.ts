// The film's scripted agent: an ACP adapter over stdio that the kernel starts as Antigravity's `agy` (the harness's shim
// leads the kernel's PATH), so no model runs. A prompt plays the calls `act` left in `<dir>/calls.json`, each posted as
// the MCP bridge posts it (the session's `taji` server env: its port, state dir's `agent-token`, `x-taji-chat`) and
// reported in Claude Code's adapter's shape for a Taji MCP tool call (claude-agent-acp 0.119.2
// `dist/tool-calls/renderer.js` `toolCall`, `refinement`, `result`; `agent.rs` `taji_tool`). Each turn's answers go to
// `<dir>/answers.json`. A prompt with no calls waiting (an ask pressed on the page) gets one text reply.
//
//   bun ui/walk/film/acp.ts <dir>
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import type { Answer, Call } from "./agent";

type Rpc = { id?: number | string; method?: string; params?: Record<string, unknown> };
type Bridge = { port: string; state: string; chat: string };
type Route = { method: string; route: string; effect?: string | null };

const dir = process.argv[2];
if (!dir) throw new Error("usage: bun ui/walk/film/acp.ts <dir>");
/** The bridge's tool of a route's effect (`agent/src/mcp/catalog.ts` `TOOL_OF`). */
const TOOL_OF: Record<string, string> = { read: "read", write: "call", asks: "commit", stage: "stage", order: "order" };
/** A model's time to write a call, and its closing words after the last: without it a turn starts and ends between two
 *  of the page's reads of its hand, and its working card never shows. */
const THINK_MS = 1500;
/** The reply to a person's words: the film's agent reads no question. */
const REPLY = "Noted: the harness plays its calls next.";
const sessions = new Map<string, Bridge>();
let routes: Route[] | null = null;
let calls = 0;

const send = (message: object): void => void process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
const update = (sessionId: string, update: object) => send({ method: "session/update", params: { sessionId, update } });

/** The `taji` MCP server's env the kernel hands `session/new` (`agent.rs` `mcp_server`). */
function bridgeOf(params: Record<string, unknown>): Bridge {
  const servers = (params.mcpServers ?? []) as { name: string; env: { name: string; value: string }[] }[];
  const env = Object.fromEntries((servers.find((one) => one.name === "taji")?.env ?? []).map((one) => [one.name, one.value]));
  return { port: env.TAJI_WIRE ?? "", state: env.TAJI_STATE_DIR ?? "", chat: env.TAJI_CHAT ?? "" };
}

const headersOf = (bridge: Bridge) => ({
  "x-taji-token": readFileSync(join(bridge.state, "agent-token"), "utf8").trim(),
  "x-taji-chat": bridge.chat,
  "content-type": "application/json",
});

/** The MCP tool a call goes through, as the bridge's catalog names it (`catalog.ts` `sent`): a `GET` is `read`. */
async function toolOf(bridge: Bridge, route: string): Promise<string> {
  if (!route.startsWith("verb/")) return "read";
  routes ??= ((await (await fetch(`http://127.0.0.1:${bridge.port}/read/routes`, { headers: headersOf(bridge) })).json()) as { rows: Route[] }).rows;
  const path = `/${route}`;
  // `<x>` one segment, `<path>` and `…` anything (`catalog.ts` `pattern`).
  const row = routes.find((one) => {
    if (one.method !== "POST") return false;
    const source = one.route.replace(/[.*+?^$()|[\]{}\\]/g, "\\$&").replace(/<path>/g, ".+").replace(/<[^>]+>/g, "[^/]+").replace(/…/g, ".*");
    return new RegExp(`^${source}$`).test(path);
  });
  return TOOL_OF[row?.effect ?? "write"] ?? "call";
}

async function play(sessionId: string, list: Call[]): Promise<Answer[]> {
  const bridge = sessions.get(sessionId)!;
  const answers: Answer[] = [];
  for (const { route, body } of list) {
    await Bun.sleep(THINK_MS);
    const toolCallId = `toolu_film_${++calls}`;
    const tool = await toolOf(bridge, route);
    const toolName = `mcp__taji__${tool}`;
    const title = `taji: ${tool}`;
    const _meta = { claudeCode: { toolName } };
    const post = route.startsWith("verb/");
    const input = post ? { route, body: body ?? {} } : { route };
    // The stream's start, its input not yet in; then the complete input; then the result.
    update(sessionId, { _meta, toolCallId, sessionUpdate: "tool_call", name: toolName, rawInput: {}, status: "pending", title, kind: "other", content: [] });
    update(sessionId, { _meta, toolCallId, sessionUpdate: "tool_call_update", rawInput: input });
    const response = await fetch(`http://127.0.0.1:${bridge.port}/${route}`, {
      method: post ? "POST" : "GET",
      headers: headersOf(bridge),
      body: post ? JSON.stringify(body ?? {}) : undefined,
    });
    const answer = { route, status: response.status, body: (await response.json().catch(() => null)) as unknown };
    answers.push(answer);
    // The bridge answers a 200 or 202 with the body's JSON, else throws `<status> <body>` (`tools.ts` `act`), which
    // Claude Code reports as a failed call, its text fenced (`content.js` `toAcpContentBlock`).
    const ok = answer.status === 200 || answer.status === 202;
    const text = ok ? JSON.stringify(answer.body) : `\`\`\`\n${answer.status} ${JSON.stringify(answer.body)}\n\`\`\``;
    update(sessionId, { _meta, toolCallId, sessionUpdate: "tool_call_update", status: ok ? "completed" : "failed", content: [{ type: "content", content: { type: "text", text } }] });
  }
  await Bun.sleep(THINK_MS);
  return answers;
}

async function answer({ id, method, params = {} }: Rpc): Promise<void> {
  switch (method) {
    case "initialize":
      return send({ id, result: { protocolVersion: 1, agentCapabilities: { loadSession: false, promptCapabilities: { image: true, embeddedContext: true } }, authMethods: [], agentInfo: { name: "film", version: "0" } } });
    case "session/new": {
      const sessionId = `film-${sessions.size + 1}`;
      sessions.set(sessionId, bridgeOf(params));
      return send({ id, result: { sessionId } });
    }
    case "session/prompt": {
      const sessionId = String(params.sessionId);
      const file = join(dir!, "calls.json");
      // No calls waiting: a person's words (an ask pressed on the takeaway), so a turn of one reply and no tool call,
      // its text as Claude Code's adapter sends it (claude-agent-acp 0.119.2 `dist/sdk-to-acp.js:196-206`); no answers.
      if (!existsSync(file)) {
        await Bun.sleep(THINK_MS);
        update(sessionId, { sessionUpdate: "agent_message_chunk", content: { type: "text", text: REPLY } });
        return send({ id, result: { stopReason: "end_turn" } });
      }
      const list = JSON.parse(readFileSync(file, "utf8")) as Call[];
      rmSync(file);
      const answers = await play(sessionId, list);
      writeFileSync(join(dir!, "answers.json.part"), JSON.stringify(answers));
      renameSync(join(dir!, "answers.json.part"), join(dir!, "answers.json"));
      return send({ id, result: { stopReason: "end_turn" } });
    }
    default:
      if (id !== undefined) send({ id, error: { code: -32601, message: `the film's agent offers no ${method}` } });
  }
}

for await (const line of createInterface({ input: process.stdin })) {
  if (!line.trim()) continue;
  void answer(JSON.parse(line) as Rpc).catch((error: Error) => {
    const { id } = JSON.parse(line) as Rpc;
    process.stderr.write(`film acp: ${error.stack}\n`);
    if (id !== undefined) send({ id, error: { code: -32603, message: error.message } });
  });
}
