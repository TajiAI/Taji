// A kernel WebSocket: auth as the first message, then binary frames numbered by
// `seq` from the kernel's `hello`. `/ws/live`'s seq is the kernel's one counter,
// rising and skipping over what a merged frame covers; its reopen sends the last
// one heard as `since`, answered by the paths since or `resync`. Elsewhere a gap
// reconnects, because the kernel replays nothing. Any hang-up reconnects; only a
// refusal (4401) of the token still held gives up: one a step-up replaced reopens
// under the new (`wire.ts` `carry`). `auth` adds fields to every auth, `/ws/live`'s `hidden` among them.
// A reopen waits a jittered delay, half to all of 1 s doubling to 30 s, and starts over at `hello`.
// `/ws/live` hears a `beat` every 10 s: 25 s of silence closes and reopens it and every other
// socket (which carry no beat); wake (`visibilitychange` to visible, `pageshow`, `online`)
// reopens a stale `/ws/live` (>= 12 s) and any socket waiting out its delay at once.
// The window's kernel is on its own machine: a network loss moves nothing there, and a silence it
// slept through is not counted. On a phone `offline` closes every socket and holds it closed until
// `online`, and any close of `/ws/live` reopens the others.
import type { components } from "@taji/wire";
import { via } from "./transport";

type Schemas = components["schemas"];

let token = "";

/** This run's token, for a socket's auth message. */
export const wireToken = (): string => token;

/** The token a boot's nonce bought, or a phone's passkey (`ui/src/remote/passkey.ts`). */
export function holdToken(given: string): void {
  token = given;
}

/** Frames delivered on `/ws/live`. */
export type LiveFrame =
  | Schemas["Hello"]
  | Schemas["Envelope"]
  | Schemas["Linked"]
  | Schemas["CaptureAsk"]
  | Schemas["Failure"]
  | Schemas["Lagged"]
  | Schemas["Beat"]
  | Schemas["RateLimitsChanged"];

/** Frames delivered on `/ws/market`. */
export type MarketFrame =
  | Schemas["NumberedGreeting"]
  | Schemas["NumberedRows"]
  | Schemas["NumberedAnswered"]
  | Schemas["NumberedRefused"]
  | Schemas["NumberedStatus"]
  | Schemas["NumberedDropped"];

/** Frames delivered on `/ws/agent`. */
export type AgentFrame = Schemas["NumberedGreeting"] | Schemas["ChatEvent"] | Schemas["ChatError"];

/** Frames delivered on `/ws/voice`. */
export type VoiceFrame =
  | Schemas["NumberedGreeting"]
  | Schemas["VoiceReady"]
  | Schemas["VoiceAudio"]
  | Schemas["VoiceCaption"]
  | Schemas["VoiceCut"]
  | Schemas["VoiceStatus"]
  | Schemas["VoiceEnded"];

/** What every frame of a kernel socket carries: its `type` and fields. */
export type Header = LiveFrame | MarketFrame | AgentFrame | VoiceFrame;
/** A `/ws/live` frame after the initial `hello`. */
export type LiveEvent = Exclude<LiveFrame, Schemas["Hello"]>;
/** A `/ws/market` frame after the initial `hello`. */
export type MarketEvent = Exclude<MarketFrame, Schemas["NumberedGreeting"]>;
/** A `/ws/agent` frame after the initial `hello`. */
export type AgentEvent = Exclude<AgentFrame, Schemas["NumberedGreeting"]>;
/** The initial `hello` greeting frame of any kernel socket. */
export type Greeting = Schemas["Hello"] | Schemas["NumberedGreeting"];

/** Whether the kernel is across a network: a phone's page is HTTPS always, the window's loopback `http:`. `wire.ts`'s `onPhone` would import in a circle. */
const remote = (): boolean => location.protocol === "https:";

const RETRY_MS = 1000;
const RETRY_MAX_MS = 30_000;
const UNAUTHORIZED = 4401;
const CHECK_MS = 5_000;
const DEAD_MS = 25_000;
const WAKE_STALE_MS = 12_000;

type Held = {
  rising: boolean;
  wake(reopened: Set<Held>): void;
  offline(): void;
  reopen(immediate: boolean): void;
};

// Module-level set of every open socket: reopening peers when `/ws/live` is found dead
// avoids putting a heartbeat on `/ws/market` and `/ws/agent` as well.
const held = new Set<Held>();

function reopenOthers(self: Held, immediate: boolean, reopened?: Set<Held>): void {
  for (const other of [...held]) {
    if (other === self) continue;
    reopened?.add(other);
    other.reopen(immediate);
  }
}

function wakeAll(): void {
  const reopened = new Set<Held>();
  const all = [...held];
  // Check `/ws/live` first so a stale live feed reopens peers before a peer's own retry wakes.
  for (const entry of all) if (entry.rising && !reopened.has(entry)) entry.wake(reopened);
  for (const entry of all) if (!entry.rising && !reopened.has(entry)) entry.wake(reopened);
}

function offlineAll(): void {
  if (!remote()) return;
  for (const entry of [...held]) entry.offline();
}

let boundDoc: Document | null = null;
let boundWin: Window | null = null;

function bindWake(): void {
  if (typeof document !== "undefined" && boundDoc !== document) {
    boundDoc = document;
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") wakeAll();
    });
  }
  if (typeof window !== "undefined" && boundWin !== window) {
    boundWin = window;
    window.addEventListener("pageshow", wakeAll);
    window.addEventListener("online", wakeAll);
    window.addEventListener("offline", offlineAll);
  }
}

/** u32 LE header length, the header's JSON, then Arrow IPC bytes if any. */
export function decode(bytes: ArrayBuffer): { header: Header; arrow: Uint8Array | null } {
  const length = new DataView(bytes).getUint32(0, true);
  const header = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, length))) as Header;
  const arrow = new Uint8Array(bytes, 4 + length);
  return { header, arrow: arrow.length > 0 ? arrow : null };
}

/** `decode`'s layout, for a client's binary frame: u32 LE header length, the header's JSON, then the bytes. */
export function encode(header: object, bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  const json = new TextEncoder().encode(JSON.stringify(header));
  const out = new Uint8Array(4 + json.length + bytes.length);
  new DataView(out.buffer).setUint32(0, json.length, true);
  out.set(json, 4);
  out.set(bytes, 4 + json.length);
  return out;
}

export function openSocket(
  path: "/ws/live",
  on: {
    frame(header: LiveEvent, arrow: Uint8Array | null): void;
    opened(again: boolean, hello: Schemas["Hello"]): void;
    down(terminal: boolean): void;
    heard?(at: number): void;
  },
  auth?: object,
): { send(msg: object): void; close(): void };
export function openSocket(
  path: "/ws/market",
  on: {
    frame(header: MarketEvent, arrow: Uint8Array | null): void;
    opened(again: boolean, hello: Schemas["NumberedGreeting"]): void;
    down(terminal: boolean): void;
    heard?(at: number): void;
  },
  auth?: object,
): { send(msg: object): void; close(): void };
export function openSocket(
  path: "/ws/agent",
  on: {
    frame(header: AgentEvent, arrow: Uint8Array | null): void;
    opened(again: boolean, hello: Schemas["NumberedGreeting"]): void;
    down(terminal: boolean): void;
    heard?(at: number): void;
  },
  auth?: object,
): { send(msg: object): void; close(): void };
export function openSocket(
  path: string,
  on: {
    frame(header: Header, arrow: Uint8Array | null): void;
    opened(again: boolean, hello: Greeting): void;
    down(terminal: boolean): void;
    heard?(at: number): void;
  },
  auth?: object,
): { send(msg: object): void; close(): void };
export function openSocket(
  path: string,
  on: {
    frame(header: never, arrow: Uint8Array | null): void;
    opened(again: boolean, hello: never): void;
    down(terminal: boolean): void;
    heard?(at: number): void;
  },
  auth: object = {},
): { send(msg: object): void; close(): void } {
  const callbacks = on as {
    frame(header: Header, arrow: Uint8Array | null): void;
    opened(again: boolean, hello: Greeting): void;
    down(terminal: boolean): void;
    heard?(at: number): void;
  };
  if (via) return via.openSocket(path, callbacks);
  bindWake();
  let socket: WebSocket | null = null;
  // Set at `hello`: before it, a message would be read as the auth.
  let ready = false;
  let stopped = false;
  let terminalDown = false;
  let again = false;
  let retry: ReturnType<typeof setTimeout> | null = null;
  // Closed by `offline`, waiting for `online`; and the reopens since the last `hello`.
  let parked = false;
  let failures = 0;
  let watch: ReturnType<typeof setInterval> | null = null;
  // A merged `/ws/live` frame carries the newest seq it covers, and the kernel frames its own loss as `lagged`.
  const rising = path === "/ws/live";
  /** The newest seq `/ws/live` heard, across reopens: the next auth's `since`. */
  let last: number | null = null;
  /** Time of the last frame (or open attempt) on `/ws/live`, for silence and wake checks. */
  let heardAt = Date.now();
  /** Time of the last silence check, or of the open that began them. */
  let checkedAt = heardAt;

  /** A check over one period late means the machine slept, not that the kernel fell silent: the count starts over. */
  const slept = () => {
    if (remote() || Date.now() - checkedAt <= 2 * CHECK_MS) return;
    checkedAt = heardAt = Date.now();
  };

  const stopWatch = () => {
    if (watch !== null) {
      clearInterval(watch);
      watch = null;
    }
  };
  const stopRetry = () => {
    if (retry !== null) {
      clearTimeout(retry);
      retry = null;
    }
  };

  const later = () => {
    const ceiling = Math.min(RETRY_MAX_MS, RETRY_MS * 2 ** failures++);
    retry = setTimeout(() => { retry = null; open(); }, ceiling / 2 + (Math.random() * ceiling) / 2);
  };

  const hangUp = () => {
    const dead = socket!;
    socket = null;
    ready = false;
    stopWatch();
    dead.close();
    on.down(false);
  };

  const drop = (immediate: boolean) => {
    if (stopped || terminalDown) return;
    if (retry !== null) {
      if (!immediate) return;
      stopRetry();
      open();
      return;
    }
    if (!socket) return;
    hangUp();
    if (immediate) open();
    else later();
  };

  const entry: Held = {
    rising,
    wake(reopened) {
      if (stopped || terminalDown) return;
      if (parked) {
        if (globalThis.navigator?.onLine === false) return;
        parked = false;
        failures = 0;
        open();
        return;
      }
      if (retry !== null) {
        stopRetry();
        open();
        return;
      }
      slept();
      if (rising && socket && Date.now() - heardAt >= WAKE_STALE_MS) {
        reopened.add(entry);
        drop(true);
        reopenOthers(entry, true, reopened);
      }
    },
    offline() {
      if (stopped || terminalDown) return;
      stopRetry();
      parked = true;
      if (socket) hangUp();
    },
    reopen(immediate) {
      drop(immediate);
    },
  };
  held.add(entry);

  const open = () => {
    if (stopped || terminalDown) return;
    const ws = new WebSocket(`${remote() ? "wss" : "ws"}://${location.host}${path}`);
    ws.binaryType = "arraybuffer";
    socket = ws;
    ready = false;
    let seq = -1;
    let carried = "";
    if (rising) {
      checkedAt = heardAt = Date.now();
      stopWatch();
      watch = setInterval(() => {
        slept();
        checkedAt = Date.now();
        if (socket !== ws || Date.now() - heardAt < DEAD_MS) return;
        drop(false);
        reopenOthers(entry, false);
      }, CHECK_MS);
    }
    ws.onopen = () => {
      carried = wireToken();
      ws.send(JSON.stringify({ type: "auth", token: carried, ...auth, ...(rising && last !== null ? { since: last } : {}) }));
    };
    ws.onmessage = (message: MessageEvent) => {
      if (socket !== ws || !(message.data instanceof ArrayBuffer)) return;
      const { header, arrow } = decode(message.data);
      // No change, so no seq (`rate_limits`, a capture's ask, `beat`): outside the numbered run and `since`.
      if (rising && ready && (!("seq" in header) || header.seq === undefined)) {
        heardAt = Date.now();
        callbacks.heard?.(heardAt);
        if (header.type === "beat") return;
        return callbacks.frame(header, arrow);
      }
      if (!("seq" in header)) return ws.close();
      // The hello's seq is the kernel's current one; after it each frame's is above the last.
      const next = rising ? Number.isSafeInteger(header.seq) && (ready ? header.seq > seq : header.type === "hello") : header.seq === seq + 1;
      if (!next) return ws.close();
      if (rising) {
        heardAt = Date.now();
        callbacks.heard?.(heardAt);
      }
      seq = header.seq;
      if (rising) last = seq;
      if (header.type !== "hello") return callbacks.frame(header, arrow);
      ready = true;
      failures = 0;
      callbacks.opened(again, header);
      again = true;
    };
    ws.onclose = (event: CloseEvent) => {
      if (socket !== ws) return;
      socket = null;
      ready = false;
      stopWatch();
      const terminal = event.code === UNAUTHORIZED && carried === wireToken();
      if (terminal) {
        terminalDown = true;
        held.delete(entry);
      }
      on.down(terminal);
      if (stopped || terminal) return;
      later();
      // A peer's socket can stay half open when the network under the live feed drops (iOS resume): reopen it too.
      if (rising && remote()) reopenOthers(entry, false);
    };
  };
  open();
  return {
    send: (msg) => {
      if (ready) socket?.send(JSON.stringify(msg));
    },
    close: () => {
      stopped = true;
      held.delete(entry);
      stopWatch();
      stopRetry();
      socket?.close();
    },
  };
}
