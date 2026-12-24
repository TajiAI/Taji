// A plugin's contribution in a sandboxed frame (`sandbox="allow-scripts"`: an opaque origin, no token, no network), as
// the host draws it: the iframe fills its region, one MessagePort is posted to it on load, and the host answers what
// the frame asks (`serve`), once a `hello` of this API's major, offering what its manifest declares (`Grant`), has passed
// (a `fault` before it too), held to its manifest (`floor.ts`: its calls and the change feed it hears; the products it reads, a call bucket, the
// commands it may run), and the host's services (`ui/host.ts`); a key it forwards, a question it asks, and a draft verb it calls act only while it has focus. Every
// socket the host opens for the frame closes with it. A pointer pressed in the frame is pressed on its iframe, so the
// grid focuses its pane and the host's menus close. A frame refused at its hello, or silent past `HELLO_MS`, is
// replaced by the sentence saying why, a silent one's beside Restart; one whose module or body threw, or that faulted `FAULTS_HELD` times in `FAULTS_MS`, by
// its fault's view (`Framing.fault`), held until Reload or a new seat. A sentence names a written plugin by its id, never the name its agent wrote, but
// the one saying Taji stopped a hung frame (`hung.ts`), which names it as its pane's head does, beside Restart. A new
// `seat` (the row's generation) loads its frame unseen over the shown one, which it replaces once its `mount` answers or it
// takes a sentence; the pane's declared state (`state`) is held across the two, and dropped with a hang. A shown frame that has not
// drawn is unseen under what `loading` draws for its step, both gone in the commit that shows it.
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactElement } from "react";
import "@taji/kit/frame.css";
import { wantsWebGL } from "@taji/kit/art/gl";
import { forwardKey } from "@taji/kit/shell/keys";
import Act from "@taji/kit/ui/Act";
import { useProviders } from "@taji/kit/link/forms";
import { run, type Commands } from "../plugin";
import { openSocket, type Greeting, type Header } from "../state/socket";
import { framesAt, paneVerb, paneVerbOnLeave, pluginUrl, read, Refused, verb } from "../state/wire";
import { send } from "../trade/acts";
import { setSymbol } from "../ui/acts";
import { STATE_MAX } from "../state/paneState";
import { useTapes } from "../state/tapes";
import { asked, bound, noteLine, pickSymbol, usePickedAccount, usePicks, type Ask } from "../ui/host";
import { useOverlay } from "../ui/overlays";
import { API, connect, Gone, type Channel } from "./channel";
import { draftVerb, floor, floorLive, floorRead, settingsFor } from "./floor";
import { canStop, held, restart, stopped, watch } from "./hung";
import { capped, type Rendered } from "./rendered";

/** `home`: a plugin's hidden frame, drawing nothing, where its items run. */
export type Region = "panes" | "home";

/** What a plugin's bundle says it contributes, and what its manifest's `[ui]` must equal: each list sorted, `items` as `<slot>/<id>`. */
export type Offer = { id: string; panes: string[]; items: string[] };
/** What the host holds a frame to, off its plugin's `GET /read/plugins` row: its name, verb routes, claims, the products it may read, its
 *  manifest's offer, whether your agent wrote it, and its `[ui] trades`. */
export type Grant = { name: string; verbs: string[]; claims: string[]; reads: string[]; offer: Offer; written: boolean; trades: boolean };

/** How a sentence names the plugin: a written one by its id, any other by its name. */
const named = (plugin: string, grant: Grant) => (grant.written ? plugin : grant.name);

/** How long a loaded frame has to say hello before the host says it did not. */
export const HELLO_MS = 10_000;

/** A frame faulting this many times within `FAULTS_MS` is held on its fault's view: nothing remounts it until Reload. */
export const FAULTS_HELD = 3;
export const FAULTS_MS = 10_000;

/** Counts faults in a sliding `ms`; `trip` answers whether this one makes `limit`. */
export function breaker(limit = FAULTS_HELD, ms = FAULTS_MS) {
  let at: number[] = [];
  return {
    trip(now = Date.now()): boolean {
      at = [...at.filter((one) => now - one < ms), now];
      return at.length >= limit;
    },
    reset(): void {
      at = [];
    },
  };
}

/** A frame's fault as the host keeps it: the frame's words, cut, never Taji's. */
export type Said = { message: string; stack: string };
/** What a held fault's view draws: the host's sentence naming the plugin, the frame's words, and Reload, which drops the pane's held
 *  state and mounts a new frame. */
export type Faulted = Said & { sentence: string; reload(): void };

type Picked = ReturnType<typeof usePickedAccount>;
/** A frame following the book's pick: its class, and the pick it last heard, as JSON. */
type Following = { cls?: string; said?: string };

/** An event's answer, which no one reads: one still crossing when the frame closes has no one to hear it. */
const unread = (answer: unknown) =>
  void Promise.resolve(answer).catch((e: unknown) => {
    if (!(e instanceof Gone)) throw e;
  });

/** `pick` to a follower, unless it is the one it last heard: the book's rows read again tell it nothing. */
export function tell(on: (account: Picked) => unknown, follow: Following, pick: Picked): void {
  const said = JSON.stringify(pick);
  if (said === follow.said) return;
  follow.said = said;
  unread(on(pick));
}

/** The frame's side of the host, for `serve`: who it is, its chart now and whether the pane is linked to it, whether it has focus, what its `hello`, keys, Esc depth and pointer
 *  presses do, `off`, which takes its region for a sentence, `fault`, which takes it for the fault's view under `sentence` (null for a
 *  fault the frame drew past, which takes it only as the `FAULTS_HELD`th in `FAULTS_MS`), `picked`, which follows the book's pick (among accounts trading `cls`, given one) until its answer is called, and the pane's declared state it `kept` and will `keep`. */
export type Seat = {
  plugin: string;
  grant: Grant;
  chart(): string | null;
  linked(): boolean;
  mount(): void;
  off(sentence: string): void;
  fault(said: Said, sentence: string | null): void;
  focused(): boolean;
  key(init: KeyboardEventInit): void;
  overlay(depth: number): void;
  pointer(): void;
  picked(on: (account: Picked) => unknown, cls?: string): () => void;
  kept(): string | null;
  keep(snapshot: string): void;
};

const REGIONS = ["panes", "items"] as const;

/** The first member where `offer` differs from `grant`'s, by its name alone: what the frame sent is never in a sentence. Null when equal. */
function disagreement(grant: Offer, offer: Partial<Offer> | undefined): string | null {
  if (offer?.id !== grant.id) return "id";
  for (const region of REGIONS) {
    const [ours, theirs] = [grant[region], Array.isArray(offer[region]) ? offer[region].map(String) : []];
    if (ours.some((one) => !theirs.includes(one)) || theirs.some((one, i) => !ours.includes(one) || theirs.indexOf(one) !== i)) return region;
  }
  return null;
}

const SOCKETS = ["/ws/market", "/ws/live"];
/** The commands a frame may run, each one that only shows something; `chart.openSettings@1` also, on its own chart. */
const RUNS = ["reference.showNews@1", "reference.showFilings@1", "reference.showFinancials@1", "watchlist.openNotes@1", "chart.showTable@1"];
/** A frame's reads, verbs, runs, keys, notes and Esc depths: `RATE` a second, `BURST` at once. */
const RATE = 50;
const BURST = 100;
/** A fault's message as the log and health keep it, in characters. */
const FAULT_MESSAGE = 200;
/** A fault's stack as `ui/pane_fault` carries it, in characters. */
const FAULT_STACK = 8192;

/** A frame's fault in the log, and a written plugin's in its health's `window` row. */
function faulted(plugin: string, grant: Grant, message: string, stack: string): void {
  console.warn(`${named(plugin, grant)}'s frame faulted: ${message}`);
  if (grant.written) void verb("ui/pane_fault", { plugin, message, stack });
}

/** A `/ws/market` ask the frame may not send, as the kernel's own refusal frame: a `stream` of a product its grant does
 *  not read, of `positions` without `[ui] trades` (with it, unlisted), of another chart's `indicators`, or one carrying
 *  `refresh`. The kernel serves a stream on the window's own token, so the host is its only gate; a `get` goes on naming
 *  its plugin (`pane`), whose grant the kernel holds it to. */
function refusedAsk(msg: object, grant: Grant, chart: string | null): { type: "error"; id: unknown; status: 403; error: { error: string; reason: string } } | null {
  const ask = msg as { type?: unknown; id?: unknown; product?: unknown; chart?: unknown };
  if (ask.type === "unsubscribe" || ask.type === "get") return null;
  const product = String(ask.product);
  const refused = (reason: string) => ({ type: "error" as const, id: ask.id, status: 403 as const, error: { error: "scope", reason } });
  // A `String` object crosses the channel whole and is sent as its text: one spelling `get` would go on naming no pane.
  if (ask.type !== "stream") return refused("A framed pane may only stream, get and unsubscribe");
  if (product === "positions" && !grant.trades) return refused("A framed pane reads positions only under [ui] trades");
  if (product !== "positions" && !grant.reads.includes(product)) return refused(`${grant.name} may not read ${product}`);
  if (product === "indicators" && (chart === null || ask.chart !== chart)) return refused("A framed pane may read only its own chart's indicators");
  if ("refresh" in ask) return refused(`${grant.name} may not refresh ${product}`);
  return null;
}

/** How long a call from a frame without focus waits for focus before it is refused. */
const FOCUS_WAIT_MS = 250;

/** Whether `focused()` holds now, or once a window `blur` makes it hold within `FOCUS_WAIT_MS`. */
function focusing(focused: () => boolean): Promise<boolean> {
  if (focused()) return Promise.resolve(true);
  // A click into a cross-site frame can deliver its message before the window's blur that makes that frame its active element.
  return new Promise((done) => {
    const end = () => {
      clearTimeout(timer);
      removeEventListener("blur", check, true);
      done(focused());
    };
    const check = () => void (focused() && end());
    const timer = setTimeout(end, FOCUS_WAIT_MS);
    addEventListener("blur", check, true);
  });
}

/** What the host answers a frame: its kernel calls through the floor on the page's token, each socket kept in `sockets`. */
export function serve(seat: Seat, sockets: Set<{ close(): void }>) {
  const at = () => ({ plugin: seat.plugin, chart: seat.chart(), grant: seat.grant });
  const who = named(seat.plugin, seat.grant);
  const floored = async (path: string, body: unknown) => {
    const refused = floor(path, body, at());
    if (refused || !draftVerb(path)) return refused;
    return (await focusing(seat.focused)) ? null : new Refused(path, 403, { error: "scope", reason: "A framed pane without focus may not stage or place" });
  };
  const opened = new Set<string>();
  const held = new Set<string>();
  let [tokens, filled] = [BURST, Date.now()];
  /** A call's token from the bucket, or its 429. */
  const spend = (path: string): Refused | null => {
    const now = Date.now();
    tokens = Math.min(BURST, tokens + ((now - filled) * RATE) / 1000);
    filled = now;
    if (tokens < 1) return new Refused(path, 429, { error: "rate" });
    tokens -= 1;
    return null;
  };
  let greeted = false;
  // Every call but `hello` waits for a `hello` of this major: a bundle built for another reads and writes nothing.
  const after =
    <A extends unknown[], R>(call: string, answer: (...args: A) => R) =>
    (...args: A): R => {
      if (!greeted) throw new Refused(call, 409, { error: "api", reason: `say hello for Taji API ${API} first` });
      return answer(...args);
    };
  return {
    hello({ api, offer }: { api: number; offer?: Partial<Offer> }) {
      const refuse = (error: string, reason: string) => {
        seat.off(reason);
        return new Refused("hello", 409, { error, reason });
      };
      if (api !== API) throw refuse("api", Number.isInteger(api) ? `${who} was built for Taji API ${api}; this is ${API}` : `${who} named no Taji API; this is ${API}`);
      const differs = disagreement(seat.grant.offer, offer);
      if (differs !== null) throw refuse("manifest", `${who}'s bundle and its taji-plugin.toml disagree on ${differs}`);
      greeted = true;
      seat.mount();
    },
    // Answered before a hello too: a pane whose module failed to load or threw at its top level says so here. Its words go to
    // the log, a written plugin's to its health, and to the fault's view only set apart as the plugin's, under the host's sentence.
    fault({ message, stack, render }: { message: string; stack: string; render?: boolean }) {
      const refused = spend("fault");
      if (refused) throw refused;
      const said = { message: String(message).slice(0, FAULT_MESSAGE), stack: String(stack).slice(0, FAULT_STACK) };
      faulted(seat.plugin, seat.grant, said.message, said.stack);
      seat.fault(said, !greeted ? `${who} did not start` : render === true ? `${who}'s pane stopped on an error` : null);
    },
    read: after("read", (path: string) => {
      const settings = path === "ui/settings";
      const refused = spend(path) ?? (settings ? null : floorRead(path, at()));
      if (refused) throw refused;
      held.add(path.split("?")[0]!);
      return settings ? read(path).then((map) => settingsFor(map, seat.plugin)) : read(path);
    }),
    verb: after("verb", async (path: string, body: unknown) => {
      const refused = spend(path) ?? (await floored(path, body));
      return refused ? { status: refused.status, body: refused.body } : paneVerb(seat.plugin, path, body);
    }),
    verbOnLeave: after("verbOnLeave", async (path: string, body?: unknown) => {
      if (!(spend(path) ?? (await floored(path, body)))) paneVerbOnLeave(seat.plugin, path, body);
    }),
    // A refusal the host answers is no frame of the kernel's numbered run, so it carries no `seq`.
    openSocket: after("openSocket", (path: string, on: { frame(header: Omit<Header, "seq">, arrow: Uint8Array | null): void } & Omit<Parameters<typeof openSocket>[1], "frame">) => {
      if (!SOCKETS.includes(path) || opened.has(path)) throw new Refused(path, 403, { error: "scope", reason: `A framed pane may not open ${path}` });
      opened.add(path);
      const event =
        <A extends unknown[]>(f: (...a: A) => unknown) =>
        (...a: A) =>
          unread(f(...a));
      const to = { frame: event(on.frame), opened: event(on.opened), down: event(on.down) };
      const socket = openSocket(
        path,
        path !== "/ws/live"
          ? to
          : {
              frame(header) {
                const out = floorLive(header, held, at());
                if (out) to.frame(out as Header, null);
              },
              opened: (again, hello) => to.opened(again, floorLive(hello, held, at()) as Greeting),
              down: to.down,
            },
      );
      sockets.add(socket);
      if (path !== "/ws/market") return socket;
      return {
        send(msg: object) {
          const refused = refusedAsk(msg, seat.grant, seat.chart());
          if (refused) to.frame(refused, null);
          else socket.send((msg as { type?: unknown }).type === "get" ? { ...msg, pane: seat.plugin } : msg);
        },
        close: () => socket.close(),
      };
    }),
    run: after("run", (id: string, args?: unknown) => {
      const refused = spend(id);
      if (refused) throw refused;
      const chart = seat.chart();
      const own = id === "chart.openSettings@1" && chart !== null && typeof args === "object" && args !== null && (args as { chart?: unknown }).chart === chart;
      if (!RUNS.includes(id) && !own) throw new Refused(id, 403, { error: "scope", reason: `A framed pane may not run ${id}` });
      return run(id as keyof Commands, args as never);
    }),
    key: after("key", async (init: KeyboardEventInit) => {
      const refused = spend("key") ?? ((await focusing(seat.focused)) ? null : new Refused("key", 403, { error: "scope", reason: "A framed pane without focus may not press keys" }));
      if (refused) throw refused;
      seat.key(init);
    }),
    overlay: after("overlay", (depth: number) => {
      const refused = spend("overlay");
      if (refused) throw refused;
      seat.overlay(depth);
    }),
    pickSymbol: after("pickSymbol", () => pickSymbol()),
    say: after("say", (note: string) => {
      const refused = spend("say");
      if (refused) throw refused;
      bound.say?.(`${who}: ${noteLine(note)}`, false);
    }),
    // Under the plugin's id, as the host knows it, its text and rows alone: a chip's name and stamp are never ones the frame wrote.
    ask: after("ask", async (question: Ask) => {
      const refused = spend("ask") ?? ((await focusing(seat.focused)) ? null : new Refused("ask", 403, { error: "scope", reason: "A framed pane without focus may not ask" }));
      if (refused) throw refused;
      const { text, rows } = asked(question);
      return bound.ask?.(seat.plugin, text, rows) ?? "none";
    }),
    setChartSymbol: after("setChartSymbol", async (symbol: string) => {
      const chart = seat.chart();
      const refused =
        spend("setChartSymbol") ?? (seat.linked() && chart !== null ? null : new Refused("setChartSymbol", 403, { error: "scope", reason: "A framed pane linked to no chart may not set its symbol" }));
      if (refused) throw refused;
      const post = setSymbol(chart!, String(symbol));
      const answer = await send(post, { worded: true });
      if (answer.status !== 200) throw new Refused(post.path, answer.status, answer.body);
    }),
    picked: after("picked", (on: (account: Picked) => unknown, cls?: unknown) => seat.picked(on, typeof cls === "string" ? cls : undefined)),
    pointer: after("pointer", () => seat.pointer()),
    // The pane's declared state (`state/paneState.ts`), held for its next frame and never read here: with none, what it holds.
    state: after("state", (next?: string) => {
      const refused = spend("state");
      if (refused) throw refused;
      if (next === undefined) return seat.kept();
      if (typeof next !== "string") throw new Refused("state", 400, { error: "bad_state", reason: "A pane's state is one string" });
      if (next.length > STATE_MAX) throw new Refused("state", 413, { error: "too_large", reason: `A pane's state is at most ${STATE_MAX} characters` });
      seat.keep(next);
      return null;
    }),
  };
}

/** A mounted frame element's channel, plugin and grant. */
const FRAMES = new WeakMap<HTMLIFrameElement, { channel: Channel; plugin: string; grant: Grant }>();

/** What a pane drew, and whose it is: `drawn_by` is the grant's, never the frame's. */
export type Drawn = Rendered & { drawn_by: { plugin: string; source: "written" | "installed" } };

/** `channel`'s frame's `rendered()`, held to `capped` in this realm (the frame's own cut is a courtesy) and labelled from `grant`. */
export async function drawnBy(channel: Channel, plugin: string, grant: Grant): Promise<Drawn> {
  const { text, labels, truncated } = capped(await channel.call("rendered"));
  return { text, labels, truncated, drawn_by: { plugin, source: grant.written ? "written" : "installed" } };
}

/** What `frame`, a mounted `Framed` iframe, drew; rejected when it holds no live channel. */
export function rendered(frame: HTMLIFrameElement): Promise<Drawn> {
  const held = FRAMES.get(frame);
  return held ? drawnBy(held.channel, held.plugin, held.grant) : Promise.reject(new Error("the frame is gone"));
}

/** Each plugin's mounted home frame's channel: an item's `run` calls `item` on it. */
const HOMES = new Map<string, Channel>();

/** `name` called on `plugin`'s home frame; rejected while it has none. */
export function callHome(plugin: string, name: string, ...args: unknown[]): Promise<unknown> {
  const home = HOMES.get(plugin);
  return home ? home.call(name, ...args) : Promise.reject(new Error(`${plugin} has no home frame`));
}

/** What a frame is at until its `mount` answers: before its hello, then after it. */
export type Step = "Starting" | "Loading data";
/** `fault` draws a held fault's view; without it the region takes the sentence alone. `loading` draws the region until its first frame has
 *  drawn. `hidden`: mounted out of sight, its body's `usePaneShown` false (crossing as the prop `hidden`, which `boot.tsx` takes off). */
type Framing = { src: string; plugin: string; region: Region; id: string; props: Record<string, unknown>; grant: Grant; hidden?: boolean; loading?: (step: Step) => ReactElement; fault?: (faulted: Faulted) => ReactElement };

/** A pane's declared state across its frames. Once a frame pulls it, no other frame writes it: a replaced frame's push
 *  after its successor pulled would otherwise reach the version after. */
export function holding() {
  let text: string | null = null;
  let by: object | null = null;
  return {
    kept(seat: object): string | null {
      by = seat;
      return text;
    },
    keep(seat: object, snapshot: string): void {
      if (by === null || by === seat) text = snapshot;
    },
    drop(): void {
      text = null;
    },
  };
}
type Holding = ReturnType<typeof holding>;

/** Hand focus to a seat's frame through its window, a sentence's div taking none. A cross-site iframe focused as an
 *  element stays its parent's active element after a click moves focus into another frame (Chromium), so every other
 *  pane's `focused()` would read false. */
export function focusFrame(frame: Element | null | undefined): void {
  (frame as HTMLIFrameElement | null | undefined)?.contentWindow?.focus();
}

/** A contribution's frame, `seat` its generation: a new one is loaded unseen over the shown one and replaces it once drawn. */
export function Framed(p: Framing & { seat: string }): ReactElement {
  const [kept] = useState(holding);
  const [shown, setShown] = useState({ seat: p.seat, grant: p.grant });
  const seats = useRef<HTMLDivElement>(null);
  // The promoted seat, when the frame it replaces had focus.
  const focus = useRef<string | null>(null);
  const promote = (seat: string, grant: Grant) => {
    focus.current = !!document.activeElement && document.activeElement === seats.current?.firstElementChild ? seat : null;
    setShown({ seat, grant });
  };
  useLayoutEffect(() => {
    if (focus.current === shown.seat) focusFrame(seats.current?.firstElementChild);
    focus.current = null;
  }, [shown.seat]);
  const { seat, grant, ...framing } = p;
  // Shown first, both under one parent and keyed by seat: a promoted iframe is never reinserted, which would reload it.
  return (
    <div className="framed-seats" ref={seats}>
      <Frame key={shown.seat} {...framing} grant={shown.grant} kept={kept} next={false} />
      {seat !== shown.seat && <Frame key={seat} {...framing} grant={grant} kept={kept} next onSettled={() => promote(seat, grant)} />}
    </div>
  );
}

/** One frame of a `Framed`: `next` while it loads unseen, `onSettled` once its `mount` answers or it takes a sentence. With its props it is
 *  handed, as `providers` and `tapes`, what it may not read `plugins` for: each provider's name, and which of its reads are live-only tapes. */
function Frame(p: Framing & { kept: Holding; next: boolean; onSettled?: () => void }): ReactElement {
  const el = useRef<HTMLIFrameElement>(null);
  const onSettled = useRef(p.onSettled);
  onSettled.current = p.onSettled;
  const settle = () => onSettled.current?.();
  const tapes = useTapes(p.grant.reads.length > 0);
  // By what they say: a reread of `plugins` that changed none of it tells the frame nothing.
  const told = JSON.stringify({ providers: [...useProviders().values()].map(({ id, name }) => ({ id, name })), tapes: tapes.filter((tape) => p.grant.reads.includes(tape)) });
  const given = useMemo((): Record<string, unknown> => ({ ...p.props, ...(p.hidden && { hidden: true }), ...JSON.parse(told) }), [p.props, p.hidden, told]);
  const props = useRef(given);
  props.current = given;
  // Null once this mount's frame has drawn.
  const [step, setStep] = useState<Step | null>("Starting");
  // `told`: the props the frame was last handed, null before its `mount`.
  const live = useRef<{ channel: Channel; sockets: Set<{ close(): void }>; told: Record<string, unknown> | null; following: Map<(account: Picked) => unknown, Following> } | null>(null);
  const pickOf = usePicks();
  const picks = useRef(pickOf);
  picks.current = pickOf;
  useEffect(() => {
    for (const [on, follow] of live.current?.following ?? []) tell(on, follow, pickOf(follow.cls));
  }, [pickOf]);
  const silent = useRef<ReturnType<typeof setTimeout>>(undefined);
  const beat = useRef<() => void>(undefined);
  const [depth, setDepth] = useState(0);
  const [off, setOff] = useState<{ said: string; restart: boolean; fault?: Said } | null>(null);
  // Each mount a new <iframe>: after a kill, a new frames process.
  const [mounts, setMounts] = useState(0);
  // Across this seat's mounts: a frame that faults as it boots, mounted again, faults again.
  const [trips] = useState(() => breaker());
  const reload = () => {
    p.kept.drop();
    trips.reset();
    setOff(null);
    setMounts((n) => n + 1);
  };
  // While the frame has an overlay open, the host's Esc stack holds one entry that closes the frame's topmost.
  useOverlay(() => void live.current?.channel.call("closeTopmost"), depth > 0 && !p.next && !p.hidden);
  useEffect(() => {
    const open = live.current;
    // A hello heard between this change's commit and this effect was answered with it.
    if (!open?.told || open.told === given) return;
    open.told = given;
    void open.channel.call("props", given);
  }, [given]);
  const shut = () => {
    clearTimeout(silent.current);
    beat.current?.();
    beat.current = undefined;
    if (el.current) FRAMES.delete(el.current);
    for (const socket of live.current?.sockets ?? []) socket.close();
    if (live.current && HOMES.get(p.plugin) === live.current.channel) HOMES.delete(p.plugin);
    live.current?.channel.close();
    live.current = null;
    setStep("Starting");
  };
  useEffect(() => shut, []);
  /** The frame gives its region to `said`, with Restart where a new mount may do better. */
  const end = (said: string, restart: boolean) => {
    shut();
    setOff({ said, restart });
    settle();
  };
  // Its plugin's frames process killed (`hung.ts`): hung, the sentence and Restart; another plugin's hang, a new mount. A
  // Restart anywhere in the plugin mounts each of its stopped or silent frames again, its hidden home frame too.
  const hungSaid = `${p.grant.name} stopped responding, so Taji stopped it.`;
  const killed = useRef<{ on(hung: boolean): void; fault(): void; restart(): void }>(null!);
  killed.current = {
    on(hung) {
      if (hung) {
        // Restart must recover: the state it carried may be what hung it.
        p.kept.drop();
        end(hungSaid, true);
      } else {
        shut();
        setMounts((n) => n + 1);
      }
    },
    fault: () => faulted(p.plugin, p.grant, hungSaid, ""),
    restart() {
      if (!off?.restart) return;
      setOff(null);
      setMounts((n) => n + 1);
    },
  };
  useEffect(
    () =>
      held(
        p.plugin,
        (hung) => killed.current.on(hung),
        () => killed.current.fault(),
        () => killed.current.restart(),
      ),
    [p.plugin],
  );
  const loaded = () => {
    // A frame that navigates itself (a reload) loads again: its last document's channel, sockets and Esc depth end here.
    shut();
    setDepth(0);
    const frame = el.current!;
    const { port1, port2 } = new MessageChannel();
    const sockets = new Set<{ close(): void }>();
    const seat: Seat = {
      plugin: p.plugin,
      grant: p.grant,
      chart: () => (props.current.chart as string | null | undefined) ?? null,
      linked: () => props.current.linked === true,
      // Its hello: watched from here on, so a frame that never starts says so, never that it hung.
      mount() {
        clearTimeout(silent.current);
        setStep("Loading data");
        const drew = () => {
          setStep(null);
          settle();
        };
        open.told = props.current;
        channel.call("mount", p.region, p.id, open.told).then(drew, (error: unknown) => void (error instanceof Gone || drew()));
        if (canStop()) beat.current = watch(() => channel.call("ping"), () => void stopped(p.plugin));
      },
      off: (sentence) => end(sentence, false),
      fault(said, sentence) {
        if (sentence === null && !trips.trip()) return;
        shut();
        setOff({ said: sentence ?? `${named(p.plugin, p.grant)} faulted ${FAULTS_HELD} times in ${FAULTS_MS / 1000} s, so Taji held it`, restart: false, fault: said });
        settle();
      },
      // An iframe whose document holds focus is its parent's active element.
      focused: () => document.activeElement === frame,
      key: forwardKey,
      overlay: setDepth,
      pointer: () => frame.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })),
      picked(on, cls) {
        const follow = { cls };
        open.following.set(on, follow);
        tell(on, follow, picks.current(cls));
        return () => void open.following.delete(on);
      },
      kept: () => p.kept.kept(seat),
      keep: (snapshot) => p.kept.keep(seat, snapshot),
    };
    const channel = connect(port1, serve(seat, sockets));
    const open = { channel, sockets, told: null as Record<string, unknown> | null, following: new Map<(account: Picked) => unknown, Following>() };
    live.current = open;
    FRAMES.set(frame, { channel, plugin: p.plugin, grant: p.grant });
    if (p.region === "home") HOMES.set(p.plugin, channel);
    // An opaque origin matches no target origin but "*"; the port is the only thing sent.
    frame.contentWindow!.postMessage("taji-plugin/frame", "*", [port2]);
    silent.current = setTimeout(() => end(`${named(p.plugin, p.grant)} did not start: its frame said no hello in ${HELLO_MS / 1000} s`, true), HELLO_MS);
  };
  if (off?.fault && p.fault) return <div className={p.next ? "framed-next" : undefined} data-eid="framed.fault">{p.fault({ ...off.fault, sentence: off.said, reload })}</div>;
  if (off !== null)
    return (
      <div className={p.next ? "framed-off framed-next" : "framed-off"} data-eid="framed.off">
        {off.said}
        {off.restart && (
          <Act eid="frame.restart" onClick={() => restart(p.plugin)}>
            Restart
          </Act>
        )}
      </div>
    );
  const unseen = p.next || step !== null;
  return (
    <>
      <iframe key={mounts} ref={el} className={unseen ? "framed framed-next" : "framed"} inert={unseen} title={p.grant.written ? p.plugin : p.grant.name} sandbox="allow-scripts" src={framesAt(pluginUrl(p.src, wantsWebGL() ? { gl: "1" } : {}))} onLoad={loaded} />
      {!p.next && step !== null && p.loading?.(step)}
    </>
  );
}
