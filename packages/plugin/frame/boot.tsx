// A framed pane's entry (`frame(plugin)`, imported by frame entries only): takes the port the host posts, reaches the
// kernel through it (`setTransport`), says `hello` with what the plugin offers (`offerOf`), and renders the contribution
// the host mounts inside `Realm` (`home` none, where the plugin's items run). A chord (⌘, Ctrl or ⌥) goes to the host's keymap whatever the pane does
// with it; a bare key only when the pane left it and no field of the frame holds it, Esc first closing the frame's own
// topmost overlay. A pointer pressed anywhere in the frame is the host's to hear too.
import type { ComponentType } from "react";
import { createRoot } from "react-dom/client";
import { forwards } from "@taji/kit/shell/keys";
import { followLook } from "../look";
import type { CommandAt, MenuAt, Plugin } from "../plugin";
import { Realm, watchInput } from "../realm";
import { loadSettings } from "../state/settings";
import { connect as live } from "../state/store";
import { setTransport } from "../state/transport";
import { NO_ANSWER, type verb } from "../state/wire";
import { say } from "../ui/host";
import { closeTopmost, listenOverlays } from "../ui/overlays";
import { API, connect, type Channel } from "./channel";
import type { Offer, Region } from "./host";

type Body = ComponentType<Record<string, unknown>>;

/** What `plugin` contributes, as its manifest's `[ui]` must declare it. */
export function offerOf(plugin: Plugin): Offer {
  return { id: plugin.id, panes: (plugin.panes ?? []).map((pane) => pane.kind).sort(), items: (plugin.items ?? []).map((item) => `${item.slot}/${item.id}`).sort() };
}

/** What the frame answers the host: `mount` draws a region's body once `ready`, `props` draws it again, `closeTopmost` its Esc,
 *  `item` runs the plugin's item `<slot>`/`<id>` with the slot's payload object (`MenuAt` for `chart.menu@1`, `{arg, at}` for
 *  `composer.command@1`; `chart.menu@1` rejections go through `say`, others reject back to the caller). */
export function served(plugin: Plugin, draw: (body: Body | null, props: Record<string, unknown>) => void, ready: Promise<void>) {
  let body: Body | null = null;
  return {
    async mount(region: Region, id: string, props: Record<string, unknown>) {
      await ready;
      body = region === "home" ? null : bodyOf(plugin, region, id);
      draw(body, props);
    },
    async props(next: Record<string, unknown>) {
      await ready;
      draw(body, next);
    },
    closeTopmost: () => closeTopmost(),
    async item(slot: string, id: string, payload: unknown) {
      await ready;
      const found = (plugin.items ?? []).find((one) => one.slot === slot && one.id === id);
      if (!found) throw new Error(`plugin ${plugin.id} has no item ${slot}/${id}`);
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
  };
}

export function frame(plugin: Plugin): void {
  const heard = (e: MessageEvent) => {
    if (e.source !== parent || !e.ports[0]) return;
    removeEventListener("message", heard);
    void start(plugin, e.ports[0]);
  };
  addEventListener("message", heard);
}

/** `p`, or a rejection with the signal's reason once it aborts: the abort stays in the frame. */
function local<T>(p: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return p;
  return Promise.race([p, new Promise<never>((_, fail) => (signal.aborted ? fail(signal.reason) : signal.addEventListener("abort", () => fail(signal.reason), { once: true })))]);
}

function bodyOf(plugin: Plugin, region: Exclude<Region, "home">, id: string): Body {
  const all: { id?: string; kind?: string; Body?: unknown }[] = plugin[region] ?? [];
  const found = all.find((one) => (one.kind ?? one.id) === id);
  if (!found?.Body) throw new Error(`plugin ${plugin.id} has no ${region} ${id}`);
  return found.Body as Body;
}

async function start(plugin: Plugin, port: MessagePort): Promise<void> {
  followLook();
  const root = createRoot(document.getElementById("root")!);
  let settled!: () => void;
  const ready = new Promise<void>((done) => (settled = done));
  const draw = (Shown: Body | null, props: Record<string, unknown>) => {
    if (Shown === null) return;
    root.render(
      <Realm>
        <Shown {...props} />
      </Realm>,
    );
  };
  const channel: Channel = connect(port, served(plugin, draw, ready));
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
    say: (note) => void channel.call("say", note),
    picked(on) {
      const following = channel.call("picked", on) as Promise<() => Promise<unknown>>;
      return () => void following.then((stop) => stop());
    },
  });
  await channel.call("hello", { api: API, offer: offerOf(plugin) });
  await loadSettings();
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
