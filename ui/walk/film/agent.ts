// The film's agent, phase 2: the calls arrive through a real agent turn. `act` opens (or reopens) the desk's chat with
// the scripted adapter (`acp.ts`, which the kernel starts as Antigravity's `agy`), leaves it the calls in
// `<dir>/calls.json` and prompts it with a question; the adapter posts each with the agent token, as the MCP bridge does,
// and writes the turn's answers for `act` to return.
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

export type Call = { route: string; body?: unknown };
export type Answer = { route: string; status: number; body: unknown };
/** A person's attachment to the prompt (`agent/prompt`'s `images`). */
export type Picture = { mimeType: string; data: string };
/** `images` the question's attachments; `during` runs once the turn is prompted, and the turn's end waits for it too. */
export type Turn = { images?: Picture[]; during?: () => Promise<unknown> };

/** The `ADAPTERS` row (`engine/crates/taji/src/agent.rs`) the shim stands in for: no package, no modes to set. */
export const AGENT = "antigravity";
/** How long a turn may run. */
const TURN_MS = 120_000;

let base = "";
let token = "";
let dir = "";
let deskOf: () => string = () => "";
let heard: (answer: Answer) => void = () => {};

/** Points the agent at a kernel: `base` its origin, `localToken` the window's `wire-token`, `shimDir` the adapter's
 *  dir, `desk` the desk whose chat a turn runs on; `onAnswer` hears every answer, the chat's own verbs included. */
export function bindAgent(origin: string, localToken: string, shimDir: string, desk: () => string, onAnswer: (answer: Answer) => void) {
  base = origin;
  token = localToken;
  dir = shimDir;
  deskOf = desk;
  heard = onAnswer;
}

async function verb(route: string, body: unknown): Promise<Answer> {
  const response = await fetch(`${base}/${route}`, {
    method: "POST",
    headers: { "x-taji-token": token, "content-type": "application/json" },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(TURN_MS),
  });
  const answer = { route, status: response.status, body: (await response.json().catch(() => null)) as unknown };
  heard(answer);
  return answer;
}

/** One turn: the prompt is the person's `question`, so the page shows words; `calls` are what the agent does for it. */
export async function act(question: string, calls: Call[], { images, during }: Turn = {}): Promise<Answer[]> {
  const started = await verb("verb/agent/start", { agent: AGENT, desk: deskOf() });
  const session = (started.body as { session?: string } | null)?.session;
  if (started.status !== 200 || !session) throw new Error(`agent/start ${started.status} ${JSON.stringify(started.body)}`);
  const file = join(dir, "answers.json");
  rmSync(file, { force: true });
  writeFileSync(join(dir, "calls.json"), JSON.stringify(calls));
  const prompted = await verb("verb/agent/prompt", { session, text: question, ...(images && { images }) });
  if (prompted.status !== 200) throw new Error(`agent/prompt ${prompted.status} ${JSON.stringify(prompted.body)}`);
  const probing = during?.();
  // The turn's end as the kernel holds it: the chat's hand off `working`, the answers written.
  const end = Date.now() + TURN_MS;
  for (;;) {
    const setup = (await (await fetch(`${base}/read/agent`, { headers: { "x-taji-token": token } })).json()) as { hands: { session: string; state: string }[] };
    const hand = setup.hands.find((one) => one.session === session);
    if (hand && hand.state !== "working") {
      if (!existsSync(file)) throw new Error(`the turn ended ${hand.state} with no answers`);
      break;
    }
    if (Date.now() >= end) throw new Error(`the turn ran past ${TURN_MS / 1000} s: ${hand?.state ?? "no hand"}`);
    await Bun.sleep(100);
  }
  await probing;
  const answers = JSON.parse(readFileSync(file, "utf8")) as Answer[];
  for (const answer of answers) heard(answer);
  return answers;
}
