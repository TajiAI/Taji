// The page's whole client of the kernel: one token (on a phone, with its frame key), its verbs, and its chats on `/ws/agent`.
// The token lives in memory (`socket.ts` holds it, so a socket reads it without importing this) and nowhere else — never storage, never a cookie — so a
// reload with no nonce is a dead end: only a fresh `ui/open` nonce, or a phone's passkey, gets back in. On a phone the
// page also draws the sheet's forms and posts them with this token (`ui/src/link/Sheet.tsx`); the window's never do.
import type { paths } from "@taji/wire";
import { forceWebGL } from "@taji/kit/art/gl";
import { said } from "@taji/kit/trade/refusal";
import { holdToken, openSocket, wireToken, type AgentEvent } from "./socket";
import { via } from "./transport";

type StripQuery<P extends string> = P extends `${infer Base}?${string}` ? Base : P;
type Split<S extends string> = S extends `${infer Head}/${infer Tail}` ? [Head, ...Split<Tail>] : [S];

type Json200<K extends keyof paths> =
  paths[K] extends { get: { responses: { 200: { content: { "application/json": infer R } } } } }
    ? R
    : unknown;

type SegmentMatch<A extends string[], B extends string[]> =
  A extends [infer AH extends string, ...infer AT extends string[]]
    ? B extends [infer BH extends string, ...infer BT extends string[]]
      ? BH extends `{${string}}`
        ? SegmentMatch<AT, BT>
        : AH extends BH
          ? SegmentMatch<AT, BT>
          : false
      : false
    : B extends []
      ? true
      : false;

type ReadTemplate = Exclude<
  Extract<keyof paths, `/read/${string}`>,
  "/read/{path}" | "/read/desk/{id}/{path}" | "/read/trading/{acct}/{path}"
>;

type TemplateAnswer<Segs extends string[], K extends ReadTemplate = ReadTemplate> =
  K extends `/read/${infer Pattern}`
    ? SegmentMatch<Segs, Split<Pattern>> extends true
      ? Json200<K>
      : never
    : never;

/** The kernel's 200 JSON response type for a `read(path)` / `useNode(path)` route, derived from `@taji/wire`. */
export type ReadAnswer<P extends string> =
  string extends P
    ? unknown
    : StripQuery<P> extends ""
      ? Json200<"/">
      : StripQuery<P> extends "held"
        ? Json200<"/held">
        : `/read/${StripQuery<P>}` extends keyof paths
          ? Json200<`/read/${StripQuery<P>}`>
          : [TemplateAnswer<Split<StripQuery<P>>>] extends [never]
            ? unknown
            : TemplateAnswer<Split<StripQuery<P>>>;

export { holdToken, wireToken };

let frames = "";
/** Kernel wall-clock offset (kernel Unix ms minus `Date.now()`), updated from HTTP `Date` replies. */
let clockOffset = 0;

function noteClock(answer: Response): void {
  const header = answer.headers.get("date");
  if (!header) return;
  const kernelMs = Date.parse(header);
  if (Number.isFinite(kernelMs)) clockOffset = kernelMs - Date.now();
}

/** Current Unix ms on the kernel's clock, so a paired phone with clock skew stamps deadlines accurately. */
export function kernelNow(): number {
  return Date.now() + clockOffset;
}

/**
 * The nonce in `?n=` for this run's token, spent on the way. The query is then
 * dropped from the address bar, so the nonce leaves no trace to reload from.
 */
export async function boot(): Promise<boolean> {
  const query = new URLSearchParams(location.search);
  const nonce = query.get("n");
  const gl = query.get("gl") === "1";
  history.replaceState(null, "", location.pathname);
  if (!nonce) return false;
  const answer = await fetch("/app/token", { method: "POST", headers: { "x-taji-nonce": nonce } });
  noteClock(answer);
  if (!answer.ok) return false;
  holdToken(((await answer.json()) as { token: string }).token);
  forceWebGL(gl);
  return true;
}

/** A phone's frame key, which its sign-in answered beside its token; the window holds none. */
export function holdFrames(key: string): void {
  frames = key;
}

/** A row's `/plugin/…` path as this page loads it: under the phone's frame key, then `query`. */
export function pluginUrl(path: string, query: Record<string, string> = {}): string {
  const words = new URLSearchParams({ ...(frames && { key: frames }), ...query }).toString();
  return words ? `${path}?${words}` : path;
}

/**
 * Where a frame loads `url` (a `pluginUrl`): in the window, plugin `<id>`'s own host `<label>.localhost`, so each plugin's
 * frames get a process of their own (Chromium groups frames by site) and one plugin's hang freezes no other's; on the
 * phone, one HTTPS host and no certificate per plugin, the page's own. A CSP host source holds only letters, digits and
 * `-`, and an id may hold `_`: the label writes `_` as `-0` and `-` as `-1`, one label per id, which the kernel reads back
 * (`frames_label` in `engine/crates/taji/src/wire/mod.rs`).
 */
export function framesAt(url: string, at: Pick<Location, "hostname" | "port" | "protocol"> | undefined = globalThis.location): string {
  const id = /^\/plugin\/([^/?#]+)\//.exec(url)?.[1];
  if (!at?.hostname || onPhone(at) || !id) return url;
  return `${at.protocol}//${framesLabel(id)}.localhost${at.port ? `:${at.port}` : ""}${url}`;
}

/** Plugin `id`'s frames host label (`framesAt`). */
export const framesLabel = (id: string) => id.replace(/[-_]/g, (c) => (c === "_" ? "-0" : "-1"));

/** The window's own page's hosts; any other is the phone's. */
export const LOOPBACK = new Set(["localhost", "127.0.0.1", "[::1]"]);

/** Whether this page is a phone's: served on a host that is not loopback. No location is a test's server render. */
export const onPhone = (at: Pick<Location, "hostname"> | undefined = globalThis.location): boolean => {
  const host = at?.hostname;
  return Boolean(host) && !LOOPBACK.has(host!);
};

/**
 * The phone's token was refused (the kernel relaunched): the token lives in memory alone, so a fresh load lands on Unlock,
 * which a Home Screen app cannot otherwise reach. The window keeps its dead-page behaviour.
 */
export function tokenRefused(): void {
  if (onPhone()) location.replace("/app/");
}

const isTokenRefusal = (status: number, body: unknown) => status === 401 && (body as { error?: string } | null)?.error === "token";

/**
 * `send` under the held token. The kernel revokes a step-up's old token at the new one's first use, so only a request or
 * socket still carrying the old is refused for it: sent again under the held token, never a sign-out; the held token's refusal is one.
 */
async function carry(send: (held: string) => Promise<Response>): Promise<Response> {
  const carried = wireToken();
  const answer = await send(carried);
  noteClock(answer);
  // Only a 401's body is read twice.
  if (answer.status !== 401 || !isTokenRefusal(401, await answer.clone().json().catch(() => null))) return answer;
  if (carried !== wireToken()) return carry(send);
  tokenRefused();
  return answer;
}

/** A refused read: its route, its status and the kernel's body, its message that body in a sentence. */
export class Refused extends Error {
  constructor(readonly path: string, readonly status: number, readonly body: unknown) {
    super(said(body));
  }
}

/** A verb that got no answer: its signal aborted or the network dropped it. */
export const NO_ANSWER = { status: 0, body: { error: "no_answer", reason: "Taji did not answer" } };

/** How long a read or a socket get waits for the kernel: a request it never answers (a dead keep-alive) would leave its pane loading for good. */
export const ANSWER_MS = 30_000;

/**
 * The empty path is the wire's root, `GET /`, `held` is `/held`; every other is `/read/<path>`. A `get/<product>` read is on `/ws/market` (`data.ts`).
 * A kernel silent for `answerMs` is a `Refused` of `NO_ANSWER`.
 */
/** Whether `read(path)` asks a route outside `/read/`: the index (`""`) and `held?…`. */
export const offRead = (path: string): boolean => path === "" || path.startsWith("held?");

export async function read<P extends string>(path: P, signal?: AbortSignal, answerMs = ANSWER_MS): Promise<ReadAnswer<P>> {
  if (via) return via.read(path, signal) as Promise<ReadAnswer<P>>;
  const url = offRead(path) ? `/${path}` : `/read/${path}`;
  const budget = AbortSignal.timeout(answerMs);
  const bound = signal ? AbortSignal.any([signal, budget]) : budget;
  const answer = await carry((held) => fetch(url, { headers: { "x-taji-token": held }, signal: bound })).catch((error) => {
    if (budget.aborted && !signal?.aborted) throw new Refused(path, NO_ANSWER.status, NO_ANSWER.body);
    throw error;
  });
  if (!answer.ok) throw new Refused(path, answer.status, await answer.json().catch(() => null));
  return answer.json() as Promise<ReadAnswer<P>>;
}

const isPasskeyRefusal = (status: number, body: unknown) => status === 401 && (body as { error?: string } | null)?.error === "passkey";

let asker: (() => Promise<boolean>) | null = null;
let asking: Promise<boolean> | null = null;

/**
 * The phone's step-up (`ui/src/remote/StepUp.tsx`): asked when a by-hand act is refused 401 `passkey`, it answers true once
 * it has held a fresh token. The window registers none.
 */
export function askPasskey(ask: () => Promise<boolean>): void {
  asker = ask;
}

/** One ask at a time: every verb refused while it is open waits on it. */
function stepUp(ask: () => Promise<boolean>): Promise<boolean> {
  asking ??= ask().finally(() => {
    asking = null;
  });
  return asking;
}

async function post(path: string, body: unknown, signal?: AbortSignal, headers: Record<string, string> = {}): Promise<{ status: number; body: unknown }> {
  const answer = await carry((held) =>
    fetch(`/verb/${path}`, {
      method: "POST",
      headers: { ...headers, "x-taji-token": held, "content-type": "application/json" },
      body: JSON.stringify(body),
      signal,
    }),
  );
  return { status: answer.status, body: await answer.json().catch(() => null) };
}

/**
 * One send of a verb through `attempt`, and once more after a 401 `passkey`: asked (`hold` wraps the wait) unless a step-up
 * already finished since the first send, which left a fresher token.
 */
async function stepped(attempt: () => Promise<{ status: number; body: unknown }>, hold: (asking: Promise<boolean>) => Promise<boolean>): Promise<{ status: number; body: unknown }> {
  const sent = wireToken();
  const first = await attempt();
  if (!asker || !isPasskeyRefusal(first.status, first.body)) return first;
  return wireToken() !== sent || (await hold(stepUp(asker))) ? attempt() : first;
}

/**
 * `POST /verb/<path>`. The status is the answer: a refusal is `{error, reason}` under its status (400 bad ask, 404, 409 held
 * state, 500 io). Never rejects: an abort (a timeout's) or a dropped request answers status 0 `{error: "no_answer"}`. A 401 `passkey` with a
 * step-up asker registered asks it, and on its yes sends the verb once more with the new token.
 */
export function verb(path: string, body: unknown, signal?: AbortSignal): Promise<{ status: number; body: unknown }> {
  return via ? via.verb(path, body, signal) : sendVerb(path, body, signal, {});
}

/** `verb` as plugin `plugin`'s framed pane sends it, through its host: under `x-taji-pane`, so the kernel holds it to the pane's rule, never as by hand. */
export const paneVerb = (plugin: string, path: string, body: unknown): Promise<{ status: number; body: unknown }> => sendVerb(path, body, undefined, { "x-taji-pane": plugin });

async function sendVerb(path: string, body: unknown, signal: AbortSignal | undefined, headers: Record<string, string>): Promise<{ status: number; body: unknown }> {
  const aborted = new Promise<false>((settle) => signal?.addEventListener("abort", () => settle(false), { once: true }));
  try {
    return await stepped(
      () => post(path, body, signal, headers),
      async (asking) => {
        const yes = await Promise.race([asking, aborted]);
        if (signal?.aborted) throw signal.reason;
        return yes;
      },
    );
  } catch {
    return NO_ANSWER;
  }
}

/**
 * `verb` with `answerMs` the kernel's budget for each post on its own: the step-up's wait (a person's Face ID) is never
 * under it. A `body` given as a function is built for each post, so a deadline in it starts at that post, not before the
 * Face ID. A framed plugin's verb has only its one signal, so `via` gets that.
 */
export async function verbWithin(path: string, body: unknown | (() => unknown), answerMs: number): Promise<{ status: number; body: unknown }> {
  const built = () => (typeof body === "function" ? (body as () => unknown)() : body);
  if (via) return via.verb(path, built(), AbortSignal.timeout(answerMs));
  const attempt = () => post(path, built(), AbortSignal.timeout(answerMs));
  return stepped(attempt, (asking) => asking).catch(() => NO_ANSWER);
}

/** `shown`: framed `open` once. `replay`: resubscribed after a reconnect and not yet heard from, its transcript held. */
type Chat = { session: string; onFrame: (event: string, data: unknown) => void; shown: boolean; replay: boolean };
const chats = new Map<string, Chat>();
let chatIds = 0;
let agent: { send(msg: object): void } | null = null;
let ready = false;

function subscribe(id: string, chat: Chat): void {
  if (chat.shown) chat.replay = true;
  else {
    chat.shown = true;
    chat.onFrame("open", {});
  }
  agent?.send({ type: "subscribe", id, agent: chat.session });
}

/** `/ws/agent`, opened at the first chat: every chat subscribes again on each open, and is framed `open` again at the first frame of its replay, not before. */
function agentSocket(): void {
  agent ??= openSocket("/ws/agent", {
    frame: chatHeard,
    opened: () => {
      ready = true;
      for (const [id, chat] of chats) subscribe(id, chat);
    },
    down: () => {
      ready = false;
    },
  });
}

/** A `agent` or `error` header, to the chat it names. */
function chatHeard(header: AgentEvent): void {
  const id = header.id;
  const chat = chats.get(id);
  if (!chat) return;
  if (chat.replay) {
    chat.replay = false;
    chat.onFrame("open", {});
  }
  if (header.type === "agent") return chat.onFrame(header.event, header.data);
  if (header.type === "error" && header.status === 404) {
    chats.delete(id);
    chat.onFrame("error", { error: "This chat has ended. Start a new one." });
    chat.onFrame("closed", {});
  }
}

/**
 * The Agent session's frames on `/ws/agent`, every one the chat has had first, so each subscription is framed
 * `open` before them, until `signal` aborts or the session is gone: an unknown one is framed as an `error` and `closed`.
 */
export function agentFrames(session: string, onFrame: (event: string, data: unknown) => void, signal: AbortSignal): void {
  if (signal.aborted) return;
  const id = `chat${++chatIds}`;
  const chat = { session, onFrame, shown: false, replay: false };
  chats.set(id, chat);
  agentSocket();
  if (ready) subscribe(id, chat);
  signal.addEventListener("abort", () => chats.delete(id) && agent?.send({ type: "unsubscribe", id }), { once: true });
}

/** `POST /verb/<path>` that outlives the page, for a page that is going away. */
export function verbOnLeave(path: string, body?: unknown): void {
  if (via) via.verbOnLeave(path, body);
  else leave(path, body, {});
}

/** `verbOnLeave` as plugin `plugin`'s framed pane sends it, under `x-taji-pane` (`paneVerb`). */
export const paneVerbOnLeave = (plugin: string, path: string, body?: unknown): void => leave(path, body, { "x-taji-pane": plugin });

function leave(path: string, body: unknown, headers: Record<string, string>): void {
  void fetch(`/verb/${path}`, {
    method: "POST",
    keepalive: true,
    headers: { ...headers, "x-taji-token": wireToken(), ...(body === undefined ? {} : { "content-type": "application/json" }) },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
}
