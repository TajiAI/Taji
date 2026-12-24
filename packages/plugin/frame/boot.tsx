// A framed pane's entry (`frame(plugin)`, imported by frame entries only): takes the port the host posts, reaches the
// kernel through it (`setTransport`), says `hello` with what the plugin offers (`offerOf`), takes the declared state the host
// held for this pane (`state/paneState.ts`), and renders the contribution the host mounts inside `Realm` (`home` none, where the plugin's items run), its
// `usePaneShown` false while the host says the pane is `hidden`. A chord (⌘, Ctrl or ⌥) goes to the host's keymap whatever the pane does
// with it; a bare key only when the pane left it and no field of the frame holds it, Esc first closing the frame's own
// topmost overlay. A pointer pressed anywhere in the frame is the host's to hear too. A `data-tip` draws its tip in the frame.
// A fault goes to the host, marked `render` where the module or the body threw and nothing of the pane is left drawn.
import { useEffect, type ComponentType } from "react";
import { createRoot } from "react-dom/client";
import { setProviders, type Provider } from "@taji/kit/link/forms";
import { forwards } from "@taji/kit/shell/keys";
import Tip from "@taji/kit/shell/Tip";
import Contained from "../contained";
import type { CommandAt, MenuAt, Plugin } from "../plugin";
import { Realm, watchInput } from "../realm";
import { bindPaneState, dropPaneState, scrollRestored } from "../state/paneState";
import { loadSettings } from "../state/settings";
import { connect as live, queryClient } from "../state/store";
import { Tapes } from "../state/tapes";
import { setTransport } from "../state/transport";
import { NO_ANSWER, Refused, type verb } from "../state/wire";
import { say, type Answer } from "../ui/host";
import { PaneShown } from "../ui/shown";
import { closeTopmost, listenOverlays } from "../ui/overlays";
import { API, connect, type Channel } from "./channel";
import type { Offer, Region } from "./host";
import { renderedOf } from "./rendered";

type Body = ComponentType<Record<string, unknown>>;

/** What `plugin` contributes, as its manifest's `[ui]` must declare it. */
export function offerOf(plugin: Plugin): Offer {
  return { id: plugin.id, panes: (plugin.panes ?? []).map((pane) => pane.kind).sort(), items: (plugin.items ?? []).map((item) => `${item.slot}/${item.id}`).sort() };
}

/** `props` less the provider names handed with them (`host.tsx`'s `Frame`), which this frame's own table takes. */
function named({ providers, ...props }: Record<string, unknown>): Record<string, unknown> {
  if (providers) setProviders(providers as Provider[]);
  return props;
}

/** What the frame answers the host: `mount` draws a region's body once `ready` and answers once it has drawn (`drawn`), `props` draws it again (heard before the
 *  body is drawn, they take the place of `mount`'s), `closeTopmost` its Esc,
 *  `item` runs the plugin's item `<slot>`/`<id>` with the slot's payload object (`MenuAt` for `chart.menu@1`, `{arg, at}` for
 *  `composer.command@1`; `chart.menu@1` rejections go through `say`, others reject back to the caller), `rendered` what the frame
 *  draws once its reads are in, or after `RENDERED_WAIT_MS` with some still out. */
export function served(plugin: Plugin | Promise<Plugin>, draw: (body: Body | null, props: Record<string, unknown>) => void | Promise<void>, ready: Promise<void>) {
  let body: Body | null = null;
  let newest: Record<string, unknown> = {};
  return {
    async mount(region: Region, id: string, props: Record<string, unknown>) {
      newest = named(props);
      await ready;
      body = region === "home" ? null : bodyOf(await plugin, id);
      await draw(body, newest);
      await drawn();
    },
    async props(next: Record<string, unknown>) {
      const given = (newest = named(next));
      await ready;
      if (body) void draw(body, given);
    },
    closeTopmost: () => closeTopmost(),
    async item(slot: string, id: string, payload: unknown) {
      await ready;
      const { id: of, items = [] } = await plugin;
      const found = items.find((one) => one.slot === slot && one.id === id);
      if (!found) throw new Error(`plugin ${of} has no item ${slot}/${id}`);
      if (found.slot === "chart.menu@1") {
        try {
          await found.run(payload as MenuAt);
        } catch (error) {
          say(error instanceof Error ? error.message : String(error));
        }
        return;
      }
      const { arg, at } = payload as { arg: string; at: CommandAt };
      await found.run(arg, at);
    },
    async rendered() {
      await idle(RENDERED_WAIT_MS);
      return renderedOf(document.getElementById("root")!);
    },
  };
}

/** The longest `rendered` and `mount` wait on the frame's reads. */
export const RENDERED_WAIT_MS = 2000;

/** After a body's first commit: its reads in (or `RENDERED_WAIT_MS`), a handed scroll offset restored, then one painted frame (or 100 ms
 *  where none comes), so a frame the host is about to show has drawn. */
async function drawn(): Promise<void> {
  await idle(RENDERED_WAIT_MS);
  await scrollRestored();
  await new Promise<void>((done) => {
    const timer = setTimeout(done, 100);
    if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => (clearTimeout(timer), done()));
  });
}

/** Rendered after the body, outside its boundary: its effect says the commit is in, the body's throw or not. */
function Committed({ done }: { done: () => void }) {
  useEffect(done);
  return null;
}

/** Once the frame's query client fetches nothing, or after `ms`; then a timer turn, in which React Query hands the answers to
 *  their observers and React draws them. */
async function idle(ms: number): Promise<void> {
  if (queryClient.isFetching() > 0)
    await new Promise<void>((done) => {
      const end = () => (clearTimeout(timer), stop(), done());
      const timer = setTimeout(end, ms);
      const stop = queryClient.getQueryCache().subscribe(() => queryClient.isFetching() === 0 && end());
    });
  await new Promise((turn) => setTimeout(turn, 0));
}

/** A written pane's module, its default export the plugin, as the runtime's boot imports it (`runtime.ts`). */
export type Loader = () => Promise<{ default: Plugin }>;

/** Serves `source` on the port the host posts; settles once the frame is up, or its plugin failed to load (reported as a fault). A loader
 *  runs once the port is connected, so a module that fails to load leaves the frame answering instead of silent. */
export function frame(source: Plugin | Loader): Promise<void> {
  return new Promise((started, failed) => {
    const heard = (e: MessageEvent) => {
      if (e.source !== parent || !e.ports[0]) return;
      removeEventListener("message", heard);
      start(source, e.ports[0]).then(started, failed);
    };
    addEventListener("message", heard);
  });
}

/** `p`, or a rejection with the signal's reason once it aborts: the abort stays in the frame. */
function local<T>(p: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return p;
  return Promise.race([p, new Promise<never>((_, fail) => (signal.aborted ? fail(signal.reason) : signal.addEventListener("abort", () => fail(signal.reason), { once: true })))]);
}

function bodyOf(plugin: Plugin, kind: string): Body {
  const found = plugin.panes?.find((one) => one.kind === kind);
  if (!found) throw new Error(`plugin ${plugin.id} has no panes ${kind}`);
  return found.Body as Body;
}

async function start(source: Plugin | Loader, port: MessagePort): Promise<void> {
  const root = createRoot(document.getElementById("root")!);
  let settled!: () => void;
  const ready = new Promise<void>((done) => (settled = done));
  const reported = new Set<string>();
  // `render`: nothing of the pane is drawn now, so the host shows the fault in its place.
  const report = (error: unknown, render: boolean) => {
    const { message: words, stack = "" } = error instanceof Error ? error : { message: String(error) };
    const message = error instanceof Refused ? `read ${error.path}: ${error.status}: ${words}` : words;
    if (reported.has(`${render}:${message}`)) return;
    reported.add(`${render}:${message}`);
    void channel.call("fault", { message, stack, render });
  };
  let shown: Body | null = null;
  let last: Record<string, unknown> = {};
  let mounts = 0;
  // Each draw's promise, settled by the next commit: draws batched into one commit settle together.
  const waiting: (() => void)[] = [];
  const committed = () => {
    for (const done of waiting.splice(0)) done();
  };
  // A body that throws in a frame handed state is drawn once more without it: the state may be another version's shape.
  const contained = (error: Error) => {
    const again = shown !== null && dropPaneState();
    report(error, !again);
    if (again) {
      mounts += 1;
      void draw(shown, last);
    }
  };
  const draw = (Shown: Body | null, props: Record<string, unknown>): Promise<void> => {
    if (Shown === null) return Promise.resolve();
    if (Shown !== shown) [shown, mounts] = [Shown, mounts + 1];
    last = props;
    const { hidden, tapes, ...given } = props;
    const { promise, resolve } = Promise.withResolvers<void>();
    waiting.push(resolve);
    root.render(
      <Realm>
        <Tip />
        <Contained key={mounts} report={contained}>
          <PaneShown value={hidden !== true}>
            <Tapes value={(tapes as string[] | undefined) ?? []}>
              <Shown {...given} />
            </Tapes>
          </PaneShown>
        </Contained>
        <Committed done={committed} />
      </Realm>,
    );
    return promise;
  };
  const loaded = Promise.withResolvers<Plugin>();
  const channel: Channel = connect(port, served(loaded.promise, draw, ready));
  setTransport({
    read: (path, signal) => local(channel.call("read", path), signal),
    async verb(path, body, signal) {
      try {
        return (await local(channel.call("verb", path, body), signal)) as Awaited<ReturnType<typeof verb>>;
      } catch (error) {
        if (signal?.aborted) return NO_ANSWER;
        throw error;
      }
    },
    verbOnLeave: (path, body) => void channel.call("verbOnLeave", path, body),
    openSocket(path, on) {
      // A refused socket ends as the window's does on a refused token: down for good.
      const opened = channel.call("openSocket", path, on).then(
        (socket) => socket as { send(msg: object): Promise<unknown>; close(): Promise<unknown> },
        () => (on.down(true), null),
      );
      return { send: (msg) => void opened.then((socket) => socket?.send(msg)), close: () => void opened.then((socket) => socket?.close()) };
    },
    run: (id: string, args?: unknown) => channel.call("run", id, args),
    pickSymbol: () => channel.call("pickSymbol") as Promise<string | null>,
    setChartSymbol: async (symbol) => void (await channel.call("setChartSymbol", symbol)),
    say: (note) => void channel.call("say", note),
    ask: (question) => channel.call("ask", question) as Promise<Answer>,
    picked(on, cls) {
      const following = channel.call("picked", on, cls) as Promise<() => Promise<unknown>>;
      return () => void following.then((stop) => stop());
    },
  });
  window.addEventListener("error", (event) => report(event.error ?? event.message, false));
  window.addEventListener("unhandledrejection", (event) => report(event.reason, false));
  let plugin: Plugin;
  try {
    plugin = typeof source === "function" ? (await source()).default : source;
  } catch (error) {
    report(error, true);
    return;
  }
  loaded.resolve(plugin);
  await channel.call("hello", { api: API, offer: offerOf(plugin) });
  await loadSettings();
  bindPaneState((await channel.call("state").catch(() => null)) as string | null, (text) => channel.call("state", text));
  live();
  watchInput();
  document.documentElement.dataset.framed = "";
  listenOverlays((depth) => void channel.call("overlay", depth));
  const forward = ({ key, code, location, repeat, isComposing, ctrlKey, shiftKey, altKey, metaKey }: KeyboardEvent) =>
    void channel.call("key", { key, code, location, repeat, isComposing, ctrlKey, shiftKey, altKey, metaKey });
  const chord = (event: KeyboardEvent) => event.metaKey || event.ctrlKey || event.altKey;
  window.addEventListener("keydown", (event) => chord(event) && forwards(event, event.target as Element | null) && forward(event), true);
  window.addEventListener("keydown", (event) => {
    if (event.defaultPrevented || chord(event)) return;
    if (event.key === "Escape" && !event.isComposing && closeTopmost()) return event.preventDefault();
    if (forwards(event, event.target as Element | null)) forward(event);
  });
  window.addEventListener("pointerdown", () => void channel.call("pointer"), true);
  settled();
}
