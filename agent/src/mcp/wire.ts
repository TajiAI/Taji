// The wire client and the two tools that are not the catalog's: everything the MCP bridge knows that is not the
// MCP protocol itself. Loopback only: 127.0.0.1:<TAJI_WIRE> and nothing else. The tools are `catalog.ts`'s six, over
// the kernel's own route catalog, and `ui_open`; the bridge holds no state but the frames it heard (`tools.ts`),
// computes nothing, and refuses only what it could not post at all.
import { spawn } from "node:child_process";
import { createHmac, randomBytes } from "node:crypto";
import { closeSync, existsSync, mkdirSync, openSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, posix, win32 } from "node:path";
import { decodeArrow } from "./arrow";
import { catalogTools, type Scope } from "./catalog";
import pkg from "../../package.json";

/** `stage.sh` defines it into each compiled binary (`bun build --define`); a dev launch has none. */
declare const TAJI_VERSION: string | undefined;

/**
 * The bridge's own version: the kernel's, which `stage.sh` defines into each
 * compiled binary, else `agent/package.json`'s on a dev launch — the same
 * number, which `stdio.test.ts` holds to the root `Cargo.toml`'s.
 */
export const VERSION: string = typeof TAJI_VERSION === "string" ? TAJI_VERSION : pkg.version;

/** What the path helpers read off the process, injected so a test can name another OS. */
export type Host = { platform: NodeJS.Platform; env: NodeJS.ProcessEnv; home: string };

const HERE: Host = { platform: process.platform, env: process.env, home: homedir() };

/**
 * Taji's state dir, the kernel's own rule (`taji_persist::config::state_dir`):
 * `TAJI_STATE_DIR`, else `dirs::data_local_dir()` joined with the app dir —
 * `~/Library/Application Support/Taji` on macOS, `%LOCALAPPDATA%\Taji` on
 * Windows, `$XDG_DATA_HOME/taji` (when absolute) else `~/.local/share/taji` on Linux.
 */
export function stateDir(host: Host = HERE): string {
  const { platform, env, home } = host;
  if (env.TAJI_STATE_DIR) return env.TAJI_STATE_DIR;
  if (platform === "darwin") return posix.join(home, "Library/Application Support/Taji");
  if (platform === "win32") return win32.join(env.LOCALAPPDATA || win32.join(home, "AppData", "Local"), "Taji");
  const xdg = env.XDG_DATA_HOME;
  return posix.join(xdg && posix.isAbsolute(xdg) ? xdg : posix.join(home, ".local/share"), "taji");
}

/** `TAJI_WIRE`'s port, `taji ui`'s own rule: unset, the one the kernel wrote to `<state dir>/wire-port`, else 7780; `0`, the written one alone. Throws one line for stderr, a `NotListening` for a `0` while the kernel has written none. */
export function wirePort(host: Host = HERE): number {
  const asked = host.env.TAJI_WIRE;
  if (asked && !isPort(asked)) throw new Error("TAJI_WIRE is not a port");
  if (asked && Number(asked) !== 0) return Number(asked);
  let written = "";
  try {
    written = readFileSync(join(stateDir(host), "wire-port"), "utf8").trim();
  } catch {}
  if (isPort(written)) return Number(written);
  if (!asked) return 7780;
  throw new NotListening("TAJI_WIRE=0 picks a free port: start the kernel first; it writes the port to <state dir>/wire-port");
}

function isPort(text: string): boolean {
  return /^\d{1,5}$/.test(text) && Number(text) <= 65535;
}

/** Taji mints a new token into `<state dir>/<file>` on every launch; `""` when none is there. */
function minted(file: string): string {
  try {
    return readFileSync(join(stateDir(), file), "utf8").trim();
  } catch {
    return "";
  }
}

/** The `local` token: `taji-link`'s and the window's. */
export function wireToken(): string {
  return minted("wire-token");
}

/** The `agent` token, this bridge's: Taji answers it only the routes an agent may call. */
export function agentToken(): string {
  return minted("agent-token");
}

/**
 * One answer off the wire. `body` is the parsed JSON, `{meta, rows}` (and `fields` where a column carries metadata) for an Arrow answer, or `{error}` if it was neither.
 * `untrusted` is the kernel's `x-taji-untrusted` verbatim (`vendor; source=<product>`, `plugin; source=<id>`, `desk`): whose text the answer carries; absent when it sent none.
 */
export type Answer = { status: number; body: unknown; untrusted?: string };

/** `GET /` — the app level and the active desk's whole tree under `desk`. */
export type Root = {
  active: string | null;
  desk: Record<string, unknown> | null;
  desks: unknown[];
};

/**
 * One path off `/ws/live`, an envelope unpacked: `seq` is the kernel's, this Taji run's, rising and skipping.
 * `record` is on a link ceremony's verdict alone: the record it links. `value` is the node `node` as the loop
 * framed it, carried for `link` and `ui` alone.
 */
export type Frame = { path: string; seq?: number; err?: string; record?: string; node?: string; value?: unknown };

/**
 * What a `/ws/live` socket said of the changes the client may have missed: at its `hello`, the kernel's current
 * `seq` and, for a `since`, the distinct `paths` changed after it; at a `lagged` frame, or a `hello` that says
 * `resync` (a `since` older than the kernel's ring or from another Taji run), `reread`: read everything again.
 */
export type Opened = { seq: number; paths?: string[]; reread: boolean };

export interface Wire {
  root(): Promise<Root>;
  /**
   * Asks with no token whether the listener holds this client's: a fresh nonce out, the kernel's
   * `x-taji-proof` of it back. Throws `NotTaji` when what listens does not prove it.
   */
  prove(): Promise<void>;
  /** `<path>` is the tree path verbatim, query and all. */
  read(path: string): Promise<Answer>;
  verb(node: string, verb: string, body: unknown): Promise<Answer>;
  /** `POST <route>`, the route verbatim; `signal` hangs up, its outcome then unknown. */
  post(route: string, body: unknown, signal?: AbortSignal): Promise<Answer>;
  /** `GET <route>`, the route verbatim with its query: `/get/<product>?…`. */
  get(route: string): Promise<Answer>;
  /**
   * `/ws/live`'s frames, one `onFrame` per path. Resolves with the close code when the socket ends after its
   * `hello`; `signal` hangs up. `opened` runs at the socket's `hello`, so a verb posted after it is heard, and at
   * each `lagged`. `since`, a `seq` this client heard, asks the `hello` for the paths changed after it.
   */
  changes(
    onFrame: (event: "changed" | "failed", data: Frame) => void,
    signal?: AbortSignal,
    opened?: (hello: Opened) => void,
    since?: number,
  ): Promise<number | undefined>;
}

/**
 * How a tool blocks on `/ws/live`: the server's own waiter set (`server.ts`),
 * which the 202 outcome wait shares — a wait never opens a second socket.
 * `timeout` (or `undefined`) is the bound running out before a frame came;
 * `reread` is a change the socket may have missed; `stopped` is Taji gone. Given `since`, a frame the
 * bridge heard after that `seq` answers at once, and one given before any `hello` waits for the first.
 */
export type Wait = (
  path: string,
  timeoutMs: number,
  since?: number,
) => Promise<{ event: string; path: string; seq?: number; err?: string; record?: string } | undefined>;

/** An image answer, as MCP's image content carries it. */
export type Image = { type: "image"; data: string; mimeType: string };

/** A tool's answer: the text or image it answers, or a throw carrying the refusal. */
export type Answers = (wire: Wire, args: Record<string, unknown>) => Promise<string | Image>;

export interface Listed {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
  /** MCP's hints: on a destructive verb the client asks its human. */
  annotations: { destructiveHint: boolean; readOnlyHint: boolean; openWorldHint?: boolean };
}

/** A catalog route posted with the agent's token: the text the call answers, or a throw carrying the refusal. */
export type Act = (route: string, body: unknown) => Promise<string>;

export type Tool = Listed & { answer: Answers };

/** The Taji binary: `TAJI_BIN`, else `taji` (`taji.exe` on Windows) beside this one. */
export function tajiBin(host: Host = HERE, execPath: string = process.execPath): string {
  if (host.env.TAJI_BIN) return host.env.TAJI_BIN;
  const path = host.platform === "win32" ? win32 : posix;
  return path.join(path.dirname(execPath), host.platform === "win32" ? "taji.exe" : "taji");
}

/** With no window count to watch, how long `openWindow` watches `taji ui` for an early exit before it calls the window up. */
const WINDOW_WAIT_MS = 4000;
/** With one, how often it reads `ui/clients`, and how long it waits for the count to rise. */
const WINDOW_POLL_MS = 200;
const WINDOW_LOAD_MS = 60_000;

/** `ui/clients`: how many pages this run's kernel has served the window's token; null where it cannot say. */
async function windows(taji: Wire | undefined): Promise<number | null> {
  try {
    const answer = await taji?.read("ui/clients");
    const clients = (answer?.body as { clients?: unknown } | undefined)?.clients;
    return answer?.status === 200 && typeof clients === "number" ? clients : null;
  } catch {
    return null;
  }
}

/**
 * `taji ui <args>`, detached: it boots Taji if it must, mints the page itself, and outlives the call.
 * Answers once the window is up: the kernel's `ui/clients` count rising past its count before the
 * launch (read on `taji` when given; the first window), or exited 0 (a window already open on this
 * state dir took the form). Where no count answers within `WINDOW_WAIT_MS` (no `taji`, a kernel
 * still booting), still running then is up. A count that never rises within
 * `loadMs` (`WINDOW_LOAD_MS`) throws. A non-zero exit throws its last `taji ui:` line, else its last line.
 * Stderr goes to `<state dir>/window.log`, truncated each launch and kept: never a pipe, which the
 * window outlives.
 */
export async function openWindow(args: string[], taji?: Wire, loadMs = WINDOW_LOAD_MS): Promise<void> {
  const bin = tajiBin();
  // A spawn error's text is the OS's (ENOENT, Bun's "Executable not found in $PATH" on Windows): name the cause here, as boot.ts does.
  if (!existsSync(bin)) throw new Error(`Taji's window did not open: there is no Taji binary at ${bin} (set TAJI_BIN)`);
  mkdirSync(stateDir(), { recursive: true });
  const log = join(stateDir(), "window.log");
  const before = (await windows(taji)) ?? 0;
  const fd = openSync(log, "w");
  let code: number | null | "up" | "slow";
  try {
    const child = spawn(bin, ["ui", ...args], { detached: true, stdio: ["ignore", "ignore", fd], windowsHide: true });
    code = await new Promise<number | null | "up" | "slow">((resolve, reject) => {
      let counted = false;
      let done = false;
      const timers: ReturnType<typeof setTimeout>[] = [];
      const end = (how: number | null | "up" | "slow") => {
        done = true;
        timers.forEach(clearTimeout);
        resolve(how);
      };
      timers.push(setTimeout(() => counted || end("up"), WINDOW_WAIT_MS));
      if (taji) {
        timers.push(setTimeout(() => end("slow"), loadMs));
        const poll = async () => {
          const now = await windows(taji);
          if (done) return;
          if (now !== null) counted = true;
          if (now !== null && now > before) return end("up");
          timers.push(setTimeout(() => void poll(), WINDOW_POLL_MS));
        };
        void poll();
      }
      child.once("error", (e) => {
        done = true;
        timers.forEach(clearTimeout);
        reject(e);
      });
      child.once("exit", (exit) => done || end(exit));
    });
    child.unref();
  } finally {
    closeSync(fd);
  }
  if (code === "up" || code === 0) return;
  if (code === "slow") throw new Error(`Taji's window has not loaded after ${loadMs / 1000} s (${log})`);
  const lines = readFileSync(log, "utf8").split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  const said = lines.findLast((line) => line.startsWith("taji ui:")) ?? lines.at(-1);
  throw new Error(`Taji's window did not open: ${said ?? `taji ui exited ${code ?? "on a signal"}`} (${log})`);
}

/** `ui_open`: Taji's own window, where the user types what never passes through a tool. */
const UI_OPEN: Tool = {
  name: "ui_open",
  description:
    "Open Taji's window on the user's own machine. It shows the board, or the desk's active pane. `form` opens the " +
    "link sheet on any id from `read flows`, `vault` (seals or unlocks the vault), or `budget` (sets the device's " +
    "data budget; call on a 402 `budget`, naming the cost); the user types there and nothing comes back here. A guided " +
    "form's steps and where it stands are `read flows` (`at.say` is the sentence to read back). Then `wait` on `flows` " +
    "or `link`; a link lands as a `link` change, `link.last` its verdict.",
  inputSchema: {
    type: "object",
    additionalProperties: false,
    properties: {
      form: {
        type: "string",
        description: "form id from `read flows`, `vault`, or `budget`; absent opens the window alone",
      },
    },
  },
  answer: async (wire, args) => {
    const form = args.form === undefined ? undefined : String(args.form);
    if (form !== undefined && form !== "vault" && form !== "budget") {
      const flows = await wire.read("flows");
      if (flows.status !== 200) throw new Error(`flows answered ${flows.status}`);
      const known = Object.keys(flows.body as Record<string, unknown>);
      if (!known.includes(form)) throw new Error(`unknown form \`${form}\`; expected vault, budget or ${known.join(", ")}`);
    }
    await openWindow(args.form === undefined ? [] : ["--form", String(args.form)], wire);
    if (args.form === undefined) return "Taji's window is open. Tell the user to look at it";
    return (
      "Taji's window is open on the link sheet. The user " +
      "types it there; nothing comes back here. A provider in `link.metered` first asks the user for the " +
      "device's data budget (`link.data_budget`), the cap every fetch is held to. Then `wait` on `link` with " +
      "`since` this answer's `seq`, so a link that lands before the wait begins is heard"
    );
  },
  annotations: { destructiveHint: false, readOnlyHint: false, openWorldHint: false },
};

export function tools(wait: Wait, act: Act, scope: Scope = "agent"): Tool[] {
  return [...catalogTools(wait, act, scope), UI_OPEN];
}

/** The wire refused the token: Taji relaunched and minted a new one, or none was read. */
export class Unauthorized extends Error {}

/** The connect was refused: Taji is not running there, and nothing was read. */
export class NotListening extends Error {}

/** The request may have been read, but no answer came: what it did is unknown. */
export class Interrupted extends Error {}

/** Something answers on the port but does not prove it holds this client's token: not this Taji, or not yet. */
export class NotTaji extends Error {}

/**
 * The kernel answering names a version that is not this client's: one of the
 * two is from before an update.
 */
export class Mismatched extends Error {}

/** The largest number the kernel reads in a version part: a `u64`. */
const U64 = 2n ** 64n - 1n;

/**
 * `x.y.z` as its three numbers, the kernel's own reading (`taji::update`):
 * anything else — a fourth part, a suffix, a sign, past a `u64` — is none.
 */
function numbers(version: string): bigint[] | undefined {
  const parts = version.split(".");
  if (parts.length !== 3 || !parts.every((part) => /^[0-9]+$/.test(part))) return undefined;
  const read = parts.map(BigInt);
  return read.every((number) => number <= U64) ? read : undefined;
}

/**
 * Why a call is refused when the kernel names `kernel` and this client is
 * `own`, in the words of the side that is older, or `undefined` to answer it:
 * the same version, or none named (a kernel older than the header). Either
 * side unreadable is different with no side known, which reads as an update.
 */
function mismatch(kernel: string | null, own: string): string | undefined {
  if (kernel === null || kernel === own) return undefined;
  const [theirs, ours] = [numbers(kernel), numbers(own)];
  if (theirs && ours) {
    // The first part that differs decides; none is the same version.
    const at = theirs.findIndex((number, i) => number !== ours[i]);
    if (at === -1) return undefined;
    if ((theirs[at] as bigint) < (ours[at] as bigint)) {
      return `Taji ${kernel} is still running from before the update: open the Taji app and choose Quit Taji from its menu bar icon, open it again, then ask again`;
    }
  }
  return `Taji was updated to ${kernel}: start a new session so your agent loads its tools`;
}

const ARROW = "application/vnd.apache.arrow.stream";

/** How long an answer may take, unless the route is one below. */
export const ANSWER_MS = 30_000;
/** A route that checks, bundles, lays packages or runs a study: a cold write lays its checkers once. */
export const LONG_MS = 180_000;
/** Each such route, with what a call of it is doing meanwhile where its progress says so (`phase`, tools.ts). */
const LONG: { route: RegExp; doing?: string }[] = [
  { route: /^\/verb\/plugins\/[^/]+\/provisional$/, doing: "Bundling" },
  { route: /^\/verb\/plugins\/[^/]+\/(write|edit|check)$/, doing: "Checking" },
  // Keep on a draft writes its files first, checked whole.
  { route: /^\/verb\/desk\/[^/]+\/layout\/keep$/, doing: "Checking" },
  // A recipe's custom indicators compile before the desk is answered.
  { route: /^\/verb\/desks\/new$/, doing: "Checking" },
  { route: /^\/verb\/desk\/[^/]+\/(studies|playbooks|playbooks\/[^/]+)\/run$/, doing: "Reading data" },
  { route: /^\/verb\/desk\/[^/]+\/indicators\/(write|check)$/ },
  { route: /^\/fetch$/ },
  { route: /^\/get\// },
];
/** `path`'s row of `LONG`, query and all. */
export const long = (path: string) => LONG.find(({ route }) => route.test(path.split("?")[0] ?? path));
/** Waits on a person or the window: the client's own tool timeout is its bound. */
const UNBOUNDED = [/^\/verb\/link\//, /^\/read\/ui\/capture(\?|$)/];

/** The bound on `path`'s answer, query and all; `undefined` for none. */
export function answerMs(path: string): number | undefined {
  if (UNBOUNDED.some((route) => route.test(path))) return undefined;
  return long(path) ? LONG_MS : ANSWER_MS;
}

/** The MCP client's self-reported identity, one `session` per bridge connection. */
export type ClientHeader = { session: string; name: string; version: string | null; title: string | null };

/**
 * `token` is read per request, so a caller that re-reads the file is heard at once; so is a `port` function, a kernel booted later on `TAJI_WIRE=0` is found.
 * `chat`, `TAJI_CHAT` when the Agent panel started this bridge for one chat, goes out as `x-taji-chat` so the kernel names that chat on what it does.
 * `client`, once the MCP client has named itself, goes out as `x-taji-client` so the kernel lists what that session did on a desk.
 */
export function wire(
  port: number | (() => number),
  token: () => string,
  chat = process.env.TAJI_CHAT,
  client?: () => ClientHeader | undefined,
  bound: (path: string) => number | undefined = answerMs,
): Wire {
  const at = typeof port === "function" ? port : () => port;
  const listening = (port: number) =>
    `Taji is not listening on 127.0.0.1:${port}; boot it with TAJI_HEADLESS=1 TAJI_WIRE=${port}`;

  // A refused connect is the one failure that says Taji is down: the bridge starts fine without it and fails per
  // request, so this message is what the client sees. Any other loss may follow the kernel reading the request.
  async function send(port: number, path: string, init?: RequestInit): Promise<Response> {
    let response: Response;
    const ms = bound(path);
    const signals = [init?.signal, ms === undefined ? undefined : AbortSignal.timeout(ms)].filter((s) => !!s);
    try {
      response = await fetch(`http://127.0.0.1:${port}${path}`, { ...init, signal: AbortSignal.any(signals) });
    } catch (err) {
      const method = init?.method ?? "GET";
      if ((err as Error).name === "TimeoutError") {
        throw new Interrupted(`Taji did not answer ${method} ${path} within ${(ms ?? 0) / 1000} s: what it did is unknown`);
      }
      if ((err as { code?: unknown }).code !== "ECONNREFUSED") {
        throw new Interrupted(`Taji dropped ${method} ${path} unanswered: ${(err as Error).message}`);
      }
      throw new NotListening(listening(port));
    }
    // Every answer names the kernel's version; one older than the header names none. A quit is never refused for it:
    // the window's Quit is how a kernel left from before an update is stopped.
    const refused = path === "/verb/ui/quit" ? undefined : mismatch(response.headers.get("x-taji-version"), VERSION);
    if (refused !== undefined) {
      await response.body?.cancel().catch(() => undefined);
      throw new Mismatched(refused);
    }
    return response;
  }

  async function ask(path: string, init?: RequestInit): Promise<Response> {
    const who = client?.();
    const response = await send(at(), path, {
      ...init,
      headers: {
        ...(init?.headers as Record<string, string> | undefined),
        "x-taji-token": token(),
        ...(chat ? { "x-taji-chat": chat } : {}),
        ...(who ? { "x-taji-client": encodeURIComponent(JSON.stringify(who)) } : {}),
      },
    });
    if (response.status === 401) throw new Unauthorized(`Taji refused this client's token on ${path}`);
    return response;
  }

  async function answer(response: Response): Promise<Answer> {
    const stamp = response.headers.get("x-taji-untrusted");
    const head = { status: response.status, ...(stamp === null ? {} : { untrusted: stamp }) };
    const kind = response.headers.get("content-type");
    if (kind?.startsWith(ARROW)) {
      return { ...head, body: decodeArrow(new Uint8Array(await response.arrayBuffer())) };
    }
    if (kind?.startsWith("image/png")) {
      const data = Buffer.from(await response.arrayBuffer()).toString("base64");
      return { ...head, body: { type: "image", data, mimeType: "image/png" } satisfies Image };
    }
    const text = await response.text();
    try {
      return { ...head, body: JSON.parse(text) };
    } catch {
      return { ...head, body: { error: text } };
    }
  }

  async function post(route: string, body: unknown, signal?: AbortSignal): Promise<Answer> {
    return answer(
      await ask(route, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(body ?? {}),
        // Bun's own idle timeout (360 s) is off: `answerMs` bounds each route, `link/venue/start`'s wait on a browser not at all.
        timeout: false,
        ...(signal ? { signal } : {}),
      } as RequestInit),
    );
  }

  return {
    async root() {
      const { body } = await answer(await ask("/"));
      return body as Root;
    },
    async prove() {
      const port = at();
      const nonce = randomBytes(32).toString("hex");
      // A listener that drops the nonce's request has proved nothing, and no request was lost.
      const response = await send(port, "/", { headers: { "x-taji-nonce": nonce } }).catch((err: unknown) => {
        if (err instanceof Interrupted) return undefined;
        throw err;
      });
      await response?.body?.cancel().catch(() => undefined);
      // The kernel proves under each token a file holds; this client holds one of them.
      const own = createHmac("sha256", token()).update(`${port}:${nonce}`).digest("hex");
      const proofs = (response?.headers.get("x-taji-proof") ?? "").split(",").map((one) => one.trim());
      if (!proofs.includes(own)) {
        throw new NotTaji(`what answers on 127.0.0.1:${port} is not this Taji: it does not prove it holds the token in ${stateDir()}`);
      }
    },
    async read(path) {
      return answer(await ask(`/read/${path}`));
    },
    async get(route) {
      return answer(await ask(route));
    },
    verb: (node, verb, body) => post(`/verb/${node}/${verb}`, body),
    post,
    async changes(onFrame, signal, opened, since) {
      if (signal?.aborted) return undefined;
      const port = at();
      const socket = new WebSocket(`ws://127.0.0.1:${port}/ws/live`);
      socket.binaryType = "arraybuffer";
      const hangUp = () => socket.close();
      signal?.addEventListener("abort", hangUp, { once: true });
      let hello = false;
      return await new Promise<number | undefined>((resolve, reject) => {
        socket.onopen = () => socket.send(JSON.stringify({ type: "auth", token: token(), ...(since === undefined ? {} : { since }) }));
        socket.onmessage = (message) => {
          // A u32 LE header length, then the header's JSON: `/ws/live` carries no Arrow.
          const bytes = new Uint8Array(message.data as ArrayBuffer);
          const length = new DataView(bytes.buffer, bytes.byteOffset).getUint32(0, true);
          const { type, paths, ...frame } = JSON.parse(new TextDecoder().decode(bytes.subarray(4, 4 + length)));
          if (type === "hello") {
            hello = true;
            // A `since` answered neither way is not trusted to have heard everything.
            const listed = Array.isArray(paths) ? (paths as string[]) : undefined;
            opened?.({ seq: frame.seq, paths: listed, reread: frame.resync === true || (since !== undefined && !listed) });
          } else if (type === "lagged") opened?.({ seq: frame.seq, reread: true });
          else if (type === "changed" && Array.isArray(paths)) {
            for (const one of paths as Omit<Frame, "seq">[]) onFrame("changed", { ...one, seq: frame.seq });
          } else if (type === "changed" || type === "failed") onFrame(type, frame as Frame);
        };
        socket.onclose = (close) => {
          signal?.removeEventListener("abort", hangUp);
          if (hello || signal?.aborted) resolve(close.code);
          else if (close.code === 4401) reject(new Unauthorized("Taji refused this client's token on /ws/live"));
          else reject(new NotListening(listening(port)));
        };
      });
    },
  };
}
