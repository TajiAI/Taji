// What Quit Taji stops, as the kernel's `busy` read names it: what runs, and what Taji works itself (`held`), which a
// `ui/quit` without `stop_exits` is refused over. Import-free so the window's own Quit (`window/src/quit.ts`) says the same.

/** `GET /read/busy`. */
export type Busy = { running: string[]; held: string[] };

/** The `held` of a `ui/quit` refused 409 `holds_exits`, else null. */
export function heldRefusal(status: number, body: unknown): string[] | null {
  const refused = body as { error?: string; held?: string[] } | null;
  return status === 409 && refused?.error === "holds_exits" ? (refused.held ?? []) : null;
}

/** The confirm's body for what `busy` names running and held. */
export function quitSaid(names: string[], held: string[]): string {
  const said: string[] = [];
  if (names.length === 1)
    said.push(`${names[0]} is running. It stops until Taji is open again and the vault is unlocked. It does not close positions.`);
  else if (names.length > 1)
    said.push(`${names.length} are running: ${names.join(", ")}. They stop until Taji is open again and the vault is unlocked. They do not close positions.`);
  if (held.length === 1) said.push(`Taji holds 1 exit: ${held[0]}. It is not sent while Taji is closed. Positions stay open.`);
  else if (held.length > 1) said.push(`Taji holds ${held.length} exits: ${held.join(", ")}. They are not sent while Taji is closed. Positions stay open.`);
  return said.join(" ");
}
