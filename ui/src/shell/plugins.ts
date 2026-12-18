// What a `GET /read/plugins` row says in words: its helpers, the same in the Plugins dialog (`Apps.tsx`) and the sheet's
// list (`ui/src/sheet/Install.tsx`), and its state in that list, which the dialog's cards say their own way.

/** A row's `[[sidecars]]`: `confined` false for a compiled-in plugin's helper, which runs outside the sandbox, as you. */
export type Sidecar = { name: string; confined: boolean };

/** On, Off, waiting for your consent (a plugin shipped with Taji that runs from boot), or Off and the kernel's reason. */
export const stateOf = (row: { enabled: boolean; reason: string | null }) =>
  row.enabled ? "On" : row.reason === "disabled" ? "Off" : row.reason === "consent" ? "Waits for your consent" : `Off: ${row.reason}`;

/** The helper programs a plugin runs: those outside Taji's sandbox, which run with your access, first; null for none. */
export const helpersOf = (sidecars: Sidecar[] | undefined) => {
  const said = (confined: boolean, one: string, many: string) => {
    const names = (sidecars ?? []).filter((row) => row.confined === confined).map((row) => row.name);
    return names.length === 0 ? null : `${names.length === 1 ? one : many}: ${names.join(", ")}`;
  };
  const outside = said(false, "Helper outside Taji's sandbox, with your access", "Helpers outside Taji's sandbox, with your access");
  return [outside, said(true, "Sandboxed helper", "Sandboxed helpers")].filter(Boolean).join(" · ") || null;
};
