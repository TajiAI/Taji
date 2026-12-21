// A pane's declared state, carried from one frame of it to the next: what each `usePaneState` holds and where each labelled
// scroll region stands is pushed to the host as one JSON text (`state(text)`), and the next frame of the pane pulls it at
// boot (`bindPaneState`). The host holds the text without reading it. Unbound (outside a frame) the hooks are React's and the kit's.
import { useCallback, useEffect, useState } from "react";
import { useScrollRegion as useKitScrollRegion } from "@taji/kit/ui/scrollRegion";
import { Refused } from "./wire";

/** The longest snapshot the host holds, in characters. */
export const STATE_MAX = 65_536;
/** One push per this long, trailing. */
export const STATE_MS = 100;
/** The longest a handed scroll offset waits on its region's rows, from the region's attach. */
const RESTORE_MS = 2000;

type Snapshot = { state: Record<string, unknown>; scroll: Record<string, [number, number]> };

let send: ((snapshot: string) => Promise<unknown>) | null = null;
let handed: Snapshot = { state: {}, scroll: {} };
let wasHanded = false;
const kept: Snapshot = { state: {}, scroll: {} };
let lastSent: string | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
let stopped = false;
const warned = new Set<string>();
const restoring = new Set<Promise<void>>();

function warnOnce(key: string, message: string): void {
  if (warned.has(key)) return;
  warned.add(key);
  console.warn(message);
}

const record = (obj: unknown): obj is Record<string, unknown> => typeof obj === "object" && obj !== null && !Array.isArray(obj);

function parsed(text: string | null): Snapshot {
  try {
    const held: unknown = text === null ? null : JSON.parse(text);
    if (record(held) && record(held.state) && record(held.scroll)) return { state: held.state, scroll: held.scroll as Snapshot["scroll"] };
  } catch {}
  return { state: {}, scroll: {} };
}

const EMPTY = JSON.stringify({ state: {}, scroll: {} });
// Handed keys no hook has read yet ride along: a hook behind a tab mounts after boot and still finds its state.
const snapshot = () => JSON.stringify({ state: { ...handed.state, ...kept.state }, scroll: { ...handed.scroll, ...kept.scroll } });

function arm(): void {
  if (send && !stopped && timer === undefined) timer = setTimeout(push, STATE_MS);
}

function push(): void {
  timer = undefined;
  const text = snapshot();
  if (!send || text === lastSent) return;
  const over = text.length > STATE_MAX;
  if (over) warnOnce("\0max", `This pane's state is over ${STATE_MAX} characters, so the next version of it starts without it.`);
  else warned.delete("\0max");
  // Over the cap the host's older snapshot is stale, so the pane's next version starts clean as the warning says.
  const out = over ? EMPTY : text;
  if (over && (lastSent === null || lastSent === EMPTY)) return;
  lastSent = out;
  send(out).catch((error: unknown) => {
    if (lastSent === out) lastSent = null;
    if (error instanceof Refused && error.status === 429) return arm();
    stopped = true;
    warnOnce("\0send", `This pane's state is not kept: ${error instanceof Error ? error.message : String(error)}`);
  });
}

/** Boot: what the host held (`null`: nothing) and where pushes go. Unparseable text is nothing. */
export function bindPaneState(held: string | null, to: (snapshot: string) => Promise<unknown>): void {
  send = to;
  handed = parsed(held);
  kept.state = {};
  kept.scroll = {};
  stopped = false;
  warned.clear();
  clearTimeout(timer);
  timer = undefined;
  wasHanded = Object.keys(handed.state).length + Object.keys(handed.scroll).length > 0;
  lastSent = held;
  // Once, so a key no hook uses in this frame is not carried past it.
  arm();
}

/** Boot: forgets handed and kept state and pushes the empty snapshot; true once, when handed state existed. */
export function dropPaneState(): boolean {
  if (!send) return false;
  const was = wasHanded;
  wasHanded = false;
  handed = { state: {}, scroll: {} };
  kept.state = {};
  kept.scroll = {};
  clearTimeout(timer);
  push();
  return was;
}

/** Boot: settles when no handed scroll offset still waits on its region, each waiting at most 2 s from its attach. */
export async function scrollRestored(): Promise<void> {
  while (restoring.size) await Promise.all(restoring);
}

/** `useState` whose value outlives the frame: kept under `key` for this pane, handed to the next frame of it. */
export function usePaneState<T>(key: string, initial: T | (() => T)): [T, (next: T | ((prev: T) => T)) => void] {
  const [value, set] = useState<T>(() => {
    if (send && Object.hasOwn(kept.state, key)) return kept.state[key] as T;
    if (send && Object.hasOwn(handed.state, key)) return handed.state[key] as T;
    return typeof initial === "function" ? (initial as () => T)() : initial;
  });
  useEffect(() => {
    if (!send) return;
    let json: string | undefined;
    try {
      json = JSON.stringify(value);
    } catch {}
    if (json === undefined) {
      delete kept.state[key];
      delete handed.state[key];
      warnOnce(key, `usePaneState("${key}") holds a value JSON cannot, so the next version of this pane starts without it.`);
    } else kept.state[key] = value;
    arm();
  }, [key, value]);
  return [value, set];
}

/** The kit's `useScrollRegion`; with a `label`, its scroll offset is kept under the label and restored once in the next frame. */
export function useScrollRegion<T extends HTMLElement = HTMLDivElement>(label?: string): ReturnType<typeof useKitScrollRegion<T>> {
  const kit = useKitScrollRegion<T>(label);
  const [node, setNode] = useState<T | null>(null);
  const kitRef = kit.ref;
  const ref = useCallback(
    (el: T | null) => {
      kitRef(el);
      setNode(el);
    },
    [kitRef],
  );
  useEffect(() => (send && label && node ? follow(label, node) : undefined), [label, node]);
  return { ...kit, ref };
}

/** Records `node`'s offset under `label`, and restores a handed one: applied as its rows arrive until it holds, the trader scrolls, or `RESTORE_MS` pass. */
function follow(label: string, node: HTMLElement): () => void {
  const onScroll = () => {
    kept.scroll[label] = [node.scrollLeft, node.scrollTop];
    arm();
  };
  node.addEventListener("scroll", onScroll, { passive: true });
  const to = Object.hasOwn(handed.scroll, label) ? handed.scroll[label] : undefined;
  let end = () => {};
  if (Array.isArray(to) && typeof to[0] === "number" && typeof to[1] === "number") {
    delete handed.scroll[label];
    kept.scroll[label] = [to[0], to[1]];
    const [left, top] = to;
    const holds = () => Math.abs(node.scrollLeft - left) <= 1 && Math.abs(node.scrollTop - top) <= 1;
    const apply = () => {
      node.scrollTo(left, top);
      if (holds()) end();
    };
    const interrupts = ["wheel", "touchmove", "keydown", "pointerdown"] as const;
    const watch = new MutationObserver(apply);
    let settled!: () => void;
    const done = new Promise<void>((resolve) => (settled = resolve));
    const limit = setTimeout(() => end(), RESTORE_MS);
    end = () => {
      watch.disconnect();
      clearTimeout(limit);
      for (const name of interrupts) node.removeEventListener(name, end);
      restoring.delete(done);
      settled();
      end = () => {};
    };
    restoring.add(done);
    for (const name of interrupts) node.addEventListener(name, end, { passive: true });
    watch.observe(node, { childList: true, subtree: true });
    apply();
  }
  return () => {
    node.removeEventListener("scroll", onScroll);
    end();
  };
}
