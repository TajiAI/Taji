/** A plugin row's `name` and `free`, as `GET /read/plugins` carries them. */
export type Provider = { id: string; name?: string; free?: boolean };
let ROWS = new Map<string, Provider>();
/** The shell fills the table when the `plugins` node arrives; a plugin it lacks reads as its slug. */
export function setProviders(rows: Provider[]): void {
  ROWS = new Map(rows.map((one) => [one.id, one]));
}
export const provider = (row: string): Provider | undefined => ROWS.get(row);
/** The name a person reads for a provider row, or `store` (a search row this device holds); the row key stays the wire's slug. */
export const named = (row: string): string => (row === "store" ? "Store" : (ROWS.get(row)?.name ?? row));

/** A link form's word: a served one (`link/forms`), or the page's own `vault` or `budget`. */
export type Form = string;
