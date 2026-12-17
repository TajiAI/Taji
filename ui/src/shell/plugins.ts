// What a `GET /read/plugins` row says in words, the same in the Plugins dialog (`Apps.tsx`) and the sheet's list
// (`ui/src/sheet/Install.tsx`).

/** A row's `[[sidecars]]`: `confined` false for a compiled-in plugin's helper, which runs outside the sandbox, as you. */
export type Sidecar = { name: string; confined: boolean };

/** On, Off, waiting for your consent (a plugin shipped with Taji that runs from boot), or Off and the kernel's reason. */
export const stateOf = (row: { enabled: boolean; reason: string | null }) =>
  row.enabled ? "On" : row.reason === "disabled" ? "Off" : row.reason === "consent" ? "Waits for your consent" : `Off: ${row.reason}`;

/** The helpers a plugin runs beside itself, one that runs outside the sandbox said so; null for none. */
export const helpersOf = (sidecars: Sidecar[] | undefined) =>
  sidecars && sidecars.length > 0 ? `Runs beside it: ${sidecars.map((one) => (one.confined ? one.name : `${one.name} (outside the sandbox)`)).join(", ")}` : null;
