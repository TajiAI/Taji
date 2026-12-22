// The nine tools as two functions over the wire: `list` and `call`. `server.ts` wraps them as MCP request
// handlers for the stdio bridge, and `cli.ts` calls them from a shell. Every client sees the same fixed list,
// whatever plugins Taji runs, and nothing here computes — a judgement stays outside.
import type { Body } from "./budget";
import { catalog, type Scope, unbudgeted } from "./catalog";
import { blocks, calling, hear, stamps } from "./provenance";
import {
  type Act,
  agentToken,
  type Answer,
  type Frame,
  type Image,
  Interrupted,
  type Listed,
  type Opened,
  NotListening,
  NotTaji,
  tools,
  Unauthorized,
  type Wait,
  type Wire,
  wire,
  type ClientHeader,
  wireToken,
} from "./wire";
import Ajv, { type ErrorObject, type ValidateFunction } from "ajv";

/** The nodes an order verb's 202 names: a draft, an account, an order, a position. */
const TRADE = /^trading\/([^/]+)\/(?:draft|account|orders\/[^/]+|positions\/[^/]+)$/;
/** The one draft-placing route: its `rev` makes a retry idempotent. */
const DRAFT_PLACE = /^\/verb\/trading\/[^/]+\/draft\/place$/;
/** The three order-opening doors: each takes a sender-minted UUIDv7 `intent_id` so retries place at most once. */
const ORDER_DOOR = /^\/verb\/trading\/(?:orders\/[^/]+\/place|[^/]+\/draft\/place|[^/]+\/account\/market)$/;
/** One order's node path, returned on a 200 repeat of an already-journaled `intent_id`. */
const ORDER_NODE = /^trading\/[^/]+\/orders\/[^/]+$/;
/** The states past which an order does not move. */
const ENDED = new Set(["Filled", "Canceled", "Expired", "Rejected", "TerminalPartial"]);

type Row = Record<string, unknown>;

/** The price an order's row holds where a reprice of `leg` and `tranche` moves it: its own, or that exit's. */
function priceAt(row: Row, { leg, tranche }: Row): unknown {
  if (!leg) return row.price_now ?? row.limit_now;
  const at = tranche ?? 0;
  return ((row.held ?? []) as Row[]).find((one) => one.leg === leg && (one.tranche ?? at) === at)?.price;
}

/** One UUIDv7 per RFC 9562 §5.7: 48-bit Unix ms, version 7, variant 10, the rest random. */
function uuidV7(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  const ms = BigInt(Date.now());
  bytes[0] = Number((ms >> 40n) & 0xffn);
  bytes[1] = Number((ms >> 32n) & 0xffn);
  bytes[2] = Number((ms >> 24n) & 0xffn);
  bytes[3] = Number((ms >> 16n) & 0xffn);
  bytes[4] = Number((ms >> 8n) & 0xffn);
  bytes[5] = Number(ms & 0xffn);
  bytes[6] = ((bytes[6] ?? 0) & 0x0f) | 0x70;
  bytes[8] = ((bytes[8] ?? 0) & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

export { blocks };

/**
 * `wire` noting each `x-taji-untrusted` entry its answers carry into `heard`, else the running call's set. One object for
 * every call where `heard` is unset: the catalog keeps its read per `Wire`.
 */
function noting(wire: Wire, heard?: Set<string>): Wire {
  const note = async (asked: Promise<Answer>) => {
    const got = await asked;
    if (got.untrusted !== undefined) hear(stamps(got.untrusted), heard);
    return got;
  };
  return {
    ...wire,
    read: (path) => note(wire.read(path)),
    get: (route) => note(wire.get(route)),
    verb: (node, verb, body) => note(wire.verb(node, verb, body)),
    post: (route, body, signal) => note(wire.post(route, body, signal)),
  };
}

/** Frames arrive in a burst: after the first, this long for the rest of them. */
const SETTLE_MS = 300;

type Watcher = (event: "changed" | "failed" | "reread", frame: Frame) => void;

/** What a waiter answers: a frame's path, words and `seq`, never a carried value (the agent reads the node). */
type Heard = { event: string; path: string; seq?: number; err?: string; record?: string };
const heard = (event: string, { path, seq, err, record }: Frame): Heard => ({ event, path, seq, err, record });

/** How many frames the bridge keeps for `wait since`: the kernel's own ring's depth. */
const RING = 4096;

/** The `/ws/live` socket's first wait before reopening, and its ceiling. */
const RECONNECT_MS = 250;
const RECONNECT_MAX_MS = 30_000;
const UNAUTHORIZED = 4401;

const after = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** What a tool call answers, in the MCP content shape both callers hand on. */
export type ToolAnswer = { content: ({ type: "text"; text: string } | Image)[]; isError?: true };

export function said(text: string, isError?: true): ToolAnswer {
  return { content: [{ type: "text" as const, text }], ...(isError ? { isError } : {}) };
}

/** The SDK's own validator at its own options. */
const ajv = new Ajv({ strict: false, allErrors: true, verbose: true });

/** Each tool's published `inputSchema`, compiled once, by name. */
const validators = new Map<string, ValidateFunction>();

const TYPE_WORDS: Record<string, string> = {
  integer: "an integer",
  string: "a string",
  number: "a number",
  boolean: "a boolean",
  object: "an object",
  array: "an array",
};

/**
 * The call's arguments against the tool's own published schema, before anything
 * is read or posted: `undefined` when they pass, else one clause per error, each
 * naming the argument in the tool's own words.
 */
function malformed(tool: Listed, args: Record<string, unknown>): string[] | undefined {
  let validate = validators.get(tool.name);
  if (!validate) {
    validate = ajv.compile(tool.inputSchema);
    validators.set(tool.name, validate);
  }
  if (validate(args)) return undefined;
  return (validate.errors ?? []).map((error: ErrorObject) => {
    const params = error.params as Record<string, unknown>;
    const path = error.instancePath.split("/").filter(Boolean);
    const key = (child?: unknown) => [...path, ...(child === undefined ? [] : [String(child)])].join(".");
    switch (error.keyword) {
      case "additionalProperties": {
        const holder = (error.parentSchema ?? {}) as Record<string, unknown>;
        const required = (holder.required as string[] | undefined) ?? [];
        const takes = Object.keys((holder.properties as Record<string, unknown> | undefined) ?? {})
          .map((name) => (required.includes(name) ? `${name}*` : name))
          .join(", ");
        return `unknown argument \`${key(params.additionalProperty)}\`; it takes ${takes}`;
      }
      case "required":
        return `\`${key(params.missingProperty)}\` is required`;
      case "enum":
        return `\`${key()}\` must be one of ${(params.allowedValues as unknown[]).map(String).join(" | ")}`;
      case "type":
        return `\`${key()}\` must be ${String(params.type)
          .split(",")
          .map((type) => TYPE_WORDS[type] ?? type)
          .join(" or ")}`;
      default:
        return key() ? `\`${key()}\` ${error.message}` : String(error.message);
    }
  });
}

export type TajiTools = {
  /** The tools, the same list whatever Taji runs. */
  list(): Listed[];
  /** `cancelled` is the host's `notifications/cancelled` for this request: once it has fired, nothing is sent. */
  call(name: string, args: Record<string, unknown>, cancelled?: AbortSignal): Promise<ToolAnswer>;
  /** A read through the same boot-and-retry path, for the bridge's own picker. */
  read(path: string): Promise<Answer>;
  /** One `read` without the 24 KB budget; `all` follows `meta.cursor` to the last page and joins the rows. `untrusted` is every distinct stamp entry its answers carried. */
  get(args: { route: string; query?: Record<string, unknown> }, all: boolean): Promise<{ body: Body | Image; untrusted: string[] }>;
  /** Hang up the `/ws/live` socket. */
  close(): void;
};

/**
 * `scope` is what `token` holds, `agent` (the default) or `local`: the
 * catalog lists the routes it opens and a 401 re-reads that token's file. `boot`, when
 * given, starts Taji for a request that finds nothing listening; without it that
 * request fails. `onGone` hears that Taji went away for good. A failed frame is
 * written to stderr, the stdio host's log.
 */
/** How often a long call says it is still working. */
export const PROGRESS_MS = 2_000;

/** What a call of tool `name` with `args` is doing, as its progress says it; `undefined` for a call that answers at once. */
export function phase(name: string, args: Record<string, unknown>): string | undefined {
  if (name !== "call" && name !== "commit") return undefined;
  const route = typeof args.route === "string" ? args.route.split("?")[0] ?? "" : "";
  if (/plugins\/[^/]+\/provisional$/.test(route)) {
    const packages = (args.body as { packages?: Record<string, unknown> } | undefined)?.packages;
    return packages && Object.keys(packages).length > 0 ? "Installing packages, then bundling" : "Bundling";
  }
  if (/plugins\/[^/]+\/(write|edit|check)$|layout\/keep$/.test(route)) return "Checking";
  if (/studies\/run$|playbooks\/[^/]+\/run$/.test(route)) return "Reading data";
  return undefined;
}

/** MCP's `notifications/progress` for `token`: one now, then one each `everyMs` until the answer stops them. */
export function progressing(
  notify: (notification: { method: "notifications/progress"; params: Record<string, unknown> }) => Promise<void>,
  token: string | number,
  message: string,
  everyMs = PROGRESS_MS,
): () => void {
  let progress = 0;
  const tell = () => void notify({ method: "notifications/progress", params: { progressToken: token, progress: progress++, message } }).catch(() => undefined);
  tell();
  const timer = setInterval(tell, everyMs);
  return () => clearInterval(timer);
}

export function tajiTools(opts: {
  port: number | (() => number);
  token: string;
  scope?: Scope;
  boot?: () => Promise<void>;
  onGone?: () => void | Promise<unknown>;
  reconnect?: (run: () => void, ms: number) => unknown;
  onWait?: (path: string) => void;
  client?: () => ClientHeader | undefined;
}): TajiTools {
  let token = opts.token;
  const scope = opts.scope ?? "agent";
  const reread = scope === "local" ? wireToken : agentToken;
  const taji = wire(opts.port, () => token, undefined, opts.client);
  /** How long a 202 call waits on `/ws/live` for the venue's own answer. */
  const outcomeWaitMs = Number(process.env.TAJI_OUTCOME_WAIT_MS ?? 15_000);

  /** `proved()`'s one proof, dropped once Taji may have gone: a request that failed, or the end of `/ws/live`. */
  let proof: Promise<void> | undefined;
  /** What listens has proved it holds this client's token, which is sent to nothing else; a relaunch's is re-read once. */
  function proved(): Promise<void> {
    proof ??= taji
      .prove()
      .catch((err: unknown) => {
        const held = token;
        if (err instanceof NotTaji) token = reread();
        if (token === held) throw err;
        return taji.prove();
      })
      .catch((err: unknown) => {
        proof = undefined;
        throw err;
      });
    return proof;
  }

  /** `call` on a token proved held. A 401 means Taji relaunched since the token was read: read it again, once. */
  async function authorized<T>(call: () => Promise<T>): Promise<T> {
    await proved();
    const sent = token;
    try {
      return await call();
    } catch (err) {
      proof = undefined;
      if (!(err instanceof Unauthorized)) throw err;
      if (token === sent) token = reread();
      if (token === sent) throw err;
      await proved();
      return call();
    }
  }

  /** The wire, each request re-reading the token once on a 401: a call starts with no read of its own. */
  const authed: Wire = {
    root: () => authorized(() => taji.root()),
    prove: () => taji.prove(),
    read: (path) => authorized(() => taji.read(path)),
    get: (route) => authorized(() => taji.get(route)),
    verb: (node, verb, body) => authorized(() => taji.verb(node, verb, body)),
    post: (route, body, signal) => authorized(() => taji.post(route, body, signal)),
    changes: (...args) => taji.changes(...args),
  };

  /** The authed wire as a tool call sees it: each answer's `x-taji-untrusted` noted for the call. */
  const noted = noting(authed);

  /**
   * A request on the authed wire. A refused connect boots Taji, when this host may, and the request is sent again on
   * the new Taji's `/ws/live` socket, so a 202 hears its outcome; either way a Taji whose proof still stands, one that
   * did not go under the call, gets the socket.
   */
  async function up<T>(call: () => Promise<T>): Promise<T> {
    let answer: T;
    try {
      answer = await call();
    } catch (err) {
      if (!(err instanceof NotListening) || !opts.boot) throw err;
      await opts.boot();
      token = reread();
      await listen();
      answer = await call();
    }
    if (proof) listen();
    return answer;
  }

  /** The calls waiting on an outcome. Callbacks, so the socket reader never waits. */
  const waiters = new Set<Watcher>();
  /**
   * Run at a `hello` that says `resync` or at a `lagged` frame: frames were lost,
   * so every waiter hears `reread` and reads its node again.
   */
  const rereads = new Set<() => void>();
  /** Run once `/ws/live` cannot be reopened: Taji went away, and each `wait` says so. */
  const stops = new Set<() => void>();

  /**
   * Collect every frame from now on. Opened BEFORE the post: a
   * refusal can frame before the 202 that earned it has answered.
   */
  function watch() {
    const frames: Omit<Heard, "seq">[] = [];
    let woke: (() => void) | undefined;
    const watcher: Watcher = (event, frame) => {
      const { seq: _, ...words } = heard(event, frame);
      frames.push(words);
      woke?.();
    };
    waiters.add(watcher);
    const reread = () => watcher("reread", { path: "" });
    rereads.add(reread);
    return {
      stop: () => {
        waiters.delete(watcher);
        rereads.delete(reread);
      },
      /**
       * The frames the verb earned, or `undefined` when the bound ran out first: those at or under `node`, and a
       * reread; the rest are other changes heard meanwhile.
       */
      async settled(node: string) {
        const deadline = Date.now() + outcomeWaitMs;
        const earned = () =>
          frames.filter((one) => one.event === "reread" || one.path === node || one.path.startsWith(`${node}/`));
        let out = false;
        const bound = after(outcomeWaitMs).then(() => {
          out = true;
        });
        while (earned().length === 0 && !out) {
          await Promise.race([
            new Promise<void>((resolve) => {
              woke = resolve;
            }),
            bound,
          ]);
        }
        if (earned().length === 0) return undefined;
        await after(Math.max(0, Math.min(SETTLE_MS, deadline - Date.now())));
        return earned();
      },
      /** The first answer `ready` gives, asked again at each frame, or `undefined` when the bound runs out first. */
      async until<T>(ready: (heard: Omit<Heard, "seq">[]) => Promise<T | undefined>): Promise<T | undefined> {
        let out = false;
        const bound = after(outcomeWaitMs).then(() => {
          out = true;
        });
        for (;;) {
          const seen = frames.length;
          const got = await ready(frames);
          if (got !== undefined || out) return got;
          if (frames.length === seen) {
            await Promise.race([
              new Promise<void>((resolve) => {
                woke = resolve;
              }),
              bound,
            ]);
          }
        }
      },
    };
  }

  /**
   * The frames heard on this bridge's sockets, newest last, for `wait since`; `floor` is the `seq` from
   * which it holds every one (the first `hello`, a reread or an eviction), `undefined` before any `hello`.
   */
  const ring: { seq: number; event: "changed" | "failed"; frame: Frame }[] = [];
  let floor: number | undefined;
  /** The newest `seq` heard, the next socket's `since`. */
  let last: number | undefined;
  /** The `since` waits begun before any `hello`, checked against the ring at the first. */
  const held = new Set<() => void>();
  /** Settles at the first socket's `hello`, or its end without one. */
  let opened!: () => void;
  const helloed = new Promise<void>((resolve) => {
    opened = resolve;
  });
  /** The same, for the newest socket. */
  let greeted!: Promise<void>;
  const under = (path: string, frame: Frame) => frame.path === path || frame.path?.startsWith(`${path}/`);

  /**
   * Block for the first frame under `path`, `stopped` when Taji goes away, or `timeout` at the bound. The
   * waiter joins the set the outcome wait uses and is registered before the call
   * returns control, so a change that lands during the call is still heard.
   * Given `since`, the ring's first frame under `path` after it answers at once,
   * and a `since` from before the ring holds everything answers `reread`.
   */
  const waitFor: Wait = (path, timeoutMs, since) =>
    new Promise((resolve) => {
      let answered = false;
      const done = (answer: Heard) => {
        answered = true;
        clearTimeout(timer);
        waiters.delete(watcher);
        rereads.delete(reread);
        stops.delete(stopped);
        held.delete(caught);
        resolve(answer);
      };
      /** The ring's answer for `since`, once a `hello` has set its floor. */
      const caught = () => {
        if (since === undefined || floor === undefined) return;
        if (since < floor) return done({ event: "reread", path, seq: last });
        const kept = ring.find((one) => one.seq > since && under(path, one.frame));
        if (kept) done(heard(kept.event, kept.frame));
      };
      const reread = () => done({ event: "reread", path, seq: last });
      const stopped = () => done({ event: "stopped", path, seq: last });
      const watcher: Watcher = (event, frame) => {
        // A frame at or before `since` was the agent's already.
        if (since !== undefined && frame.seq !== undefined && frame.seq <= since) return;
        if (under(path, frame)) done(heard(event, frame));
      };
      // A `since` with no `hello` yet (a fresh bridge, an agent's seq from before it) is checked at the first one;
      // a bound that runs out first never learned what came after it, so it answers `reread`.
      const timer = setTimeout(
        () => done({ event: since !== undefined && floor === undefined ? "reread" : "timeout", path, seq: last }),
        timeoutMs,
      );
      caught();
      if (answered) return;
      if (since !== undefined && floor === undefined) held.add(caught);
      waiters.add(watcher);
      rereads.add(reread);
      stops.add(stopped);
      opts.onWait?.(path);
    });

  /**
   * What a 202 settled to: the kernel's answer, the frames the verb earned at or under `node`, and the node they
   * left behind, read back off the wire. Bounded — a verb that has not settled
   * yet is `pending`, and `wait` hears the rest.
   */
  async function outcome(
    taji: Wire,
    watching: ReturnType<typeof watch>,
    answered: object,
    node: string,
    route: string,
    body: unknown,
  ): Promise<string> {
    const trade = TRADE.exec(node);
    if (trade) return tradeOutcome(taji, watching, answered, node, route, (body ?? {}) as Row, trade[1]!);
    const frames = await watching.settled(node);
    if (!frames) {
      return (
        `${JSON.stringify({ ...answered, outcome: "pending", frames: [] })}\n` +
        `no answer within ${outcomeWaitMs / 1000} s; \`wait\` on the node, then \`read\` it`
      );
    }
    // A node the verb consumed (a placed draft) reads no outcome; the kernel's answer still names what it made.
    const read = await taji.read(node);
    return JSON.stringify({ ...answered, ...(read.status === 200 ? { outcome: read.body } : {}), frames });
  }

  /**
   * What an order verb's 202 settled to: the order's own row, which the venue's answer lands on, not the draft or
   * position the verb named. A refusal throws in the venue's words; a venue that has not answered within the bound
   * is `sent`, never placed. A reprice frames its order before the venue answers: its row answers once it holds the
   * price `body` asks for.
   */
  async function tradeOutcome(
    taji: Wire,
    watching: ReturnType<typeof watch>,
    answered: object,
    node: string,
    route: string,
    body: Row,
    acct: string,
  ): Promise<string> {
    const { intent_id: intent } = answered as { intent_id?: string };
    const verb = route.split("/").at(-1)!;
    const orders = `trading/${acct}/orders`;
    const order = intent ? `${orders}/${intent}` : node;
    // A place's draft changes at once, and `account` always does: only the order's own frames answer, and a
    // refusal framed on the draft or the verb's node.
    const changes = [order];
    const refusals = [order, node];
    const within = (path: string, base: string) => path === base || path.startsWith(`${base}/`);
    const word = verb === "market" ? "order" : verb;
    const rowOf = async (path: string) => {
      const read = await taji.read(path);
      return read.status === 200 ? (read.body as Row) : undefined;
    };
    const ready = async (heard: Omit<Heard, "seq">[]) => {
      const mine = heard.filter((one) =>
        (one.event === "failed" ? refusals : changes).some((base) => within(one.path, base)),
      );
      const failed = mine.find((one) => one.event === "failed");
      if (failed) return { words: failed.err ?? failed.path, frames: mine };
      // An exit's refusal may be framed on its item's plan alone.
      const plans = `trading/${acct}/plans`;
      const refused = body.leg ? heard.filter((one) => one.event === "failed" && within(one.path, plans)) : [];
      const item = refused.length > 0 ? (await rowOf(order))?.item : undefined;
      const unmoved = refused.find((one) => decodeURIComponent(one.path) === `${plans}/${item}`);
      if (unmoved) return { words: unmoved.err ?? unmoved.path, frames: mine };
      if (mine.length === 0 && !heard.some((one) => one.event === "reread")) return undefined;
      if (order.startsWith(`${orders}/`)) {
        let row = await rowOf(order);
        // Where the venue moves no order in place, the one placed in its stead holds the price.
        if (verb === "reprice" && row?.successor) row = await rowOf(`${orders}/${row.successor}`);
        const state = String(row?.state);
        if (state === "Rejected") return { words: String(row?.why ?? row?.answer), row, frames: mine };
        // A plan leg's id reads no row: the frame is a cancel's or a reprice's whole answer.
        if (row === undefined && (verb === "cancel" || verb === "reprice")) return { row, frames: mine };
        if (row === undefined || state === "PendingIntent") return undefined;
        // A cancel has answered once its order has ended.
        if (verb === "cancel" && !ENDED.has(state)) return undefined;
        // A reprice, once the price moved or the order ended first; a cancel may be its own, its successor not placed yet.
        const over = !body.leg && ENDED.has(state) && state !== "Canceled";
        if (verb === "reprice" && !over && Number(priceAt(row, body) ?? Number.NaN) !== Number(body.price)) return undefined;
        return { row, frames: mine };
      }
      return undefined;
    };
    const settled = await watching.until(ready);
    if (settled?.words !== undefined) {
      throw new Error(`${word} refused: ${settled.words}${intent ? ` (intent_id ${intent})` : ""}`);
    }
    if (!settled) {
      return (
        `${JSON.stringify({ ...answered, outcome: "pending", frames: [] })}\n` +
        `sent; no answer from ${acct} yet${intent ? ` (intent_id ${intent})` : ""}; \`read\` ${order} for its state`
      );
    }
    return JSON.stringify({ ...answered, ...(settled.row ? { outcome: settled.row } : {}), frames: settled.frames });
  }

  // One `/ws/live` socket per host, opened at the first request Taji answers and
  // cut by `close()`. A socket that ends is reopened; one that cannot be means
  // Taji went away: a host that boots stays open, and its next request boots Taji again and listens
  // anew; one that cannot boot is gone.
  const hangUp = new AbortController();
  let listening = false;
  /** The wait before reopening the socket: doubled per end, reset by a frame. */
  let backoff = RECONNECT_MS;
  /** Whether the next reopen after a close is at once: once per frame heard. */
  let prompt = true;
  /** One frame heard: the ring, then every waiter. */
  function hear(event: "changed" | "failed", frame: Frame) {
    if (frame.seq !== undefined) {
      last = Math.max(last ?? frame.seq, frame.seq);
      // A waiter never answers a carried value: the ring keeps none (a link's is 4.5 KB).
      const { value: _value, node: _node, ...kept } = frame;
      ring.push({ seq: frame.seq, event, frame: kept });
      if (ring.length > RING) floor = ring.shift()!.seq;
    }
    for (const waiter of waiters) waiter(event, frame);
  }
  /** Reopen after `backoff`, doubling it. */
  const schedule = opts.reconnect ?? ((run: () => void, ms: number) => setTimeout(run, ms));
  function later() {
    listening = false;
    schedule(() => void (hangUp.signal.aborted || listen()), backoff);
    backoff = Math.min(backoff * 2, RECONNECT_MAX_MS);
  }
  function listen(): Promise<void> {
    if (listening) return greeted;
    listening = true;
    let said!: () => void;
    greeted = new Promise<void>((resolve) => {
      said = resolve;
    });
    authorized(() =>
      taji.changes(
        (event, frame) => {
          backoff = RECONNECT_MS;
          prompt = true;
          if (event === "failed") console.error(`taji: ${frame.path} failed: ${frame.err}`);
          hear(event, frame);
        },
        hangUp.signal,
        (hello: Opened) => {
          last = Math.max(last ?? hello.seq, hello.seq);
          opened();
          said();
          if (hello.reread) {
            // Frames were lost before `seq`: the ring answers nothing older, and every waiter reads again.
            ring.length = 0;
            floor = hello.seq;
            for (const reread of rereads) reread();
          } else {
            floor ??= hello.seq;
            for (const path of hello.paths ?? []) hear("changed", { path, seq: hello.seq });
          }
          for (const check of held) {
            held.delete(check);
            check();
          }
        },
        last,
      ),
    )
      .catch((err: unknown) => {
        if (!opts.boot && !hangUp.signal.aborted) console.error(err);
      })
      .then((code) => {
        proof = undefined;
        opened();
        said();
        if (hangUp.signal.aborted) return;
        // Up, but the socket ended (a frame unread 30 s, say): reopened, at once unless the last
        // socket heard no frame, with `since` the newest `seq` heard, so the new hello
        // names the paths missed, or says `resync` and every waiter hears `reread`.
        if (code !== undefined && code !== UNAUTHORIZED) {
          if (!prompt) return later();
          prompt = false;
          listening = false;
          return void listen();
        }
        for (const stopped of stops) stopped();
        if (opts.boot) {
          listening = false;
          return;
        }
        return opts.onGone?.();
      });
    return greeted;
  }

  /**
   * One catalog route posted (`call`, `commit`, `stage`, `order`): a refusal throws with its status, a park is named as one,
   * and a 202 naming a node waits on that node's frames.
   */
  const act: Act = async (route, body) => {
    // The call's set taken before any wait: an outcome's read may run from a frame's callback, outside the call's context.
    const heard = calling.getStore();
    const taji = heard ? noting(authed, heard) : authed;
    if (scope === "agent" && DRAFT_PLACE.test(route)) {
      const rev = (body as { rev?: unknown } | undefined)?.rev;
      if (typeof rev !== "string" || rev.trim().length === 0) {
        throw new Error(`${route} requires the staged draft's \`rev\``);
      }
    }
    let sentBody = body;
    let intentId: string | undefined;
    if (ORDER_DOOR.test(route)) {
      const obj = body && typeof body === "object" && !Array.isArray(body) ? (body as Record<string, unknown>) : {};
      if (typeof obj.intent_id === "string" && obj.intent_id.length > 0) {
        intentId = obj.intent_id;
      } else {
        intentId = uuidV7();
        sentBody = { ...obj, intent_id: intentId };
      }
    }
    // Opened before the post: a refusal can frame before the 202 that earned it has answered.
    const watching = watch();
    // Thrown once the POST may have been read: never a `NotListening`, which `up` answers by sending it again.
    const gone = (err: unknown): err is Error => err instanceof NotListening || err instanceof NotTaji;
    const unknown = (what: string, err: Error) => {
      const acct = /^\/verb\/trading\/(?!orders\/)([^/]+)\//.exec(route)?.[1];
      const look = route.startsWith("/verb/trading/") ? `read/trading/${acct ?? "<acct>"}/orders` : "what it changes";
      const next = intentId
        ? `send the same body again (intent_id ${intentId}): Taji places it at most once, or read ${look}`
        : `read ${look} before acting again`;
      return new Error(
        `${route} was sent and ${what}, so it is not sent again: its outcome is unknown; ${next} (${err.message})`,
      );
    };
    try {
      const { status, body: answered } = await taji.post(route, sentBody).catch((err: unknown) => {
        throw err instanceof Interrupted ? unknown("its answer lost", err) : err;
      });
      if (status !== 200 && status !== 202) throw new Error(`${status} ${JSON.stringify(answered)}`);
      const { approval, node, intent_id } = (answered ?? {}) as {
        approval?: unknown;
        node?: unknown;
        intent_id?: unknown;
      };
      if (status === 202 && approval) {
        return (
          `${JSON.stringify(answered)}\nheld for the user's approval in Taji's window; ` +
          "`wait` on `approvals`, then `read` `read/approvals/<id>` for its state and result"
        );
      }
      if (status === 202 && typeof node === "string") {
        return await outcome(taji, watching, answered as object, node, route, sentBody).catch((err: unknown) => {
          throw gone(err) ? unknown(`answered ${JSON.stringify(answered)}`, err) : err;
        });
      }
      if (status === 200 && typeof intent_id === "string" && typeof node === "string" && ORDER_NODE.test(node)) {
        const read = await taji.read(node).catch((err: unknown) => {
          throw gone(err) ? unknown(`answered ${JSON.stringify(answered)}`, err) : err;
        });
        return JSON.stringify({ ...(answered as object), ...(read.status === 200 ? { outcome: read.body } : {}) });
      }
      return JSON.stringify(answered);
    } finally {
      watching.stop();
    }
  };

  const listed = tools(waitFor, act, scope);

  return {
    list: () => listed,
    read: (path) => up(() => authed.read(path)),
    get: (args, all) =>
      up(async () => {
        const heard = new Set<string>();
        const body = await unbudgeted(noting(authed, heard), args, all, scope);
        return { body, untrusted: [...heard] };
      }),
    close: () => hangUp.abort(),
    async call(name, args, cancelled) {
      const heard = new Set<string>();
      try {
        const tool = listed.find((candidate) => candidate.name === name);
        if (!tool) return said(`no such tool: ${name}`, true);
        const refused = malformed(tool, args);
        if (refused) return said(`${name}: ${refused.join("; ")}`, true);
        // `wait` reads nothing itself: with no socket, a call opens `/ws/live` behind the proof, booting Taji where
        // this host may, and the catalog's read, so a call cancelled before then sends nothing.
        if (!listening) await up(() => proved().then(() => catalog(noted)));
        // `wait` names its own seq. Any other answer's, taken after the first hello and before the request, is at
        // most the kernel's then: every change the kernel makes after it frames later on this socket, so
        // `wait since` finds it in the ring.
        const seq = name === "wait" ? undefined : await helloed.then(() => last);
        // The host cancels with the request unread by the kernel; one already posted runs on, as any host's does.
        if (cancelled?.aborted) return said(`${name} was cancelled before it was sent; nothing was sent`, true);
        const got = await up(() => calling.run(heard, () => tool.answer(noted, args)));
        const answer: ToolAnswer = typeof got === "string" ? said(got) : { content: [got] };
        for (const text of blocks(heard)) answer.content.push({ type: "text", text });
        if (seq !== undefined) answer.content.push({ type: "text", text: `seq: ${seq}` });
        return answer;
      } catch (err) {
        const refused = said(String(err instanceof Error ? err.message : err), true);
        for (const text of blocks(heard)) refused.content.push({ type: "text", text });
        return refused;
      }
    },
  };
}
