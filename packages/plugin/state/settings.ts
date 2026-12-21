// The window's settings, which the kernel keeps in `<state dir>/settings.json` (`ui/settings`): read once before the
// first render, then held here so every read is synchronous. Browser storage is keyed by the page's origin, which
// moves with the port; the kernel's file does not.
import { setKeymap } from "@taji/kit/shell/keymap";
import { onFrame } from "./store";
import { read, verb } from "./wire";

let map: Record<string, unknown> = {};
/** Bumped by every `hold`: a read begun before one would undo it, so its answer is dropped. */
let generation = 0;
const listeners = new Set<() => void>();
const told = () => {
  setKeymap(map["taji.keys"]);
  listeners.forEach((one) => one());
};

/** Called on every change to the map, this window's or another client's. */
export const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));

async function fetchAll(): Promise<void> {
  const asked = generation;
  const next = (await read("ui/settings")) as Record<string, unknown> | null;
  if (asked !== generation) return;
  map = next ?? {};
  told();
}

/** Awaited once a token is held, before the first render; another client's change is read again as it is framed, until the returned stop. */
export async function loadSettings(): Promise<() => void> {
  try {
    await fetchAll();
  } catch (e) {
    console.error("settings: the kernel's ui/settings did not load; the defaults stand", e);
  }
  return onFrame((event, frame) => {
    if (event === "lagged" || (event === "changed" && frame.path === "ui/settings")) fetchAll().catch((e) => console.error("settings: reread failed", e));
  });
}

/** The kept value of `key`, else `fallback`; read again after `onSettings` calls. */
export function setting<T>(key: string, fallback: T): T {
  return key in map ? (map[key] as T) : fallback;
}

/** The key a pane keeps `key` under: `<key>.<desk>.<pane>` for its `place`. */
export const paneKey = (key: string, place: string) => `${key}.${place.replaceAll("/", ".")}`;

/** `<key>.<desk>.<pane>` when kept, else `<key>`, else `fallback`. */
export function paneSetting<T>(key: string, place: string, fallback: T): T {
  if (place) {
    const keyed = paneKey(key, place);
    if (keyed in map) return map[keyed] as T;
  }
  return setting(key, fallback);
}

/** Keeps `<key>.<desk>.<pane>` (never `<key>`) when `place` has no key of its own yet. */
export function keepPaneOwn(key: string, place: string, value: unknown): void {
  if (place && !(paneKey(key, place) in map)) keep(paneKey(key, place), value);
}

/** Keeps both `<key>.<desk>.<pane>` and `<key>` (the kind's last pick). */
export function keepPane(key: string, place: string, value: unknown): void {
  if (place) keep(paneKey(key, place), value);
  keep(key, value);
}

/** Kept at once in this window and not posted: for an act that posts `ui/settings/set` itself (`act`). `null` removes the key. */
export function hold(key: string, value: unknown | null): void {
  const next = { ...map };
  if (value === null) delete next[key];
  else next[key] = value;
  map = next;
  generation++;
  told();
}

/** Kept at once in this window, then by the kernel; `null` removes the key. A keep the kernel does not take puts back
 *  what this window held before, unless a later change to the key came since, so the window never shows a value the
 *  kernel does not hold. */
export function keep(key: string, value: unknown | null): void {
  const before = key in map ? map[key] : null;
  hold(key, value);
  const putBack = () => {
    if ((value === null ? !(key in map) : map[key] === value)) hold(key, before);
  };
  verb("ui/settings/set", { key, value })
    .then((answer) => {
      if (answer.status === 200) return;
      putBack();
      const reason = (answer.body as { reason?: unknown } | null)?.reason;
      console.error(`settings: ${key} was not kept (${answer.status})${typeof reason === "string" ? `: ${reason}` : ""}`, answer.body);
    })
    .catch((e) => {
      putBack();
      console.error(`settings: ${key} was not kept`, e);
    });
}
