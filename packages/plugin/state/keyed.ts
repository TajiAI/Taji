// The readers of a keyed store (one stream per key): a key's change wakes only that key's readers, in the next animation
// frame of `lane` (`frame.ts`), so a burst of frames renders a reader once and another key's reader never.
import { useCallback, useMemo, useSyncExternalStore } from "react";
import { schedule, type Lane } from "./frame";

export type KeyedReaders = ReturnType<typeof keyedReaders>;

export function keyedReaders(lane: Lane) {
  const watching = new Map<string, Set<() => void>>();
  return {
    /** `key` changed: its readers wake in the next frame. */
    moved(key: string): void {
      for (const wake of watching.get(key) ?? []) schedule(lane, wake);
    },
    /** Wakes `wake` on a change to any of `keys`, until the returned stop; no keys, no subscription. */
    subscribe(keys: string[], wake: () => void): () => void {
      for (const key of keys) {
        let readers = watching.get(key);
        if (!readers) watching.set(key, (readers = new Set()));
        readers.add(wake);
      }
      return () => {
        for (const key of keys) {
          const readers = watching.get(key);
          readers?.delete(wake);
          if (readers?.size === 0) watching.delete(key);
        }
      };
    },
  };
}

/** `read` of each key in `keys` (newline-joined), in order, woken by `readers`: one array until a key's `version` moves, so
 *  another key's change leaves its identity. `version` and `read` are module-scope: a new one reads afresh. */
export function useKeyed<T>(readers: KeyedReaders, keys: string, version: (key: string) => number | undefined, read: (key: string) => T): T[] {
  const listen = useCallback((wake: () => void) => readers.subscribe(keys === "" ? [] : keys.split("\n"), wake), [readers, keys]);
  const snapshot = useMemo(() => {
    const each = keys === "" ? [] : keys.split("\n");
    const held = { versions: "", shown: [] as T[] };
    return () => {
      const versions = each.map((key) => version(key) ?? "-").join(",");
      if (versions !== held.versions) Object.assign(held, { versions, shown: each.map(read) });
      return held.shown;
    };
  }, [keys, version, read]);
  return useSyncExternalStore(listen, snapshot, snapshot);
}
