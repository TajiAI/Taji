/**
 * Taji's TypeScript plugin SDK, `@taji/process`: the Python SDK's twin (`packages/taji-py/src/taji/__init__.py`). A
 * plugin is a `.ts` script in a directory whose `taji-plugin.toml` says `[process] run = ["main.ts"]` and `[process.bun]`.
 * Taji runs it on its own Bun through `boot.ts`, confined, speaking taji-plugin/1, JSON lines on stdio both ways
 * (`schema/taji.json`):
 *
 *     import { plugin, Refused } from "@taji/process";
 *     const p = plugin();
 *     p.read("acme.levels", async (ask) => rows);  // or the answer whole, `{rows, knowable_utc, …}`; `ask` is schema ReadAsk
 *     p.run();
 *
 * A throw other than `Refused` answers `500 typescript`, as does an answer that is not JSON, its stack in the plugin's
 * log; a throw's refusal carries its place, the innermost frame in the plugin's own files (its directory less
 * `node_modules`), as `at` `{file, line, column}`. The boot points the console at stderr, the log; `process.stdout` and
 * `Bun.stdout` still write the protocol's stdout, where what they write can spoil the line of a message beside it: a
 * plugin must not write there.
 *
 * A data source registers its calls the same way. Its manifest needs a `read` for each product of its `[[sources]]`,
 * a `stream` where a read is `live`, and a `check` where it has `[sign_in]`; `run()` refuses to start without them:
 *
 *     p.check(async () => { … });    // one authenticated read; throw new Refused(401 or 403, error, the vendor's words)
 *     p.stream(async (sub) => { … }); // one task per sub, until it returns or throws; `sub.signal` aborts when its set drops it
 *     p.push(sub.sub, rows); p.end(sub.sub, status, reason); p.shut(sub.sub, reason);
 *
 * The SDK answers `subscribe` ok {}, diffs each set by sub id, starts `stream` for each new sub and aborts only the subs
 * the set drops (an empty set, or the kernel closing stdin, drops all). If `stream` throws before its abort, the SDK
 * ends that sub alone `500 Type: message`. `await p.get(product, query)` reads the hub as `GET /get/<product>?<query>`
 * does (a product its `[grants] reads` or its own `[[sources]]` names) and returns `{status, content_type, body_b64}`,
 * or throws `Refused` with the kernel's refusal. A `[sign_in]` plugin's `p.login` is the hello's: null while unlinked,
 * else `{id, label, secrets: {field: marker}}`, never a value; `relayHttp(host)` and `relayWs(host, path)` are the
 * relay's urls to send the markers through. `socket(url)` is a `WebSocket` through the plugin's proxy, which Bun's own
 * `WebSocket` does not take from the environment as `fetch` does.
 *
 * A test needs no kernel: `plugin(manifest)` takes its manifest's path, and `await p.handle(line)` takes one line the
 * kernel would send and returns the messages the plugin sends for it, in order. A `subscribe`'s streams run on after it,
 * each still adding what it sends to the array returned; a `get` waits for the answer `p.handle` is given next.
 *
 * `process.d.ts` is this file's declarations as `tsc --declaration` emits them, which a test holds equal: what a written
 * plugin is type-checked against, with no Bun or Node types.
 *
 * `now()` is the kernel's wall clock, UTC seconds: read it, not `Date.now()`, so a debug kernel's pin (`TAJI_CLOCK`,
 * which it passes on, a bare instant frozen or `<instant>@<unix seconds>` flowing) holds in the plugin too.
 *
 * The rest is the Rust SDK's (`packages/taji-rs`) under TypeScript names. What it registers must be exactly the verbs,
 * and the `[[kernel.nodes]]` paths holding `{` it pulls, its manifest declares:
 *
 *     p.verb("acme/go", async (args, bindings) => answer);
 *     p.pull("desk/{desk}/acme/levels", (read) => value);  // read: {path, bindings, query}
 *     p.onDesk((kind, desk) => …);   // "made", "restored" or "deleted", in order; p.desks, p.records, p.replay
 *     p.onEnded((ended) => …);       // a child's end, {child, status, why}
 *     p.set(node, value); p.changed(path); p.field(node, key, value); p.event(title, words?, node?);
 *     p.notice(title, words?, node?); p.search(desk, texts, found?); p.busy(items);
 *
 * Each ask holds one of the eight places until the kernel answers:
 *
 *     await p.get(product, query, { rows: true });      // Arrow decoded: {rows, knowable_utc, cursor?, …}
 *     for await (const frame of await p.feed("trades", "symbols=equity:SPY")) …;  // a live stream; `feed.ended`
 *     const scan = await p.scan("chains", ["equity:SPY"], at, { from });  // the store's history as of `at`
 *     for await (const frame of scan) …;                // then `scan.missing`
 *     await p.held(product, symbols); await p.buy(product, { symbols: "equity:SPY" }, { quote: true });
 *     await p.child(["code/tool"], { read, write, env, net: "none" });  // {child, dir}
 *
 * Leaving a `for await` early sends `unsubscribe` or `stop`; a feed opened in `stream` is closed as its sub leaves the
 * set. A `buy` runs only in the verb call it is made in, bound to a desk. A plugin declaring `[orders]` proposes
 * automations (`p.propose`, `p.checkProposal`, Rust's `Cx::check`: `p.check` is the sign-in's), holds its own
 * (`p.hold`, `p.release`), and trades its `process` rows through `p.automation("<desk>/<name>")`, a `Lane`, whose asks
 * run inside `await lane.turn(async (t) => …)`; `p.onPark` and `p.onSeated` hear their calls. A `Turn`'s `decide`
 * records the decision under `taji-sdk/<hex of desk/name>/` in `HOME` before it asks, and each place answered is marked
 * there, so a restarted plugin sends them again from `lane.pending()`; `lane.feed()` resumes after its last fact.
 */
import { AsyncLocalStorage } from "node:async_hooks";
import { closeSync, fsyncSync, mkdirSync, openSync, readdirSync, readFileSync, realpathSync, renameSync, rmSync, writeSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";

export const PROTOCOL = "taji-plugin/1";
/** The longest line either way, before its newline; a longer one ends the session. */
export const MAX_LINE = 16 << 20;

/** A `read` call's body: one item's ask of a product. Every key but `bodies` is present. */
export interface ReadAsk {
  /** The `[[sources]]` id asked. */
  source: string;
  product: string;
  class: string;
  /** The item's key (`$TOY`); null where the read names no item. */
  asked: string | null;
  /** UTC seconds, inclusive; null is open. */
  from: number | null;
  /** UTC seconds, exclusive; null is open. */
  to: number | null;
  /** The most rows asked; null is no limit. */
  limit: number | null;
  /** The product's other words, as asked. */
  words: Record<string, string>;
  /** Recorded vendor response bodies, keyed by file name; sent by the expected-answer check alone. */
  bodies?: Record<string, string>;
}

export type Row = Record<string, unknown>;
/** A read's answer whole: `chains` adds `spot` and `knowable_utc`. */
export interface Answer {
  rows: Row[];
  [key: string]: unknown;
}
export type ReadHandler = (ask: ReadAsk) => Row[] | Answer | Promise<Row[] | Answer>;
/** One sub of a `subscribe`: one item's live ask of a product. */
export interface SubAsk {
  /** The kernel's id of the sub, kept across a restart; `push`, `end` and `shut` name it. */
  sub: number;
  /** The `[[sources]]` id asked. */
  source: string;
  product: string;
  class: string;
  /** The item's key (`$TOY`). */
  asked: string;
  /** The sub's words: a bars sub's timeframe. Absent where it has none. */
  words?: Record<string, string>;
}
/** A sub as its stream gets it: `signal` aborts when the kernel's set drops it. */
export interface Sub extends SubAsk {
  readonly signal: AbortSignal;
}
export type StreamHandler = (sub: Sub) => void | Promise<void>;
/** The hub's answer to a `get`, as `GET /get/<product>?<query>` answers it: `body_b64` its body. */
export interface Got {
  status: number;
  content_type: string;
  body_b64: string;
}
/** A `[sign_in]` plugin's login: `secrets` holds each admitted field's marker, never its value. */
export interface Login {
  id: string;
  label: string;
  secrets: Record<string, string>;
}
export type Message = Record<string, unknown>;
/** A verb's handler: the call's body and the caller's bindings (desk, symbol) in, its answer out. */
export type VerbHandler = (args: Record<string, unknown>, bindings: Record<string, unknown>) => unknown;
/** A `node` call: a read of a `[[kernel.nodes]]` path holding `{`. */
export interface PullRead {
  /** The declared path, `desk/{desk}/<claim>/levels`. */
  path: string;
  /** Its `{name}` segments as read: `{desk: "<desk id>"}`. */
  bindings: Record<string, unknown>;
  /** The read's query keys. */
  query: Record<string, unknown>;
}
export type PullHandler = (read: PullRead) => unknown;
/** What the kernel did to a desk. */
export type DeskMove = "made" | "restored" | "deleted";
export type DeskHandler = (kind: DeskMove, desk: string) => unknown;
/** A child's end. */
export interface ChildEnded {
  child: string;
  /** Its exit code; null where a signal ended it. */
  status: number | null;
  /** A ceiling's sentence where one ended it. */
  why: string | null;
}
/** A child the kernel started: `dir` its directory, relative to the plugin's `HOME`. */
export interface ChildId {
  child: string;
  dir: string;
}
/** What a child is granted past its own directory: each path `code/<path>` or `data/<path>`, `write`'s `data/<path>`. */
export interface ChildGrants {
  read?: string[];
  write?: string[];
  /** Each a name `[process.children] env` declares. */
  env?: Record<string, string>;
  /** `parent`: its plugin's hosts through a proxy of its own; `none` (the default): no host. */
  net?: "parent" | "none";
}
/** A `get` with `rows`: the Arrow answer decoded, a row an object keyed by column. */
export interface Batch {
  rows: Row[];
  knowable_utc: number;
  /** Present where the page is clamped: `cursor=<id>` reads the next. */
  cursor?: string;
  /** How late the feed runs, in seconds, where the kernel marks it delayed (a `chains` page off Yahoo). */
  delay_s?: number;
  [key: string]: unknown;
}
/** One line of a feed or a scan as the kernel sends it, less the number naming it. */
export type Frame = Record<string, unknown>;
/** A live stream `feed` opened, or a lane's facts or bars: its frames until the kernel's end. */
export interface Feed extends AsyncIterableIterator<Frame> {
  /** The kernel's refusal that ended it; null while open, or when this side ended it. */
  readonly ended: Refused | null;
  /** Ends it where it is open, sending `unsubscribe`; nothing of it follows. */
  close(): void;
}
/** A symbol the store does not hold over a scan's span, as the wire names it. */
export interface Missing {
  product: string;
  symbol: string;
  timeframe: string | null;
  status: number;
  error: Record<string, unknown>;
}
/** A scan `scan` opened: each frame `{seq, symbol, knowable_utc, rows}`, then `missing`. */
export interface Scan extends AsyncIterableIterator<Frame> {
  readonly ended: Refused | null;
  /** Each symbol the store does not hold over the span, once the scan has ended; null before. */
  readonly missing: Missing[] | null;
  /** Ends it where it is open, sending `stop`. */
  close(): void;
}
/** A `scan`'s words past its product, symbols and instant. */
export interface ScanAsk {
  /** Rows from this instant, UTC seconds, at most `at`. */
  from?: number;
  timeframe?: string;
  adjustment?: string;
  session?: string;
  /** The provider whose rows it reads; any one may be pinned. */
  provider?: string;
  /** At most this many rows a page, a symbol. */
  limit?: number;
  words?: Record<string, string>;
  /** The frames Taji may send before this side takes them, 1 to 16; 16 when unset. */
  credit?: number;
}
/** A series the store holds. */
export interface HeldSeries {
  dataset: string;
  product: string;
  provider: string | null;
  symbol: string;
  timeframe: string | null;
  adjustment: string | null;
  spans: { from: number; to: number; session: string | null }[];
  rows: number;
}
/** A place in a row's own stream of facts: after its first `n` rows, `at` row `n`'s instant. */
export interface Mark {
  n: number;
  at: string | null;
}
/** One order of a decision, under the intent id minted for it; `order` the kernel's `OrderKind` JSON. */
export interface Intent {
  decision: string;
  intent: string;
  order: unknown;
}
/** A decision the kernel stamped at `at`: only its intents can be placed. */
export interface Decided {
  readonly id: string;
  readonly at: string;
  readonly intents: Intent[];
  /** The intents no place was answered for when it was decided. */
  unplaced(): Intent[];
}
/** The kernel's `park` of an automation: until the next `seated` each ask is refused `409 parked`. */
export interface Park {
  deadline_ms: number;
  automation: string;
  [key: string]: unknown;
}
/** What the kernel tells a lane once a trading root is seated: its key, side, caps, `open` decisions and the rest. */
export interface Seated {
  key: string;
  automation: string;
  [key: string]: unknown;
}
/** A lane's asks inside one turn; each answer is the kernel's JSON as it is. */
export interface Turn {
  readonly lane: Lane;
  /** Journals `d` before any of its orders is placed, its record kept first: sent again, it answers the first stamp. */
  decide(d: Decision): Promise<Decided>;
  /** Places `intent`, one of a `Decided`; one placed already is answered as it was. */
  place(intent: Intent): Promise<Message>;
  cancel(intent: string): Promise<unknown>;
  /** Reprices `intent`'s entry, or with `at` a tranche's leg. */
  reprice(intent: string, price: string, at?: [number, "take" | "stop"]): Promise<unknown>;
  /** Journals the row's discrepancy policy, the kernel's `DiscrepancyPolicy` JSON. */
  policy(policy: unknown): Promise<void>;
  facts(): Promise<Message>;
  sight(): Promise<Message>;
}
/** One `process` automation's asks, feeds and decisions. */
export interface Lane {
  /** `<desk>/<name>`. */
  readonly automation: string;
  /** The last `seated` the kernel told it. */
  readonly seated: Seated | null;
  /** Runs `f` as one turn: a `park` waits for it to end. One runs at a time. */
  turn<T>(f: (t: Turn) => T | Promise<T>): Promise<T>;
  /** Each decision recorded and not all placed: decide it again, then place its `unplaced()`. */
  pending(): Decision[];
  /** Decision `id`'s record dropped. */
  forget(id: string): void;
  /** The row's facts after the last one this lane yielded, each `{at, fact}`, the cursor kept before it is yielded. */
  feed(): Promise<Feed>;
  /** The row's facts after `after` (null: the stream's start). */
  feedAfter(after: Mark | null): Promise<Feed>;
  /** `symbol`'s bars at `timeframe`, warmed from the store from `from`: each `{bar, forming, lag_ms}` or `{state, why}`. */
  bars(symbol: string, timeframe: string, from?: number): Promise<Feed>;
}

/** A decision to make before any of its orders is placed: its id, the plugin's own, names it across restarts. */
export class Decision {
  intents: Intent[] = [];
  /** The intent ids a place was answered for. */
  placed: string[] = [];
  constructor(
    readonly id: string,
    readonly decision: string,
    readonly detail: unknown = null,
  ) {}

  /** `order` under a new intent id. */
  order(order: unknown): this {
    this.intents.push({ decision: this.id, intent: crypto.randomUUID(), order });
    return this;
  }

  get intentIds(): string[] {
    return this.intents.map((i) => i.intent);
  }
}

/** A handler's refusal: `status` 400 to 599, `error` `^[a-z_]+$`, `reason` a sentence. */
export class Refused extends Error {
  constructor(
    readonly status: number,
    readonly error: string,
    readonly reason: string,
  ) {
    super(reason);
    this.name = "Refused";
  }
}

// The pin (`TAJI_CLOCK`): a bare `<RFC 3339 instant>` reads that instant on every call; `<instant>@<unix seconds>` flows
// from it, `now` adding the instant less its anchor to the real clock. Unset: the real clock.
function clock(pin: string | undefined): () => number {
  if (pin === undefined) return () => Date.now() / 1000;
  const at = pin.indexOf("@");
  const [instant, anchor] = at < 0 ? [pin, undefined] : [pin.slice(0, at), pin.slice(at + 1)];
  const pinned = Date.parse(instant) / 1000;
  const offset = anchor === undefined ? 0 : pinned - Number(anchor);
  if (!Number.isFinite(pinned) || !Number.isFinite(offset) || anchor?.trim() === "") {
    throw new Error(`TAJI_CLOCK=${JSON.stringify(pin)} is not <RFC 3339 instant>[@<unix seconds>]`);
  }
  return anchor === undefined ? () => pinned : () => Date.now() / 1000 + offset;
}

export const now: () => number = clock(process.env.TAJI_CLOCK);

// An array while `Plugin.handle` runs: `write` collects into it instead of writing. Work the handler starts inherits it.
const sink = new AsyncLocalStorage<Message[]>();
let out: ReturnType<typeof Bun.stdout.writer> | undefined;

function line(msg: Message): string {
  return `${JSON.stringify(msg, (_, value) => {
    if (typeof value === "number" && !Number.isFinite(value)) throw new TypeError(`${value} is not JSON`);
    return value;
  })}\n`;
}

/** One line, whole: written at once, so answers finishing together never interleave. */
function write(text: string): void {
  const sent = sink.getStore();
  if (sent) {
    sent.push(JSON.parse(text));
    return;
  }
  out ??= Bun.stdout.writer();
  out.write(text);
  out.flush();
}

function send(msg: Message): void {
  write(line(msg));
}

// By code point, as Python's `[:2000]`: a cut between a surrogate pair is a line serde_json refuses.
function clip(reason: string): string {
  return [...reason].slice(0, 2000).join("");
}

/** A throw as a reason, `Type: message`, its stack in the log. */
function thrown(e: unknown): string {
  console.error(e);
  return e instanceof Error ? `${e.name}: ${e.message}` : String(e);
}

/** `e`'s innermost stack frame in the plugin's own files under `dir`: the file `/`-separated from `dir`, line and
 * column from 1; undefined where no frame is there. */
function place(e: unknown, dir: string): { file: string; line: number; column: number } | undefined {
  if (!(e instanceof Error) || typeof e.stack !== "string") return undefined;
  for (const frame of e.stack.split("\n")) {
    const at = /^\s*at (?:.* \()?(.+):(\d+):(\d+)\)?$/.exec(frame);
    // A builtin's frame, `native:1:11`, names no path; `relative` would read it against the cwd, the plugin's directory.
    if (!at?.[1] || !isAbsolute(at[1])) continue;
    const file = relative(dir, at[1]).replaceAll("\\", "/");
    const top = file.split("/")[0];
    if (file === "" || isAbsolute(file) || top === ".." || top === "node_modules") continue;
    return { file, line: Number(at[2]), column: Number(at[3]) };
  }
  return undefined;
}

/** `e` as the refusal of call `id`; one that is not `Refused` carries its place in `dir`. */
function refusal(id: number, e: unknown, dir: string): Message {
  if (e instanceof Refused) return { id, refusal: { status: e.status, error: e.error, reason: clip(e.reason) } };
  const at = place(e, dir);
  return { id, refusal: { status: 500, error: "typescript", reason: clip(thrown(e)), ...(at && { at }) } };
}

/** `{id, ok}`, or its refusal: one the work threw, or an answer that is not JSON. */
async function answer(id: number, work: () => unknown, dir: string): Promise<void> {
  let text: string;
  try {
    text = line({ id, ok: await work() });
  } catch (e) {
    text = line(refusal(id, e, dir));
  }
  write(text);
}

function unknownKind(id: number, msg: Message): void {
  const kind = Object.keys(msg).find((key) => key !== "id") ?? "";
  send({ id, refusal: { status: 400, error: "unknown_kind", reason: `${PROTOCOL} has no \`${kind}\` call here` } });
}

function exit(why: string): never {
  console.error(`taji-plugin: ${why}`);
  process.exit(1);
}

/** stdin's lines, each up to its newline; a line over `MAX_LINE` ends the session. */
async function* lines(input: AsyncIterable<Uint8Array>): AsyncGenerator<string> {
  let held: Uint8Array[] = [];
  let size = 0;
  for await (const chunk of input) {
    let from = 0;
    for (let at = chunk.indexOf(10); at >= 0; at = chunk.indexOf(10, from)) {
      held.push(chunk.subarray(from, at));
      size += at - from;
      if (size > MAX_LINE) break;
      yield Buffer.concat(held).toString("utf8");
      held = [];
      size = 0;
      from = at + 1;
    }
    if (size > MAX_LINE || size + chunk.length - from > MAX_LINE) exit(`the kernel sent a line over ${MAX_LINE >> 20} MiB`);
    held.push(chunk.subarray(from));
    size += chunk.length - from;
  }
}

/** The kernel's hello answer, from its first line; any other first line ends the session. */
function hello(text: string): { login?: Login | null; desks?: string[]; records?: boolean; replay?: boolean } {
  try {
    const kernel = JSON.parse(text);
    if (kernel?.hello === PROTOCOL) return kernel;
  } catch {}
  exit(`the kernel's first line is not its hello: ${JSON.stringify(text.slice(0, 200))}`);
}

/** The relay's `host:port`: its proxy's, as `HTTP_PROXY` names it inside the sandbox. */
function relay(): string {
  if (!process.env.TAJI_RELAY) throw new Error("TAJI_RELAY is not set: the relay serves a plugin with a [sign_in] only");
  return new URL(process.env.HTTP_PROXY ?? "").host;
}

/** `http://<the relay's host:port>/http/<host>`: a vendor's `host[:port]` as a REST client's base URL. */
export function relayHttp(host: string): string {
  return `http://${relay()}/http/${host}`;
}

/** `ws://<the relay's host:port>/ws/<host><path>`: a vendor's stream URL, `path` starting with `/`. */
export function relayWs(host: string, path: string): string {
  return `ws://${relay()}/ws/${host}${path}`;
}

/** A `WebSocket` to `url` through the plugin's proxy, which allows only its declared `net.hosts` (or its relay, for a
 * `relayWs` url). Without a proxy (an unsandboxed dev plugin) it connects directly. */
export function socket(url: string | URL): WebSocket {
  return new WebSocket(url, { proxy: process.env.HTTPS_PROXY ?? process.env.https_proxy });
}

/** The most frames a scan may have outstanding. */
const CREDIT = 16;
// The id of the verb call a handler runs in, which a `buy` names.
const calling = new AsyncLocalStorage<number>();
// The feeds a sub's `stream` opened, closed as the sub leaves the set.
const opening = new AsyncLocalStorage<{ close(): void }[]>();

/** A feed's or a scan's lines as the kernel sends them, each taken once, in order. */
class Queue {
  private readonly held: Message[] = [];
  private waiter?: (msg: Message) => void;

  push(msg: Message): void {
    const waiter = this.waiter;
    this.waiter = undefined;
    if (waiter) waiter(msg);
    else this.held.push(msg);
  }

  next(): Promise<Message> {
    const msg = this.held.shift();
    return msg ? Promise.resolve(msg) : new Promise((take) => (this.waiter = take));
  }

  get empty(): boolean {
    return this.held.length === 0;
  }
}

/** The end a closed feed's waiting `next` is handed: nothing more. */
const CLOSED: Message = { end: null, closed: true };

/** What an ask that opens lines answers: the kernel's number for them and their queue. */
interface Opened {
  n: number;
  queue: Queue;
}

class Lines implements Feed {
  ended: Refused | null = null;
  protected done = false;
  private gap: Message | null = null;

  constructor(
    protected readonly opened: Opened,
    private readonly shut: (n: number) => void,
    /** What a frame is yielded as. */
    private readonly yielded: (frame: Frame) => Frame = (frame) => frame,
  ) {
    opening.getStore()?.push(this);
  }

  [Symbol.asyncIterator](): this {
    return this;
  }

  /** The next line, null once it has ended. */
  protected async line(): Promise<Message | null> {
    if (this.done) return null;
    const msg = await this.opened.queue.next();
    if (msg === CLOSED || this.done) return null;
    if ("end" in msg) {
      this.done = true;
      if (msg.end !== null) this.ended = refused(msg.end);
      return msg;
    }
    return msg;
  }

  async next(): Promise<IteratorResult<Frame, undefined>> {
    for (let msg = await this.line(); msg && !("end" in msg); msg = await this.line()) {
      if ("gap" in msg) {
        const gap = msg.gap as Message;
        this.gap = this.gap ? { ...this.gap, to_seq: gap.to_seq } : gap;
        continue;
      }
      const { feed: _, bars: __, ...frame } = msg;
      if (this.gap && !("shut" in msg)) {
        frame.gap = this.gap;
        this.gap = null;
      }
      return { done: false, value: this.yielded(frame) };
    }
    return { done: true, value: undefined };
  }

  async return(): Promise<IteratorResult<Frame, undefined>> {
    this.close();
    return { done: true, value: undefined };
  }

  close(): void {
    if (this.done) return;
    this.done = true;
    this.opened.queue.push(CLOSED);
    this.shut(this.opened.n);
  }
}

class Scanning extends Lines implements Scan {
  missing: Missing[] | null = null;
  private taken = 0;

  constructor(
    opened: Opened,
    shut: (n: number) => void,
    private readonly credit: number,
  ) {
    super(opened, shut);
  }

  override async next(): Promise<IteratorResult<Frame, undefined>> {
    if (!this.done && this.opened.queue.empty && this.taken >= Math.max(Math.floor(this.credit / 2), 1)) {
      send({ more: { scan: this.opened.n, credit: this.taken } });
      this.taken = 0;
    }
    const msg = await this.line();
    if (!msg) return { done: true, value: undefined };
    if ("end" in msg) {
      this.missing = (msg.missing as Missing[] | undefined) ?? [];
      return { done: true, value: undefined };
    }
    this.taken++;
    const { scan: _, ...frame } = msg;
    return { done: false, value: frame };
  }
}

/** The kernel's refusal body as `Refused`. */
function refused(body: unknown): Refused {
  const { status, error, reason } = (body ?? {}) as Partial<Refused>;
  return new Refused(status ?? 502, error ?? "bad_answer", reason ?? "");
}

function hex(text: string): string {
  return Buffer.from(text, "utf8").toString("hex");
}

/** A lane's decisions and feed cursor on disk: `decisions/<hex id>.json` and `cursor.json`, each replaced whole. */
class Store {
  constructor(private readonly dir: string) {}

  decision(id: string): string {
    return join(this.dir, "decisions", `${hex(id)}.json`);
  }

  private static read<T>(path: string): T | null {
    try {
      return JSON.parse(readFileSync(path, "utf8")) as T;
    } catch {
      return null;
    }
  }

  private static write(path: string, value: unknown): void {
    mkdirSync(dirname(path), { recursive: true });
    const tmp = path.replace(/\.json$/, ".tmp");
    const fd = openSync(tmp, "w");
    try {
      writeSync(fd, JSON.stringify(value));
      fsyncSync(fd);
    } finally {
      closeSync(fd);
    }
    renameSync(tmp, path);
  }

  private static of(kept: Kept): Decision {
    const d = new Decision(kept.id, kept.decision, kept.detail);
    d.intents = kept.intents;
    d.placed = kept.placed ?? [];
    return d;
  }

  /** `d` as recorded: the record kept for its id where its intents are `d`'s, else `d` written now. */
  record(d: Decision): Decision {
    const path = this.decision(d.id);
    const kept = Store.read<Kept>(path);
    const json = { id: d.id, decision: d.decision, detail: d.detail, intents: d.intents, placed: d.placed };
    if (kept) {
      if (JSON.stringify(kept.intents) === JSON.stringify(d.intents)) return Store.of(kept);
      throw new Refused(409, "decision", `decision ${d.id} is recorded with other intents: send it from lane.pending(), or lane.forget it`);
    }
    try {
      Store.write(path, json);
    } catch (e) {
      throw new Refused(500, "disk", `its decision's record: ${e}`);
    }
    return Store.of(structuredClone(json));
  }

  /** `intent` of decision `id` placed; the record goes once all are. */
  placed(id: string, intent: string): void {
    const path = this.decision(id);
    const kept = Store.read<Kept>(path);
    if (!kept) return;
    kept.placed ??= [];
    if (!kept.placed.includes(intent)) kept.placed.push(intent);
    if (kept.intents.every((i) => kept.placed?.includes(i.intent))) rmSync(path, { force: true });
    else Store.write(path, kept);
  }

  pending(): Decision[] {
    let names: string[];
    try {
      names = readdirSync(join(this.dir, "decisions"));
    } catch {
      return [];
    }
    return names
      .filter((name) => name.endsWith(".json"))
      .map((name) => Store.read<Kept>(join(this.dir, "decisions", name)))
      .filter((kept): kept is Kept => kept !== null)
      .map(Store.of)
      .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  }

  cursor(): Mark | null {
    return Store.read<Mark>(join(this.dir, "cursor.json"));
  }

  keep(mark: Mark): void {
    Store.write(join(this.dir, "cursor.json"), mark);
  }
}

/** A decision as its record holds it, the Rust SDK's shape. */
interface Kept {
  id: string;
  decision: string;
  detail: unknown;
  intents: Intent[];
  placed?: string[];
}

class Rowed implements Lane {
  seated: Seated | null = null;
  readonly store: Store;
  /** The turn in progress, a chain each turn waits its place on. */
  private tail: Promise<void> = Promise.resolve();
  /** Parks and seats waiting for the turn: no new turn starts meanwhile. */
  private waiting = 0;
  private left: Promise<void> = Promise.resolve();
  private leave: () => void = () => {};

  constructor(
    private readonly ask: (kind: string, body: Message, opens?: string) => Promise<unknown>,
    private readonly shut: (n: number) => void,
    readonly automation: string,
  ) {
    this.store = new Store(join(process.env.HOME ?? process.cwd(), "taji-sdk", hex(automation)));
  }

  /** `f` alone, once every turn before it has ended. */
  private async alone<T>(f: () => T | Promise<T>): Promise<T> {
    let release = () => {};
    const before = this.tail;
    this.tail = new Promise<void>((done) => (release = done));
    await before;
    try {
      return await f();
    } finally {
      release();
    }
  }

  async turn<T>(f: (t: Turn) => T | Promise<T>): Promise<T> {
    while (this.waiting > 0) await this.left;
    return this.alone(() => f(new Turning(this)));
  }

  /** `f` once the turn in progress has ended, ahead of any turn not begun. */
  async between<T>(f: () => T | Promise<T>): Promise<T> {
    if (this.waiting++ === 0) this.left = new Promise((done) => (this.leave = done));
    try {
      return await this.alone(f);
    } finally {
      if (--this.waiting === 0) this.leave();
    }
  }

  pending(): Decision[] {
    return this.store.pending();
  }

  forget(id: string): void {
    rmSync(this.store.decision(id), { force: true });
  }

  feed(): Promise<Feed> {
    return this.feedAfter(this.store.cursor());
  }

  async feedAfter(after: Mark | null): Promise<Feed> {
    const opened = (await this.asked("feed", { after }, "feed")) as Opened;
    return new Lines(opened, this.shut, (frame) => {
      try {
        this.store.keep(frame.at as Mark);
      } catch (e) {
        console.error(`taji: the feed's cursor was not kept: a restart yields this fact again (${e})`);
      }
      return { at: frame.at, fact: frame.fact };
    });
  }

  async bars(symbol: string, timeframe: string, from?: number): Promise<Feed> {
    const opened = (await this.asked("bars", { symbol, timeframe, ...(from !== undefined && { from }) }, "bars")) as Opened;
    return new Lines(opened, this.shut);
  }

  asked(kind: string, body: Message, opens?: string): Promise<unknown> {
    return this.ask(kind, { ...body, automation: this.automation }, opens);
  }
}

class Turning implements Turn {
  constructor(readonly lane: Rowed) {}

  async decide(d: Decision): Promise<Decided> {
    const kept = this.lane.store.record(d);
    const { at } = (await this.lane.asked("decide", { id: kept.id, intents: kept.intentIds, decision: kept.decision, detail: kept.detail })) as { at: string };
    return { id: kept.id, at, intents: kept.intents, unplaced: () => kept.intents.filter((i) => !kept.placed.includes(i.intent)) };
  }

  async place(intent: Intent): Promise<Message> {
    const placed = (await this.lane.asked("place", { decision: intent.decision, intent: intent.intent, order: intent.order })) as Message;
    try {
      this.lane.store.placed(intent.decision, intent.intent);
    } catch (e) {
      console.error(`taji: ${intent.intent} is placed but not marked so: a restart sends it again (${e})`);
    }
    return placed;
  }

  cancel(intent: string): Promise<unknown> {
    return this.lane.asked("cancel", { intent });
  }

  reprice(intent: string, price: string, at?: [number, "take" | "stop"]): Promise<unknown> {
    return this.lane.asked("reprice", { intent, price, ...(at && { at }) });
  }

  async policy(policy: unknown): Promise<void> {
    await this.lane.asked("policy", { policy });
  }

  async facts(): Promise<Message> {
    return (await this.lane.asked("facts", {})) as Message;
  }

  async sight(): Promise<Message> {
    return (await this.lane.asked("sight", {})) as Message;
  }
}

/** The manifest's declarations `run` holds the registered handlers to. */
interface Declared {
  id: string;
  version: string;
  kernel?: { verbs?: { route: string }[]; nodes?: { path: string }[] };
  sources?: { reads: { product: string; span: string }[] }[];
  sign_in?: unknown;
}

/** A hook's throw, logged: the call it was told is answered all the same. */
async function told(hook: () => unknown): Promise<void> {
  try {
    await hook();
  } catch (e) {
    console.error(e);
  }
}

export class Plugin {
  readonly id: string;
  readonly version: string;
  /** The hello's login: null while unlinked, and for a plugin with no `[sign_in]`. */
  login: Login | null = null;
  /** Whether the kernel keeps desk record folders on this boot: false on a snapshot or stateless one. */
  records = false;
  /** Whether the feeds are played from fixtures, as fast as they are read (`taji plugin check`): wait for a batch or the feed's end, never a clock. */
  replay = false;
  private readonly declared: Declared;
  /** The plugin's directory, its manifest's, real: where its own files are. */
  private readonly dir: string;
  private readonly verbs = new Map<string, VerbHandler>();
  private readonly pulls = new Map<string, PullHandler>();
  private readonly reads = new Map<string, ReadHandler>();
  private onCheck?: () => unknown;
  private onStreamed?: StreamHandler;
  private onDeskMove?: DeskHandler;
  private onEnd?: (ended: ChildEnded) => unknown;
  private onParked?: (park: Park) => unknown;
  private onSeat?: (turn: Turn, seated: Seated) => unknown;
  private readonly deskIds = new Set<string>();
  /** Every sub of the last set, ended on its own or not, so a sub the set keeps is never started twice. */
  private readonly streams = new Map<number, AbortController>();
  private asks = 0;
  private readonly asking = new Map<number, { resolve: (ok: unknown) => void; reject: (e: Refused) => void; opens?: string }>();
  /** Each open feed's (and lane feed's) lines, and each open scan's, by the kernel's number. */
  private readonly feeds = new Map<number, Queue>();
  private readonly scans = new Map<number, Queue>();
  private readonly lanes = new Map<string, Rowed>();
  /** The kernel holds eight asks at a time and drops the rest unanswered; the waiters for a place, in order. */
  private places = 8;
  private readonly waiting: (() => void)[] = [];
  /** Desk moves told in order, and `park` and `seated` calls one at a time. */
  private moving: Promise<void> = Promise.resolve();
  private seating: Promise<void> = Promise.resolve();

  constructor(manifest?: string) {
    const path = manifest ?? join(dirname(resolve(process.argv[1] ?? "")), "taji-plugin.toml");
    this.declared = Bun.TOML.parse(readFileSync(path, "utf8")) as Declared;
    this.dir = realpathSync(dirname(resolve(path)));
    this.id = this.declared.id;
    this.version = this.declared.version;
  }

  /** The handler of the `[[kernel.verbs]]` route `route`. */
  verb(route: string, handler: VerbHandler): void {
    this.verbs.set(route, handler);
  }

  /** The handler of each read of the `[[kernel.nodes]]` path `path`, one holding `{`: its answer is the node's value,
   * kept until `changed` names the path read. */
  pull(path: string, handler: PullHandler): void {
    this.pulls.set(path, handler);
  }

  /** The handler of `product`'s reads, one a product. */
  read(product: string, handler: ReadHandler): void {
    this.reads.set(product, handler);
  }

  /** The handler of the kernel's `check`: one authenticated read, its answer ignored. */
  check(handler: () => unknown): void {
    this.onCheck = handler;
  }

  /** The handler of each sub, one call a sub. */
  stream(handler: StreamHandler): void {
    this.onStreamed = handler;
  }

  /** Told each desk the kernel makes, restores or deletes, in order; `desks` already holds the move. A throw is logged. */
  onDesk(handler: DeskHandler): void {
    this.onDeskMove = handler;
  }

  /** Told each end of a child `child` started; unset, an end is answered and dropped. */
  onEnded(handler: (ended: ChildEnded) => unknown): void {
    this.onEnd = handler;
  }

  /** Told each `park` of one of its `process` automations once that automation's turn in progress ends; the call is
   * answered when it returns. */
  onPark(handler: (park: Park) => unknown): void {
    this.onParked = handler;
  }

  /** Told each `seated` of one of its `process` automations, in a turn of that automation. */
  onSeated(handler: (turn: Turn, seated: Seated) => unknown): void {
    this.onSeat = handler;
  }

  /** The desks the kernel holds, sorted: its hello's, moved by each `desk` call since. */
  get desks(): string[] {
    return [...this.deskIds].sort();
  }

  /** A declared `[[kernel.nodes]]` path's new value. */
  set(node: string, value: unknown): void {
    send({ set: { node, value } });
  }

  /** The value at `path`, which binds one of its pulled nodes, moved: Taji drops the reads it keeps there. */
  changed(path: string): void {
    send({ changed: { path } });
  }

  /** Sets the declared `[[kernel.fields]]` `key` on `node` (`""` the root, `desk/<id>` a desk's summary) until the
   * process exits; null removes it. At most 4 KiB as JSON. */
  field(node: string, key: string, value: unknown): void {
    send({ field: { node, key, value } });
  }

  /** A row in the events log under the plugin's id: `title` at most 120 characters, `words` 1,000. */
  event(title: string, words: string | null = null, node: string | null = null): void {
    send({ event: { title, words, node, notice: false } });
  }

  /** `event`, also toasted in Taji's window where the manifest says `notices = true`, at most once every 30 s. */
  notice(title: string, words: string | null = null, node: string | null = null): void {
    send({ event: { title, words, node, notice: true } });
  }

  /** Replaces its search texts for `desk`, and `found`, shown on the desk's row; at most 16 KiB together. */
  search(desk: string, texts: string[], found: string | null = null): void {
    send({ search: { desk, texts, found } });
  }

  /** Replaces its items in the root's `busy`, which Quit names: at most 8 of 80 characters. */
  busy(items: string[]): void {
    send({ busy: { items } });
  }

  /** Rows of `sub`'s item, at most 128. */
  push(sub: number, rows: Row[]): void {
    send({ push: { sub, rows } });
  }

  /** `sub` is over: 400 and 404 the ask's own doing, 403 the plan does not stream it, any other lapsed. */
  end(sub: number, status: number, reason: string): void {
    send({ end: { sub, status, reason } });
  }

  /** Nothing is published for `sub` now (its hours); its next row resumes it. */
  shut(sub: number, reason: string): void {
    send({ shut: { sub, reason } });
  }

  /** Sends `{ask: n, <kind>: body}` and waits for its `ok`, else throws `Refused`; an ask that opens lines (`opens`,
   * the key of its ok: `feed`, `scan`, `bars`) has their queue made as its answer is read. */
  private async ask(kind: string, body: unknown, opens?: string): Promise<unknown> {
    if (this.places === 0) await new Promise<void>((place) => this.waiting.push(place));
    else this.places--;
    const n = this.asks++;
    try {
      return await new Promise<unknown>((resolve, reject) => {
        this.asking.set(n, { resolve, reject, opens });
        send({ ask: n, [kind]: body });
      });
    } finally {
      this.asking.delete(n);
      const next = this.waiting.shift();
      if (next) next();
      else this.places++;
    }
  }

  /** The hub's answer to `GET /get/<product>?<query>`, else `Refused` with the kernel's refusal; with `rows`, the
   * Arrow answer decoded. */
  get(product: string, query?: string, options?: { rows?: false }): Promise<Got>;
  get(product: string, query: string, options: { rows: true }): Promise<Batch>;
  async get(product: string, query = "", options: { rows?: boolean } = {}): Promise<Got | Batch> {
    return (await this.ask("get", { product, query, ...(options.rows && { rows: true }) })) as Got | Batch;
  }

  /** A live stream of `product` (`chains`, `depth`, `trades`), queried as a `get`: its frames until the kernel ends it
   * (`ended`), each as sent less `feed`, a `gap` before it folded in. */
  async feed(product: string, query = ""): Promise<Feed> {
    return new Lines((await this.ask("stream", { product, query }, "feed")) as Opened, (n) => this.unsubscribe(n));
  }

  /** The store's history of `product` (`bars`, `chains`, `series`, `news`) across `symbols` as of `at`, UTC seconds;
   * it buys nothing. */
  async scan(product: string, symbols: string[], at: number, ask: ScanAsk = {}): Promise<Scan> {
    const { credit = CREDIT, ...words } = ask;
    if (!(credit >= 1 && credit <= CREDIT)) throw new Refused(400, "bad_ask", `a scan's credit is 1 to ${CREDIT}, not ${credit}`);
    const opened = (await this.ask("scan", { product, symbols, at, ...words, credit }, "scan")) as Opened;
    return new Scanning(
      opened,
      (n) => {
        if (this.scans.delete(n)) send({ stop: { scan: n } });
      },
      credit,
    );
  }

  /** What the store holds of `product` (`bars`, `chains`, `series`) over `symbols`, every series where none are named. */
  async held(product: string, symbols: string[] = []): Promise<HeldSeries[]> {
    return ((await this.ask("held", { product, symbols })) as { rows: HeldSeries[] }).rows;
  }

  /** Buys `product` as `POST /fetch` does, `query` its other words, or with `quote` prices it alone, inside the verb
   * call it is made in while that call is open and bound to a desk; answers `/fetch`'s answer once the store has it. */
  async buy(product: string, query: Record<string, unknown> = {}, options: { quote?: boolean } = {}): Promise<unknown> {
    const call = calling.getStore();
    if (call === undefined) throw new Refused(400, "bad_ask", "a buy runs only inside a verb call");
    const ok = (await this.ask("buy", { call, product, query, dry_run: options.quote ?? false })) as { fetched?: unknown };
    if (!ok || !("fetched" in ok)) throw new Refused(502, "bad_answer", "the kernel's buy answer has no `fetched`");
    return ok.fetched;
  }

  /** Asks the kernel to start `argv` in the sandbox, as `[process.children]` allows; answers once it runs. Its end
   * reaches `onEnded`. */
  async child(argv: string[], grants: ChildGrants = {}): Promise<ChildId> {
    const { read = [], write = [], env = {}, net = "none" } = grants;
    return (await this.ask("child", { argv, read, write, env, net })) as ChildId;
  }

  /** Its `process` automation `<desk>/<name>`, each ask naming it. */
  automation(automation: string): Lane {
    return this.lane(automation);
  }

  private lane(automation: string): Rowed {
    let lane = this.lanes.get(automation);
    if (!lane) {
      lane = new Rowed(
        (kind, body, opens) => this.ask(kind, body, opens),
        (n) => this.unsubscribe(n),
        automation,
      );
      this.lanes.set(automation, lane);
    }
    return lane;
  }

  /** Proposes `proposal` for you to arm in Taji's window: `{key, state, digest}`. */
  async propose(proposal: Record<string, unknown>): Promise<Message> {
    return (await this.ask("propose", proposal)) as Message;
  }

  /** What an arm of `proposal` would meet now, each `{error, reason}`; empty when it is armable. */
  async checkProposal(proposal: Record<string, unknown>): Promise<{ error: string; reason: string }[]> {
    return ((await this.ask("check", proposal)) as { refusals: { error: string; reason: string }[] }).refusals;
  }

  /** Holds its own `automation`, `<desk>/<name>`, as its source: answers what the hold did. */
  async hold(automation: string, reason: string): Promise<Message> {
    return (await this.ask("hold", { automation, reason })) as Message;
  }

  /** Lifts its own hold of `automation`, never another holder's: false where it held none. */
  async release(automation: string): Promise<boolean> {
    return ((await this.ask("release", { automation })) as { released: boolean }).released;
  }

  private unsubscribe(n: number): void {
    if (this.feeds.delete(n)) send({ ask: this.asks++, unsubscribe: { feed: n } });
  }

  /** Says hello, then serves the kernel's lines until stdin closes; refuses to start when a declared call has no handler. */
  async run(): Promise<void> {
    const verbs = (this.declared.kernel?.verbs ?? []).map((verb) => verb.route).sort();
    const registered = [...this.verbs.keys()].sort();
    if (verbs.join("\n") !== registered.join("\n")) {
      exit(`it registers ${JSON.stringify(registered)}; its taji-plugin.toml declares ${JSON.stringify(verbs)}`);
    }
    const pulled = (this.declared.kernel?.nodes ?? []).map((node) => node.path).filter((path) => path.includes("{")).sort();
    const pulls = [...this.pulls.keys()].sort();
    if (pulled.join("\n") !== pulls.join("\n")) exit(`it pulls ${JSON.stringify(pulls)}; its taji-plugin.toml declares ${JSON.stringify(pulled)}`);
    const reads = (this.declared.sources ?? []).flatMap((source) => source.reads);
    const missing = [...new Set(reads.map((read) => read.product))]
      .filter((product) => !this.reads.has(product))
      .sort()
      .map((product) => `read ${product}`);
    if (reads.some((read) => read.span === "live") && !this.onStreamed) missing.push("stream");
    if (this.declared.sign_in !== undefined && !this.onCheck) missing.push("check");
    if (missing.length > 0) exit(`its taji-plugin.toml needs a handler it does not register: ${missing.join(", ")}`);
    send({ hello: PROTOCOL, id: this.id, version: this.version });
    const input = lines(Bun.stdin.stream());
    const first = await input.next();
    const kernel = hello(first.done ? "" : first.value);
    this.login = kernel.login ?? null;
    for (const desk of kernel.desks ?? []) this.deskIds.add(desk);
    this.records = kernel.records === true;
    this.replay = kernel.replay === true;
    for await (const text of input) void this.dispatch(JSON.parse(text));
    this.resubscribe([]);
  }

  /** One kernel line, run to its answer with nothing written: the messages the plugin sends for it, in order. */
  async handle(text: string): Promise<Message[]> {
    const sent: Message[] = [];
    await sink.run(sent, () => this.dispatch(JSON.parse(text)));
    return sent;
  }

  private async dispatch(msg: Message): Promise<void> {
    const id = msg.id;
    if (typeof id !== "number" || !Number.isInteger(id)) return this.unasked(msg);
    const ask = msg.read as ReadAsk | undefined;
    const handler = ask && this.reads.get(ask.product);
    const subscribe = msg.subscribe as { subs: SubAsk[] } | undefined;
    const check = this.onCheck;
    if (subscribe && this.onStreamed) {
      send({ id, ok: {} });
      this.resubscribe(subscribe.subs);
    } else if ("verb" in msg) {
      const verb = msg.verb as { route: string; args?: Record<string, unknown>; bindings?: Record<string, unknown> };
      const serve = this.verbs.get(verb.route);
      if (!serve) send(refusal(id, new Refused(404, "no_verb", `no [[kernel.verbs]] declares \`${verb.route}\``), this.dir));
      else await calling.run(id, () => answer(id, () => serve(verb.args ?? {}, verb.bindings ?? {}), this.dir));
    } else if (ask && handler) {
      await answer(
        id,
        async () => {
          const ok = await handler(ask);
          return Array.isArray(ok) ? { rows: ok } : ok;
        },
        this.dir,
      );
    } else if ("check" in msg && check) {
      await answer(
        id,
        async () => {
          await check();
          return {};
        },
        this.dir,
      );
    } else if ("node" in msg) {
      const node = msg.node as PullRead;
      const pull = this.pulls.get(node.path);
      if (!pull) send(refusal(id, new Refused(404, "no_node", `no pull answers the [[kernel.nodes]] path \`${node.path}\``), this.dir));
      else await answer(id, () => pull({ path: node.path, bindings: node.bindings ?? {}, query: node.query ?? {} }), this.dir);
    } else if ("desk" in msg) await this.desk(id, msg.desk);
    else if ("ended" in msg) {
      const ended = msg.ended as ChildEnded;
      const hook = this.onEnd;
      if (hook) await told(() => hook(ended));
      send({ id, ok: null });
    } else if ("park" in msg || "seated" in msg) await this.seat(id, msg);
    else unknownKind(id, msg);
  }

  private async desk(id: number, body: unknown): Promise<void> {
    const moves = body && typeof body === "object" ? Object.entries(body) : [];
    const [kind, desk] = moves.length === 1 ? (moves[0] as [string, unknown]) : [];
    if (!(kind === "made" || kind === "restored" || kind === "deleted") || typeof desk !== "string") {
      send({ id, refusal: { status: 400, error: "bad_ask", reason: "a `desk` call is {made | restored | deleted: <desk id>}" } });
      return;
    }
    const before = this.moving;
    let moved = () => {};
    this.moving = new Promise((done) => (moved = done));
    await before;
    try {
      if (kind === "deleted") this.deskIds.delete(desk);
      else this.deskIds.add(desk);
      const hook = this.onDeskMove;
      if (hook) await told(() => hook(kind, desk));
      send({ id, ok: null });
    } finally {
      moved();
    }
  }

  /** A `park` or `seated` call, run once those before it have been answered. */
  private async seat(id: number, msg: Message): Promise<void> {
    const before = this.seating;
    let seated = () => {};
    this.seating = new Promise((done) => (seated = done));
    await before;
    try {
      if ("park" in msg) {
        const park = msg.park as Park;
        const hook = this.onParked;
        await this.lane(park.automation).between(() => hook && told(() => hook(park)));
      } else {
        const seat = msg.seated as Seated;
        const lane = this.lane(seat.automation);
        lane.seated = seat;
        const hook = this.onSeat;
        await lane.between(() => hook && told(() => hook(new Turning(lane), seat)));
      }
      send({ id, ok: null });
    } finally {
      seated();
    }
  }

  /** A kernel line with no `id`: an ask's answer, a feed's or a scan's line; any other is ignored. */
  private unasked(msg: Message): void {
    if ("ask" in msg) return this.answered(msg);
    for (const [key, lines] of [
      ["feed", this.feeds],
      ["bars", this.feeds],
      ["scan", this.scans],
    ] as const) {
      const n = msg[key];
      if (typeof n !== "number") continue;
      const queue = lines.get(n);
      if ("end" in msg) lines.delete(n);
      queue?.push(msg);
      return;
    }
  }

  /** The kernel's answer to an ask of this plugin's: one that opens lines has their queue made before the next line. */
  private answered(msg: Message): void {
    const asked = typeof msg.ask === "number" ? this.asking.get(msg.ask) : undefined;
    if (!asked) return;
    if ("ok" in msg) {
      if (!asked.opens) return asked.resolve(msg.ok);
      const n = (msg.ok as Message | null)?.[asked.opens];
      if (typeof n !== "number") return asked.reject(new Refused(502, "bad_answer", `the kernel's answer has no \`${asked.opens}\``));
      const queue = new Queue();
      (asked.opens === "scan" ? this.scans : this.feeds).set(n, queue);
      asked.resolve({ n, queue } satisfies Opened);
    } else if ("refusal" in msg) asked.reject(refused(msg.refusal));
  }

  private resubscribe(subs: SubAsk[]): void {
    const kept = new Set(subs.map((sub) => sub.sub));
    for (const [sub, stop] of this.streams) {
      if (kept.has(sub)) continue;
      this.streams.delete(sub);
      stop.abort();
    }
    for (const sub of subs) {
      if (this.streams.has(sub.sub)) continue;
      const stop = new AbortController();
      this.streams.set(sub.sub, stop);
      void this.serve({ ...sub, signal: stop.signal });
    }
  }

  private async serve(sub: Sub): Promise<void> {
    const opened: { close(): void }[] = [];
    const close = () => {
      for (const lines of opened) lines.close();
    };
    sub.signal.addEventListener("abort", close);
    try {
      await opening.run(opened, () => this.onStreamed?.(sub));
    } catch (e) {
      // Past its abort the kernel has dropped the sub: there is nothing to end.
      if (!sub.signal.aborted) this.end(sub.sub, 500, clip(thrown(e)));
    } finally {
      close();
    }
  }
}

/** The plugin of `manifest`, by default the `taji-plugin.toml` beside the script. */
export function plugin(manifest?: string): Plugin {
  return new Plugin(manifest);
}
