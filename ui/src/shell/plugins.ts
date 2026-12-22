// What a `GET /read/plugins` row says in words: its helpers, the same in the Plugins sheet (`apps/Detail.tsx`) and the link
// sheet's list (`ui/src/sheet/Install.tsx`), and its state in that list, which the Plugins sheet says its own way; and which
// plugins shipped with Taji both draw with a switch, and where that switch stands.

/** A row's `[[sidecars]]`: `confined` false for a compiled-in plugin's helper, which runs outside the sandbox, as you. */
export type Sidecar = { name: string; confined: boolean };

/** On, Off, waiting for your consent (a plugin shipped with Taji that runs from boot), or Off and the kernel's reason. */
export const stateOf = (row: { enabled: boolean; reason: string | null }) =>
  row.enabled ? "On" : row.reason === "disabled" ? "Off" : row.reason === "consent" ? "Waits for your consent" : `Off: ${row.reason}`;

/** The helper programs a plugin runs: those outside Taji's sandbox, which run with your access, first; null for none. */
export const helpersOf = (sidecars: Sidecar[] | undefined) => {
  const named = (confined: boolean) => (sidecars ?? []).filter((row) => row.confined === confined).map((row) => row.name);
  const [outside, inside] = [named(false), named(true)];
  return (
    [
      outside.length > 0 && `Its ${outside.join(", ")} ${outside.length === 1 ? "helper runs" : "helpers run"} outside Taji's sandbox, with your access`,
      inside.length > 0 && `Sandboxed ${inside.length === 1 ? "helper" : "helpers"}: ${inside.join(", ")}`,
    ]
      .filter(Boolean)
      .join(" · ") || null
  );
};

/** A `GET /read/plugins` row, as far as a plugin shipped with Taji is drawn and switched by it. */
export type ShippedRow = {
  source: string;
  enabled: boolean;
  reason: string | null;
  /** The panes its window half draws where that half is compiled into the window: Taji's own row's. */
  panes?: unknown[];
  ui?: { panes: unknown[] } | null;
  layers?: unknown[];
  sidecars?: Sidecar[];
  consent?: unknown;
  sandbox?: string | null;
  verbs?: unknown[];
  /** A compiled-in plugin's switch moved since this launch: `false` the next launch leaves it out, `true` seats it. */
  relaunch?: boolean | null;
};

/** Whether a plugin may buy data: a process plugin, which does only inside one of its verb calls still open. */
export const buys = (row: ShippedRow) => row.sandbox != null && (row.verbs?.length ?? 0) > 0;

/**
 * A plugin shipped with Taji drawn with its switch: one that adds a pane or a chart layer, runs a helper, runs from boot
 * or may buy data, or one you turned off; never Taji's own row, and no compiled-in provider, which does none of these.
 */
export const featured = (row: ShippedRow) =>
  row.source === "build" &&
  (row.panes?.length ?? 0) === 0 &&
  ((row.ui?.panes.length ?? 0) + (row.layers?.length ?? 0) + (row.sidecars?.length ?? 0) > 0 || row.consent != null || buys(row) || row.reason === "disabled");

/**
 * Where a shipped plugin's switch stands, so its act is the other way: as the next launch reads it where that differs;
 * one seated on your consent is on, whatever its state, until its consent is withdrawn.
 */
export const switchedOn = (row: ShippedRow) => row.relaunch ?? (row.consent != null ? row.reason !== "consent" : row.reason !== "disabled");

/** A compiled-in plugin's switch the next launch reads; null where none waits. */
export const relaunchOf = (row: ShippedRow) => (row.relaunch == null ? null : row.relaunch ? "On after relaunch" : "Off after relaunch");
