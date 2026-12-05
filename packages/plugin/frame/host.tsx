// A plugin's contribution in a sandboxed frame (`sandbox="allow-scripts"`: an opaque origin, no token, no network), as
// the host draws it: the iframe fills its region, one MessagePort is posted to it on load, and the host answers what
// the frame asks (`serve`), once a `hello` of this API's major, offering what its manifest declares (`Grant`), has passed,
// held to its manifest (`floor.ts`: its calls and the change feed it hears; the products it reads, a call bucket, the
// commands it may run), and the host's services (`ui/host.ts`); a key it forwards acts only while it has focus. Every
// socket the host opens for the frame closes with it. A pointer pressed in the frame is pressed on its iframe, so the
// grid focuses its pane and the host's menus close. A frame refused at its hello, or silent past `HELLO_MS`, is
// replaced by the sentence saying why.
import { useEffect, useRef, useState, type ReactElement } from "react";
import "@taji/kit/frame.css";
import { wantsWebGL } from "@taji/kit/art/gl";
import { forwardKey } from "@taji/kit/shell/keys";
import { run, type Commands } from "../plugin";
import { openSocket, type Greeting, type Header } from "../state/socket";
import { pluginUrl, read, Refused, verb, verbOnLeave } from "../state/wire";
import { bound, noteLine, pickSymbol, usePickedAccount } from "../ui/host";
import { useOverlay } from "../ui/overlays";
import { API, connect, Gone, type Channel } from "./channel";
import { floor, floorLive, floorRead, settingsFor } from "./floor";

/** `home`: a plugin's hidden frame, drawing nothing, where its items run. */
export type Region = "panes" | "pages" | "home";

/** What a plugin's bundle says it contributes, and what its manifest's `[ui]` must equal: each list sorted, `items` as `<slot>/<id>`. */
export type Offer = { id: string; panes: string[]; items: string[] };
/** What the host holds a frame to, off its plugin's `GET /read/plugins` row: its name, verb routes, claims, the products it may read, and its manifest's offer. */
export type Grant = { name: string; verbs: string[]; claims: string[]; reads: string[]; offer: Offer };

/** How long a loaded frame has to say hello before the host says it did not. */
export const HELLO_MS = 10_000;

type Picked = ReturnType<typeof usePickedAccount>;

/** The frame's side of the host, for `serve`: who it is, its chart now, whether it has focus, what its `hello`, keys, Esc depth and pointer
 *  presses do, `off`, which takes its region for a sentence, and `picked`, which follows the book's pick until its answer is called. */
export type Seat = {
  plugin: string;
  grant: Grant;
  chart(): string | null;
  mount(): void;
  off(sentence: string): void;
  focused(): boolean;
  key(init: KeyboardEventInit): void;
  overlay(depth: number): void;
  pointer(): void;
  picked(on: (account: Picked) => unknown): () => void;
};

const REGIONS = ["panes", "items"] as const;

/** Where `offer` differs from `grant`'s, as `<region> <word>`; null when equal. */
function disagreement(grant: Offer, offer: Partial<Offer> | undefined): string | null {
  if (offer?.id !== grant.id) return `id ${String(offer?.id)}`;
  for (const region of REGIONS) {
    const [ours, theirs] = [grant[region], Array.isArray(offer[region]) ? offer[region].map(String) : []];
    const word = ours.find((one) => !theirs.includes(one)) ?? theirs.find((one, i) => !ours.includes(one) || theirs.indexOf(one) !== i);
    if (word !== undefined) return `${region} ${word}`;
  }
  return null;
}

const SOCKETS = ["/ws/market", "/ws/live"];
/** The commands a frame may run, each one that only shows something; `chart.openSettings@1` also, on its own chart. */
const RUNS = ["reference.showNews@1", "reference.showFilings@1", "reference.showFinancials@1", "watchlist.openNotes@1", "chart.showTable@1"];
/** A frame's reads, verbs, runs, keys, notes and Esc depths: `RATE` a second, `BURST` at once. */
const RATE = 50;
const BURST = 100;

/** A `/ws/market` ask the frame may not send, as the kernel's own refusal frame: a `get` or `stream` of a product its
 *  grant does not read, of `positions`, of another chart's `indicators`, or one carrying `refresh`. The kernel serves
 *  these on the window's own token, so whatever a grant names, the host is their only gate. */
function refusedAsk(msg: object, grant: Grant, chart: string | null): { type: "error"; id: unknown; status: 403; error: { error: string; reason: string } } | null {
  const ask = msg as { type?: unknown; id?: unknown; product?: unknown; query?: unknown; chart?: unknown };
  if (ask.type === "unsubscribe") return null;
  const product = String(ask.product);
  const refused = (error: string, reason: string) => ({ type: "error" as const, id: ask.id, status: 403 as const, error: { error, reason } });
  if (!grant.reads.includes(product)) return refused("grant", `${grant.name} may not read ${product}`);
  if (product === "positions") return refused("scope", "A framed pane may not read positions");
  if (product === "indicators" && (chart === null || ask.chart !== chart)) return refused("scope", "A framed pane may read only its own chart's indicators");
  if ("refresh" in ask || new URLSearchParams(typeof ask.query === "string" ? ask.query : "").has("refresh")) return refused("scope", `${grant.name} may not refresh ${product}`);
  return null;
}

/** What the host answers a frame: its kernel calls through the floor on the page's token, each socket kept in `sockets`. */
export function serve(seat: Seat, sockets: Set<{ close(): void }>) {
  const at = () => ({ plugin: seat.plugin, chart: seat.chart(), grant: seat.grant });
  const floored = (path: string, body: unknown) => floor(path, body, at());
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
      if (api !== API) throw refuse("api", `${seat.grant.name} was built for Taji API ${api}; this is ${API}`);
      const differs = disagreement(seat.grant.offer, offer);
      if (differs !== null) throw refuse("manifest", `${seat.grant.name}'s bundle and its taji-plugin.toml disagree on ${differs}`);
      greeted = true;
      seat.mount();
    },
    read: after("read", (path: string) => {
      const settings = path === "ui/settings";
      const refused = spend(path) ?? (settings ? null : floorRead(path, at()));
      if (refused) throw refused;
      held.add(path.split("?")[0]!);
      return settings ? read(path).then((map) => settingsFor(map, seat.plugin)) : read(path);
    }),
    verb: after("verb", (path: string, body: unknown) => {
      const refused = spend(path) ?? floored(path, body);
      return refused ? { status: refused.status, body: refused.body } : verb(path, body);
    }),
    verbOnLeave: after("verbOnLeave", (path: string, body?: unknown) => {
      if (!(spend(path) ?? floored(path, body))) verbOnLeave(path, body);
    }),
    // A refusal the host answers is no frame of the kernel's numbered run, so it carries no `seq`.
    openSocket: after("openSocket", (path: string, on: { frame(header: Omit<Header, "seq">, arrow: Uint8Array | null): void } & Omit<Parameters<typeof openSocket>[1], "frame">) => {
      if (!SOCKETS.includes(path) || opened.has(path)) throw new Refused(path, 403, { error: "scope", reason: `A framed pane may not open ${path}` });
      opened.add(path);
      // The frame's handlers are events: one still crossing when the frame closes has no one to hear it.
      const tell =
        <A extends unknown[]>(f: (...a: A) => unknown) =>
        (...a: A) =>
          void Promise.resolve(f(...a)).catch((e: unknown) => {
            if (!(e instanceof Gone)) throw e;
          });
      const to = { frame: tell(on.frame), opened: tell(on.opened), down: tell(on.down) };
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
          else socket.send(msg);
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
    key: after("key", (init: KeyboardEventInit) => {
      const refused = spend("key") ?? (seat.focused() ? null : new Refused("key", 403, { error: "scope", reason: "A framed pane without focus may not press keys" }));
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
      bound.say?.(`${seat.grant.name}: ${noteLine(note)}`);
    }),
    picked: after("picked", (on: (account: Picked) => unknown) => seat.picked(on)),
    pointer: after("pointer", () => seat.pointer()),
  };
}

/** Each plugin's mounted home frame's channel: an item's `run` calls `item` on it. */
const HOMES = new Map<string, Channel>();

/** `name` called on `plugin`'s home frame; rejected while it has none. */
export function callHome(plugin: string, name: string, ...args: unknown[]): Promise<unknown> {
  const home = HOMES.get(plugin);
  return home ? home.call(name, ...args) : Promise.reject(new Error(`${plugin} has no home frame`));
}

export function Framed(p: { src: string; plugin: string; region: Region; id: string; props: Record<string, unknown>; grant: Grant }): ReactElement {
  const el = useRef<HTMLIFrameElement>(null);
  const props = useRef(p.props);
  props.current = p.props;
  const live = useRef<{ channel: Channel; sockets: Set<{ close(): void }>; mounted: boolean; following: Set<(account: Picked) => unknown> } | null>(null);
  const pick = usePickedAccount();
  const picked = useRef(pick);
  picked.current = pick;
  useEffect(() => {
    for (const on of live.current?.following ?? []) void on(pick);
  }, [pick]);
  const silent = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [depth, setDepth] = useState(0);
  const [off, setOff] = useState<string | null>(null);
  // While the frame has an overlay open, the host's Esc stack holds one entry that closes the frame's topmost.
  useOverlay(() => void live.current?.channel.call("closeTopmost"), depth > 0);
  useEffect(() => {
    if (live.current?.mounted) void live.current.channel.call("props", p.props);
  }, [p.props]);
  const shut = () => {
    clearTimeout(silent.current);
    for (const socket of live.current?.sockets ?? []) socket.close();
    if (live.current && HOMES.get(p.plugin) === live.current.channel) HOMES.delete(p.plugin);
    live.current?.channel.close();
    live.current = null;
  };
  useEffect(() => shut, []);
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
      mount() {
        clearTimeout(silent.current);
        void channel.call("mount", p.region, p.id, props.current);
        open.mounted = true;
      },
      off(sentence) {
        shut();
        setOff(sentence);
      },
      // An iframe whose document holds focus is its parent's active element.
      focused: () => document.activeElement === frame,
      key: forwardKey,
      overlay: setDepth,
      pointer: () => frame.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true })),
      picked(on) {
        open.following.add(on);
        void on(picked.current);
        return () => void open.following.delete(on);
      },
    };
    const channel = connect(port1, serve(seat, sockets));
    const open = { channel, sockets, mounted: false, following: new Set<(account: Picked) => unknown>() };
    live.current = open;
    if (p.region === "home") HOMES.set(p.plugin, channel);
    // An opaque origin matches no target origin but "*"; the port is the only thing sent.
    frame.contentWindow!.postMessage("taji-plugin/frame", "*", [port2]);
    silent.current = setTimeout(() => seat.off(`${p.grant.name} did not start: its frame said no hello in ${HELLO_MS / 1000} s`), HELLO_MS);
  };
  if (off !== null)
    return (
      <div className="framed-off" data-eid="framed.off">
        {off}
      </div>
    );
  return <iframe ref={el} className="framed" title={p.grant.name} sandbox="allow-scripts" src={pluginUrl(p.src, wantsWebGL() ? { gl: "1" } : {})} onLoad={loaded} />;
}
