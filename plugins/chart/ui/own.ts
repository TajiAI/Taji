// A drawing's own Lock and Hide, the per-drawing ones: window state
// kept in the kernel's settings, as the kernel's `locked` and `visible` are not on the
// agent's wire.
import { useSyncExternalStore } from "react";
import { keep, setting } from "@taji/plugin";

type Own = { locked: ReadonlySet<string>; hidden: ReadonlySet<string> };
const KEY = "taji.drawings.own";

function load(): Own {
  const raw = setting<{ locked?: string[]; hidden?: string[] }>(KEY, {});
  return { locked: new Set(raw.locked ?? []), hidden: new Set(raw.hidden ?? []) };
}

let own: Own | null = null;
const heard = new Set<() => void>();

/** Lock or unlock, hide or show, drawing `id`. */
export function toggleOwn(what: keyof Own, id: string): void {
  const was = ownNow();
  const next = new Set(was[what]);
  if (!next.delete(id)) next.add(id);
  const now = { ...was, [what]: next };
  own = now;
  keep(KEY, { locked: [...now.locked], hidden: [...now.hidden] });
  for (const hear of heard) hear();
}

export const ownNow = (): Own => (own ??= load());

const subscribe = (hear: () => void) => {
  heard.add(hear);
  return () => heard.delete(hear);
};
export const useOwn = (): Own => useSyncExternalStore(subscribe, ownNow);
