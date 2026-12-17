// Whether a written tool's fault or a strategy's hold starts a turn of the user's agent: the setting `taji.agent.wakes`,
// `{"plugins": [<id>], "strategies": [<desk>/<plugin>/<name>]}`, which the kernel's wakes read (`wire/wakes.rs`).
import { useSyncExternalStore } from "react";
import { keep, onSettings, setting } from "@taji/plugin";

const KEY = "taji.agent.wakes";
type OptIn = Partial<Record<"plugins" | "strategies", string[]>>;

const listed = (kind: keyof OptIn) => setting<OptIn>(KEY, {})[kind] ?? [];

/** The id's switch: on while listed; set, the whole value written with it added or removed, sorted, each once. */
export function useWakeOptIn(kind: keyof OptIn, id: string): [boolean, (on: boolean) => void] {
  const read = () => listed(kind).includes(id);
  const on = useSyncExternalStore(onSettings, read, read);
  const set = (next: boolean) => {
    const rest = listed(kind).filter((one) => one !== id);
    keep(KEY, { ...setting<OptIn>(KEY, {}), [kind]: (next ? [...rest, id] : rest).sort() });
  };
  return [on, set];
}
