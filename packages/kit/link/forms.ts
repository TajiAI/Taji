import { useSyncExternalStore } from "react";

/** A plugin row's `name`, `free` and `mark`, as `GET /read/plugins` carries them. */
export type Provider = { id: string; name?: string; free?: boolean; mark?: { src: string; optical: number | null } | null };
let ROWS = new Map<string, Provider>();
const readers = new Set<() => void>();
/** The shell fills the table when the `plugins` node arrives; a plugin it lacks reads as its slug. */
export function setProviders(rows: Provider[]): void {
  ROWS = new Map(rows.map((one) => [one.id, one]));
  for (const redraw of readers) redraw();
}
const listen = (redraw: () => void) => (readers.add(redraw), () => void readers.delete(redraw));
/** Redraws its component when the table is refilled: a face drawn before the first `plugins` read draws again on it. */
export const useProviders = () => useSyncExternalStore(listen, () => ROWS, () => ROWS);
export const provider = (row: string): Provider | undefined => ROWS.get(row);
/** What the wire names as a provider that is no row of one: `store`, a search row this device holds, and `taji`, the kernel's own arithmetic. */
const OURS: Record<string, string> = { store: "Store", taji: "Taji" };
/** The name a person reads for a provider row, or one of `OURS`; the row key stays the wire's slug. */
export const named = (row: string): string => OURS[row] ?? ROWS.get(row)?.name ?? row;

/** A link form's word: a served one (`link/forms`), or the page's own `vault` or `budget`. */
export type Form = string;
