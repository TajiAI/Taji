// A custom builder's host side: a hidden sandboxed frame (`/plugin/<id>/layer/<name>`, no token, no network) reached
// only over the MessagePort posted to it on load, never through `window` (an opaque frame's origin is "null"). The
// input crosses as a structured clone, so the host keeps its rows; the shapes come back transferred and are untrusted
// until `checkShapes` passes them.
import { checkShapes, type Builder, type Input, type Shapes } from "./contract";

type Answer = { id: number; shapes: Shapes } | { id: number; error: string };

type Frame = { iframe: HTMLIFrameElement; port: MessagePort | null; users: number; next: number; answers: Map<number, (a: Answer) => void>; pumps: Set<() => void> };

const frames = new Map<string, Frame>();

function open(src: string): Frame {
  const held = frames.get(src);
  if (held) return held;
  const iframe = document.createElement("iframe");
  iframe.setAttribute("sandbox", "allow-scripts");
  iframe.hidden = true;
  iframe.src = src;
  const frame: Frame = { iframe, port: null, users: 0, next: 0, answers: new Map(), pumps: new Set() };
  iframe.addEventListener(
    "load",
    () => {
      const { port1, port2 } = new MessageChannel();
      port1.onmessage = ({ data }: MessageEvent<Answer>) => frame.answers.get(data?.id)?.(data);
      frame.port = port1;
      iframe.contentWindow!.postMessage({ type: "taji.layer" }, "*", [port2]);
      frame.pumps.forEach((pump) => pump());
    },
    { once: true },
  );
  document.body.append(iframe);
  frames.set(src, frame);
  return frame;
}

type Waiter = { ok(s: Shapes): void; fail(e: unknown): void };

/** A custom builder: one hidden <iframe sandbox="allow-scripts"> at `src` (the caller passes pluginUrl(`/plugin/<id>/layer/<name>`)),
 *  shared by every pane that draws it. Each builder has one build in flight; a newer input replaces a queued one, and
 *  the replaced build's caller gets the newer answer. `lastMs` is the last build's round trip. */
export function frameBuilder(src: string): Builder & { lastMs: number; dispose(): void } {
  const frame = open(src);
  frame.users++;
  let busy = false;
  let queued: { input: Input<never>; waiters: Waiter[] } | null = null;
  const pump = () => {
    if (!frame.port || busy || !queued) return;
    const { input, waiters } = queued;
    [queued, busy] = [null, true];
    const id = ++frame.next;
    const sent = performance.now();
    frame.answers.set(id, (a) => {
      frame.answers.delete(id);
      busy = false;
      me.lastMs = performance.now() - sent;
      try {
        if ("error" in a) throw new Error(a.error);
        checkShapes(a.shapes, input.rows);
        waiters.forEach((w) => w.ok(a.shapes));
      } catch (error) {
        waiters.forEach((w) => w.fail(error));
      }
      pump();
    });
    frame.port.postMessage({ id, input });
  };
  frame.pumps.add(pump);
  const me = {
    lastMs: 0,
    build: (input: Input<never>) =>
      new Promise<Shapes>((ok, fail) => {
        queued = { input, waiters: [...(queued?.waiters ?? []), { ok, fail }] };
        pump();
      }),
    dispose() {
      frame.pumps.delete(pump);
      if (--frame.users > 0) return;
      frame.port?.close();
      frame.iframe.remove();
      frames.delete(src);
    },
  };
  return me;
}
