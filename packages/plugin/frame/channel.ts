// One end of the MessagePort between the host and a framed pane: each side
// calls the other's functions by reference. A function inside an argument or
// an answer crosses as `{ $fn: n }` and arrives as a proxy answering a Promise;
// a `Refused` crosses as data and is rebuilt as the receiver's own. Values are
// structured-cloned, never evaluated; a side calls only the functions the
// other handed it, and the names in `serve`.
// An event crosses as `undefined`.

import { Refused } from "../state/wire";

/** `taji_plugin::API`'s major (`schema/taji.json` `version`), built into both ends; a frame's `hello` names it. */
export const API = 0;

// A served function's arguments are whatever the other side sends.
type Fn = (...a: any[]) => unknown;

type Msg =
  | { call: number; fn: number | string; args: unknown[] }
  | { answer: number; value?: unknown; refused?: { path: string; status: number; body: unknown }; thrown?: string }
  | { release: number };

/** What a call still waiting when its channel closes fails with. */
export class Gone extends Error {
  constructor() {
    super("the frame is gone");
  }
}

export type Channel = { call(name: string, ...args: unknown[]): Promise<unknown>; close(): void };

export function connect(port: MessagePort, serve: Record<string, Fn>): Channel {
  let next = 0;
  const local = new Map<number, Fn>();
  const waiting = new Map<number, { ok(v: unknown): void; fail(e: unknown): void }>();
  // A proxy the receiver no longer holds frees the function it stands for.
  const gone = new FinalizationRegistry<number>((fn) => port.postMessage({ release: fn }));

  const plain = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && Object.getPrototypeOf(v) === Object.prototype;
  // An event is its realm's and cannot be cloned: a handler prop the other side calls with one (React's
  // `onClick={onClose}` hands its synthetic event, `nativeEvent` the DOM's) calls the function with `undefined` there.
  const event = (v: unknown) => v instanceof Event || (!!v && typeof v === "object" && (v as { nativeEvent?: unknown }).nativeEvent instanceof Event);
  const encode = (v: unknown): unknown => {
    if (event(v)) return undefined;
    if (typeof v === "function") {
      local.set(++next, v as Fn);
      return { $fn: next };
    }
    if (Array.isArray(v)) return v.map(encode);
    return plain(v) ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, encode(x)])) : v;
  };
  const decode = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(decode);
    if (!plain(v)) return v;
    const keys = Object.keys(v);
    if (keys.length === 1 && keys[0] === "$fn" && typeof v.$fn === "number") return proxy(v.$fn);
    return Object.fromEntries(keys.map((k) => [k, decode(v[k])]));
  };
  const send = (fn: number | string, args: unknown[]) =>
    new Promise((ok, fail) => {
      waiting.set(++next, { ok, fail });
      port.postMessage({ call: next, fn, args: args.map(encode) } satisfies Msg);
    });
  const proxy = (fn: number) => {
    const f = (...args: unknown[]) => send(fn, args);
    gone.register(f, fn);
    return f;
  };

  port.onmessage = async ({ data }: MessageEvent<Msg>) => {
    if (!data || typeof data !== "object") return;
    if ("release" in data) {
      local.delete(data.release);
    } else if ("answer" in data) {
      const w = waiting.get(data.answer);
      waiting.delete(data.answer);
      if (data.refused) w?.fail(new Refused(data.refused.path, data.refused.status, data.refused.body));
      else if (data.thrown !== undefined) w?.fail(new Error(data.thrown));
      else w?.ok(decode(data.value));
    } else if ("call" in data) {
      const f = typeof data.fn === "number" ? local.get(data.fn) : Object.hasOwn(serve, data.fn) ? serve[data.fn] : undefined;
      try {
        if (!f || !Array.isArray(data.args)) throw new Error(`no function ${String(data.fn)}`);
        port.postMessage({ answer: data.call, value: encode(await f(...data.args.map(decode))) } satisfies Msg);
      } catch (e) {
        port.postMessage(
          (e instanceof Refused
            ? { answer: data.call, refused: { path: e.path, status: e.status, body: e.body } }
            : { answer: data.call, thrown: e instanceof Error ? e.message : String(e) }) satisfies Msg,
        );
      }
    }
  };

  return {
    call: (name, ...args) => send(name, args),
    close() {
      port.close();
      for (const w of waiting.values()) w.fail(new Gone());
      waiting.clear();
      local.clear();
    },
  };
}
