// A custom builder's host side: a hidden sandboxed frame (`/plugin/<id>/layer/<name>`, in the window on its plugin's own
// host as a pane's frame is, no token, no network) reached only over the MessagePort posted to it on load, never through
// `window` (an opaque frame's origin is "null"). The input crosses as a structured clone, so the host keeps its rows; the
// shapes come back transferred and are untrusted until `checkShapes` passes them. In the window it is watched as a pane's
// frame is (`frame/hung.ts`): once its plugin hangs, its builds fail with the sentence saying so, a written plugin's health
// hears it, and a Restart opens it again; killed beside another plugin that hung, it opens again at once.
import { canStop, held, restart, stopped, watch } from "../frame/hung";
import { framesAt, verb } from "../state/wire";
import { checkShapes, type Builder, type Input, type Shapes } from "./contract";

type Answer = { id: number; shapes: Shapes; ms: number } | { id: number; error: string };

/** The plugin a layer is drawn by, off its `GET /read/plugins` row: its manifest's name, and whether your agent wrote it. */
export type LayerPlugin = { name: string; written: boolean };

type Frame = {
  iframe: HTMLIFrameElement;
  port: MessagePort | null;
  users: number;
  next: number;
  answers: Map<number, (a: Answer) => void>;
  /** Each build asked and not yet answered, sent again to a frame opened afresh. */
  asks: Map<number, { id: number; input: Input<never> }>;
  pumps: Set<() => void>;
  /** Why its builds fail: its plugin hung and its frames process was killed. */
  gone: string | null;
  /** Lets go of its watchdog and its hold on the plugin's process. */
  release(): void;
};

const frames = new Map<string, Frame>();

/** A ping answered by the frame's next turn: `serveLayer` answers `{ id }`, an older builder's thrown build answers too. */
function ping(frame: Frame): Promise<unknown> {
  return new Promise((heard) => {
    const id = ++frame.next;
    frame.answers.set(id, () => (frame.answers.delete(id), heard(undefined)));
    frame.port!.postMessage({ id, ping: true });
  });
}

function open(src: string, by?: LayerPlugin): Frame {
  const kept = frames.get(src);
  if (kept) return kept;
  const plugin = /^\/plugin\/([^/?#]+)\//.exec(src)?.[1] ?? src;
  const said = `${by?.name ?? plugin} stopped responding, so Taji stopped it.`;
  let beat = () => {};
  const frame: Frame = { iframe: null!, port: null, users: 0, next: 0, answers: new Map(), asks: new Map(), pumps: new Set(), gone: null, release: () => (beat(), unheld()) };
  /** Its frame and port gone with the killed process: the builds asked of it fail with `why`, else wait for the next frame. */
  const lose = (why: string | null) => {
    beat();
    frame.port?.close();
    frame.port = null;
    frame.iframe.remove();
    for (const [id, answer] of frame.answers)
      if (why !== null) answer({ id, error: why });
      else if (!frame.asks.has(id)) frame.answers.delete(id);
    if (why !== null) frame.asks.clear();
  };
  const mount = () => {
    const iframe = document.createElement("iframe");
    iframe.setAttribute("sandbox", "allow-scripts");
    iframe.hidden = true;
    iframe.src = framesAt(src);
    iframe.addEventListener(
      "load",
      () => {
        const { port1, port2 } = new MessageChannel();
        port1.onmessage = ({ data }: MessageEvent<Answer>) => frame.answers.get(data?.id)?.(data);
        frame.port = port1;
        iframe.contentWindow!.postMessage({ type: "taji.layer" }, "*", [port2]);
        for (const ask of frame.asks.values()) port1.postMessage(ask);
        if (canStop()) beat = watch(() => ping(frame), () => void stopped(plugin));
        frame.pumps.forEach((pump) => pump());
      },
      { once: true },
    );
    document.body.append(iframe);
    frame.iframe = iframe;
  };
  const unheld = held(
    plugin,
    (hung) => {
      lose(hung ? said : null);
      if (hung) frame.gone = said;
      else mount();
      frame.pumps.forEach((pump) => pump());
    },
    () => {
      console.warn(`${by?.name ?? plugin}'s layer frame faulted: ${said}`);
      if (by?.written) void verb("ui/pane_fault", { plugin, message: said, stack: "" });
    },
    () => {
      if (frame.gone === null) return;
      frame.gone = null;
      mount();
    },
  );
  mount();
  frames.set(src, frame);
  return frame;
}

type Waiter = { ok(s: Shapes): void; fail(e: unknown): void };

/** A custom builder: one hidden <iframe sandbox="allow-scripts"> at `src` (the caller passes pluginUrl(`/plugin/<id>/layer/<name>`)),
 *  `by` the plugin's row, which names it in a stop's sentence and says whether a stop faults its health,
 *  shared by every pane that draws it. Each builder has one build in flight; a newer input replaces a queued one, and
 *  the replaced build's caller gets the newer answer. `lastMs` is the last build's time as the frame measured it, not the
 *  round trip, which counts the host's busy main thread too. */
export function frameBuilder(src: string, by?: LayerPlugin): Builder & { lastMs: number; gone: string | null; restart(): void; dispose(): void } {
  const frame = open(src, by);
  frame.users++;
  let busy = false;
  let queued: { input: Input<never>; waiters: Waiter[] } | null = null;
  const pump = () => {
    if (frame.gone && queued) {
      const { waiters } = queued;
      queued = null;
      waiters.forEach((w) => w.fail(new Error(frame.gone!)));
    }
    if (!frame.port || frame.gone || busy || !queued) return;
    const { input, waiters } = queued;
    [queued, busy] = [null, true];
    const id = ++frame.next;
    frame.answers.set(id, (a) => {
      frame.answers.delete(id);
      frame.asks.delete(id);
      busy = false;
      try {
        if ("error" in a) throw new Error(a.error);
        // A pack built before answers carried their time sends none; failing it beats a cap it would never meet.
        if (!Number.isFinite(a.ms)) throw new Error("the answer carries no build time: repack this builder");
        me.lastMs = a.ms;
        checkShapes(a.shapes, input.rows);
        waiters.forEach((w) => w.ok(a.shapes));
      } catch (error) {
        waiters.forEach((w) => w.fail(error));
      }
      pump();
    });
    frame.asks.set(id, { id, input });
    frame.port.postMessage({ id, input });
  };
  frame.pumps.add(pump);
  const me = {
    lastMs: 0,
    /** Why its builds fail: its plugin hung and Taji stopped it; null while it runs. */
    get gone() {
      return frame.gone;
    },
    /** The trader's Restart: every stopped frame of its plugin opens again. */
    restart: () => restart(/^\/plugin\/([^/?#]+)\//.exec(src)?.[1] ?? src),
    build: (input: Input<never>) =>
      new Promise<Shapes>((ok, fail) => {
        queued = { input, waiters: [...(queued?.waiters ?? []), { ok, fail }] };
        pump();
      }),
    dispose() {
      frame.pumps.delete(pump);
      if (--frame.users > 0) return;
      frame.release();
      frame.port?.close();
      frame.iframe.remove();
      if (frames.get(src) === frame) frames.delete(src);
    },
  };
  return me;
}
