export declare const PROTOCOL = "taji-plugin/1";
/** The longest line either way, before its newline; a longer one ends the session. */
export declare const MAX_LINE: number;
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
    spans: {
        from: number;
        to: number;
        session: string | null;
    }[];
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
export declare class Decision {
    readonly id: string;
    readonly decision: string;
    readonly detail: unknown;
    intents: Intent[];
    /** The intent ids a place was answered for. */
    placed: string[];
    constructor(id: string, decision: string, detail?: unknown);
    /** `order` under a new intent id. */
    order(order: unknown): this;
    get intentIds(): string[];
}
/** A handler's refusal: `status` 400 to 599, `error` `^[a-z_]+$`, `reason` a sentence. */
export declare class Refused extends Error {
    readonly status: number;
    readonly error: string;
    readonly reason: string;
    constructor(status: number, error: string, reason: string);
}
export declare const now: () => number;
/** `http://<the relay's host:port>/http/<host>`: a vendor's `host[:port]` as a REST client's base URL. */
export declare function relayHttp(host: string): string;
/** `ws://<the relay's host:port>/ws/<host><path>`: a vendor's stream URL, `path` starting with `/`. */
export declare function relayWs(host: string, path: string): string;
/** A `WebSocket` to `url` through the plugin's proxy, which allows only its declared `net.hosts` (or its relay, for a
 * `relayWs` url). Without a proxy (an unsandboxed dev plugin) it connects directly. */
export declare function socket(url: string | URL): WebSocket;
export declare class Plugin {
    readonly id: string;
    readonly version: string;
    /** The hello's login: null while unlinked, and for a plugin with no `[sign_in]`. */
    login: Login | null;
    /** Whether the kernel keeps desk record folders on this boot: false on a snapshot or stateless one. */
    records: boolean;
    /** Whether the feeds are played from fixtures, as fast as they are read (`taji plugin check`): wait for a batch or the feed's end, never a clock. */
    replay: boolean;
    private readonly declared;
    /** The plugin's directory, its manifest's, real: where its own files are. */
    private readonly dir;
    private readonly verbs;
    private readonly pulls;
    private readonly reads;
    private onCheck?;
    private onStreamed?;
    private onDeskMove?;
    private onEnd?;
    private onParked?;
    private onSeat?;
    private readonly deskIds;
    /** Every sub of the last set, ended on its own or not, so a sub the set keeps is never started twice. */
    private readonly streams;
    private asks;
    private readonly asking;
    /** Each open feed's (and lane feed's) lines, and each open scan's, by the kernel's number. */
    private readonly feeds;
    private readonly scans;
    private readonly lanes;
    /** The kernel holds eight asks at a time and drops the rest unanswered; the waiters for a place, in order. */
    private places;
    private readonly waiting;
    /** Desk moves told in order, and `park` and `seated` calls one at a time. */
    private moving;
    private seating;
    constructor(manifest?: string);
    /** The handler of the `[[kernel.verbs]]` route `route`. */
    verb(route: string, handler: VerbHandler): void;
    /** The handler of each read of the `[[kernel.nodes]]` path `path`, one holding `{`: its answer is the node's value,
     * kept until `changed` names the path read. */
    pull(path: string, handler: PullHandler): void;
    /** The handler of `product`'s reads, one a product. */
    read(product: string, handler: ReadHandler): void;
    /** The handler of the kernel's `check`: one authenticated read, its answer ignored. */
    check(handler: () => unknown): void;
    /** The handler of each sub, one call a sub. */
    stream(handler: StreamHandler): void;
    /** Told each desk the kernel makes, restores or deletes, in order; `desks` already holds the move. A throw is logged. */
    onDesk(handler: DeskHandler): void;
    /** Told each end of a child `child` started; unset, an end is answered and dropped. */
    onEnded(handler: (ended: ChildEnded) => unknown): void;
    /** Told each `park` of one of its `process` automations once that automation's turn in progress ends; the call is
     * answered when it returns. */
    onPark(handler: (park: Park) => unknown): void;
    /** Told each `seated` of one of its `process` automations, in a turn of that automation. */
    onSeated(handler: (turn: Turn, seated: Seated) => unknown): void;
    /** The desks the kernel holds, sorted: its hello's, moved by each `desk` call since. */
    get desks(): string[];
    /** A declared `[[kernel.nodes]]` path's new value. */
    set(node: string, value: unknown): void;
    /** The value at `path`, which binds one of its pulled nodes, moved: Taji drops the reads it keeps there. */
    changed(path: string): void;
    /** Sets the declared `[[kernel.fields]]` `key` on `node` (`""` the root, `desk/<id>` a desk's summary) until the
     * process exits; null removes it. At most 4 KiB as JSON. */
    field(node: string, key: string, value: unknown): void;
    /** A row in the events log under the plugin's id: `title` at most 120 characters, `words` 1,000. */
    event(title: string, words?: string | null, node?: string | null): void;
    /** `event`, also toasted in Taji's window where the manifest says `notices = true`, at most once every 30 s. */
    notice(title: string, words?: string | null, node?: string | null): void;
    /** Replaces its search texts for `desk`, and `found`, shown on the desk's row; at most 16 KiB together. */
    search(desk: string, texts: string[], found?: string | null): void;
    /** Replaces its items in the root's `busy`, which Quit names: at most 8 of 80 characters. */
    busy(items: string[]): void;
    /** Rows of `sub`'s item, at most 128. */
    push(sub: number, rows: Row[]): void;
    /** `sub` is over: 400 and 404 the ask's own doing, 403 the plan does not stream it, any other lapsed. */
    end(sub: number, status: number, reason: string): void;
    /** Nothing is published for `sub` now (its hours); its next row resumes it. */
    shut(sub: number, reason: string): void;
    /** Sends `{ask: n, <kind>: body}` and waits for its `ok`, else throws `Refused`; an ask that opens lines (`opens`,
     * the key of its ok: `feed`, `scan`, `bars`) has their queue made as its answer is read. */
    private ask;
    /** The hub's answer to `GET /get/<product>?<query>`, else `Refused` with the kernel's refusal; with `rows`, the
     * Arrow answer decoded. */
    get(product: string, query?: string, options?: {
        rows?: false;
    }): Promise<Got>;
    get(product: string, query: string, options: {
        rows: true;
    }): Promise<Batch>;
    /** A live stream of `product` (`chains`, `depth`, `trades`), queried as a `get`: its frames until the kernel ends it
     * (`ended`), each as sent less `feed`, a `gap` before it folded in. */
    feed(product: string, query?: string): Promise<Feed>;
    /** The store's history of `product` (`bars`, `chains`, `series`, `news`) across `symbols` as of `at`, UTC seconds;
     * it buys nothing. */
    scan(product: string, symbols: string[], at: number, ask?: ScanAsk): Promise<Scan>;
    /** What the store holds of `product` (`bars`, `chains`, `series`) over `symbols`, every series where none are named. */
    held(product: string, symbols?: string[]): Promise<HeldSeries[]>;
    /** Buys `product` as `POST /fetch` does, `query` its other words, or with `quote` prices it alone, inside the verb
     * call it is made in while that call is open and bound to a desk; answers `/fetch`'s answer once the store has it. */
    buy(product: string, query?: Record<string, unknown>, options?: {
        quote?: boolean;
    }): Promise<unknown>;
    /** Asks the kernel to start `argv` in the sandbox, as `[process.children]` allows; answers once it runs. Its end
     * reaches `onEnded`. */
    child(argv: string[], grants?: ChildGrants): Promise<ChildId>;
    /** Its `process` automation `<desk>/<name>`, each ask naming it. */
    automation(automation: string): Lane;
    private lane;
    /** Proposes `proposal` for you to arm in Taji's window: `{key, state, digest}`. */
    propose(proposal: Record<string, unknown>): Promise<Message>;
    /** What an arm of `proposal` would meet now, each `{error, reason}`; empty when it is armable. */
    checkProposal(proposal: Record<string, unknown>): Promise<{
        error: string;
        reason: string;
    }[]>;
    /** Holds its own `automation`, `<desk>/<name>`, as its source: answers what the hold did. */
    hold(automation: string, reason: string): Promise<Message>;
    /** Lifts its own hold of `automation`, never another holder's: false where it held none. */
    release(automation: string): Promise<boolean>;
    private unsubscribe;
    /** Says hello, then serves the kernel's lines until stdin closes; refuses to start when a declared call has no handler. */
    run(): Promise<void>;
    /** One kernel line, run to its answer with nothing written: the messages the plugin sends for it, in order. */
    handle(text: string): Promise<Message[]>;
    private dispatch;
    private desk;
    /** A `park` or `seated` call, run once those before it have been answered. */
    private seat;
    /** A kernel line with no `id`: an ask's answer, a feed's or a scan's line; any other is ignored. */
    private unasked;
    /** The kernel's answer to an ask of this plugin's: one that opens lines has their queue made before the next line. */
    private answered;
    private resubscribe;
    private serve;
}
/** The plugin of `manifest`, by default the `taji-plugin.toml` beside the script. */
export declare function plugin(manifest?: string): Plugin;
