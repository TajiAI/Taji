// Stamps `<html data-accent>` from `taji.accent`, and tells subscribers whenever the stamped accent changes.
import { setting, subscribe as onSettings } from "./state/settings";

/** The setting that holds the accent. */
export const ACCENT_KEY = "taji.accent";
/** The accents the window offers. */
export const ACCENTS = ["gold", "sky", "iris", "graphite"] as const;

type Accent = (typeof ACCENTS)[number];

const accentOf = (choice: unknown): Accent =>
  typeof choice === "string" && (ACCENTS as readonly string[]).includes(choice) ? (choice as Accent) : "gold";

let current: Accent = "gold";
let stamped = false;
let stop: (() => void) | null = null;

const listeners = new Set<() => void>();
const told = () => listeners.forEach((one) => one());

function apply(): void {
  const next = accentOf(setting<unknown>(ACCENT_KEY, "gold"));
  if (stamped && next === current) return;
  if (typeof document !== "undefined" && document.documentElement) document.documentElement.dataset.accent = next;
  stamped = true;
  if (next === current) return;
  current = next;
  told();
}

/** Stamps `<html data-accent>` now, and again on each change of the settings; then tells. Called once per realm. */
export function followLook(): void {
  stop?.();
  stamped = false;
  stop = onSettings(apply);
  apply();
}

/** The accent as stamped, `gold` before `followLook`: a useSyncExternalStore snapshot. */
export function look(): string {
  return current;
}

/** Calls `listener` whenever the stamped accent changes; returns its stop. */
export function onLook(listener: () => void): () => void {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}
