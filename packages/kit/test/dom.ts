import { GlobalRegistrator } from "@happy-dom/global-registrator";
import { afterEach } from "bun:test";
import type { ReactNode } from "react";
import type { Root } from "react-dom/client";
import { holdTimers } from "./clock";

/** The settings write answers 200 instead of reaching a network a test has none of. */
export function answerSettings(): void {
  const send = globalThis.fetch;
  globalThis.fetch = ((input, init) => (String(input).endsWith("/verb/ui/settings/set") ? Promise.resolve(Response.json({})) : send(input, init))) as typeof fetch;
}

/** Every read the page asks for stays in flight. */
export function holdWire(): void {
  globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
}

/** A socket that stays opening: happy-dom's would connect off the machine, and its refusal, landing whenever the
 * network answers, lapses a stream and redraws its reader outside `act`. */
class HeldSocket {
  close() {}
  send() {}
}

const mounted: { root: Root; host: HTMLElement }[] = [];
let hooked = false;

async function unmountAll(): Promise<void> {
  const { act } = await import("react");
  for (const { root, host } of mounted.splice(0)) {
    await act(async () => root.unmount());
    host.remove();
  }
}

type Settings = NonNullable<NonNullable<Parameters<typeof GlobalRegistrator.register>[0]>["settings"]>;
type Motion = NonNullable<NonNullable<Settings["device"]>["prefersReducedMotion"]>;
let registered: Motion = "reduce";

/** A DOM for a test that mounts a React root: call it before React is imported (`await import("react")`). Roots `mountIn` made unmount after each test.
 * It prefers reduced motion unless `settings` says otherwise: an animation's real timers land after the test's last `act`
 * on a slow runner. A test asserting motion calls `reduceMotion(false)`, and plays it with `played`. Delayed timers are held (`holdTimers`). */
export function registerDom(url?: string, settings?: Settings): void {
  if (GlobalRegistrator.isRegistered)
    throw new Error("Happy DOM is already registered: test files are sharing one global. Run the package's `pnpm test`, or `bun test --isolate`.");
  registered = settings?.device?.prefersReducedMotion ?? "reduce";
  GlobalRegistrator.register({ url, settings: { ...settings, device: { ...settings?.device, prefersReducedMotion: registered } } });
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true, WebSocket: HeldSocket });
  // happy-dom has no `FontFaceSet`: every font reads as loaded and none loads later.
  Object.assign(document, { fonts: Object.assign(new EventTarget(), { check: () => true }) });
  holdTimers();
  answerSettings();
  if (!hooked)
    afterEach(async () => {
      await unmountAll();
      reduceMotion(registered === "reduce");
    });
  hooked = true;
}

/** Whether `matchMedia("(prefers-reduced-motion: reduce)")` matches, until the test ends: then it is `registerDom`'s again. */
export function reduceMotion(on: boolean): void {
  (window as unknown as { happyDOM: { settings: Settings } }).happyDOM.settings.device!.prefersReducedMotion = on ? "reduce" : "no-preference";
}

/** Until `client` has no read in flight and React Query has handed the last answer to its observers, which it does on a
 * timer: the renders the answers cause are wrapped in an act. Not while a test holds a read open. */
export async function answered(client: { isFetching(): number }): Promise<void> {
  await until(() => client.isFetching() === 0);
  await until(() => true);
}

/** Until `done()`, and at least one timer turn, each turn inside its own `act`: the renders the reads and frames cause land between turns, which one long `act` would hold back. */
export async function until(done: () => boolean): Promise<void> {
  const { act } = await import("react");
  do await act(() => new Promise((turn) => setTimeout(turn, 0)));
  while (!done());
}

/** `until`, each turn a 16 ms frame later on the clock an animation reads, held everywhere else. */
export async function played(done: () => boolean): Promise<void> {
  const held = performance.now;
  let at = held();
  performance.now = () => at;
  try {
    await until(() => ((at += 16), done()));
  } finally {
    performance.now = held;
  }
}

/** `until`'s turns, until `state()` reads the same for `turns` of them in a row. */
export async function quiet(state: () => string, turns = 3): Promise<void> {
  let last = state();
  for (let still = 0; still < turns; ) {
    await until(() => true);
    const now = state();
    still = now === last ? still + 1 : 0;
    last = now;
  }
}

/** Renders `node` into a new div on the body, inside `act`, and returns the div. */
export async function mountIn(node: ReactNode): Promise<HTMLElement> {
  const [{ act }, { createRoot }] = await Promise.all([import("react"), import("react-dom/client")]);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  mounted.push({ root, host });
  await act(async () => root.render(node));
  return host;
}

/** Clicks `target`, or with a `key` sends it that keydown, inside `act`. */
export async function press(target: Element, key?: string, init: KeyboardEventInit = {}): Promise<void> {
  const { act } = await import("react");
  await act(async () => {
    if (key === undefined) (target as HTMLElement).click();
    else target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init }));
  });
}
