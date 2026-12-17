// What a `GET /read/plugins` row says in words: its helpers, the same in the Plugins dialog (`Apps.tsx`) and the sheet's
// list (`ui/src/sheet/Install.tsx`), and its state in that list, which the dialog's cards say their own way.

/** A row's `[[sidecars]]`: `confined` false for a compiled-in plugin's helper, which runs outside the sandbox, as you. */
export type Sidecar = { name: string; confined: boolean };

/** On, Off, waiting for your consent (a plugin shipped with Taji that runs from boot), or Off and the kernel's reason. */
export const stateOf = (row: { enabled: boolean; reason: string | null }) =>
  row.enabled ? "On" : row.reason === "disabled" ? "Off" : row.reason === "consent" ? "Waits for your consent" : `Off: ${row.reason}`;

/** The helper programs a plugin runs: those outside Taji's sandbox, which run with your access, in a sentence of their
 * own and first; null for none. */
export const helpersOf = (sidecars: Sidecar[] | undefined) => {
  const said = (confined: boolean, how: string) => {
    const names = (sidecars ?? []).filter((one) => one.confined === confined).map((one) => one.name);
    return names.length === 0 ? null : `Runs ${names.length === 1 ? "a helper program" : "helper programs"}${how}: ${names.join(", ")}.`;
  };
  return [said(false, " with your access, outside Taji's sandbox"), said(true, "")].filter(Boolean).join(" ") || null;
};
