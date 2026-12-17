import type { DeskRow } from "@taji/kit/shell/layout";
import type { View } from "@taji/plugin";
import { keep, type LinkNode } from "@taji/plugin";

/** The setting set by the welcome's Continue: the welcome shows until the user has continued past it once. */
export const WELCOMED = "taji.welcomed";

/** A first run: at most the one desk Taji opens on, no account but the sim, no venue linked, and the welcome not yet continued past. */
export function firstRun(desks: DeskRow[], link: LinkNode, welcomed = false): boolean {
  return !welcomed && desks.length <= 1 && link.accounts.every((row) => row.brokerage === "sim") && Object.keys(link.venues).length === 0;
}

/** The board's one quiet line, or null with nothing on: a brokerage or venue the user linked, else that free public data is on. */
export function boardFoot(real: string | undefined, keylessOn: boolean): string | null {
  if (real) return `${real[0]!.toUpperCase()}${real.slice(1)} linked.`;
  return keylessOn ? "Free public data is on." : null;
}

/** The board's primary act: on to the next step, or into Taji; "without connecting" while its step has nothing connected. */
export function boardGo(step: "agent" | "link", connected: boolean): string {
  if (!connected) return "Continue without connecting";
  return step === "agent" ? "Continue" : "Continue to Taji";
}

/** The window's own doors, as `Shell` reads them at open. */
export type Doors = { first: boolean; connections: boolean; accounts: boolean; catalog: boolean };

/** The view the window opens on. On a first run the welcome holds the window. */
export function opening(doors: Doors): View {
  if (doors.first) return "first";
  if (doors.connections) return "connections";
  if (doors.accounts) return "accounts";
  return doors.catalog ? "catalog" : "desk";
}

/** The welcome's Continue: kept with the window's settings, so no later launch shows the welcome again. */
export function continueWelcome(): View {
  keep(WELCOMED, true);
  return "desk";
}

/** A read's refusal, held from the first one until an answer lands: a newly mounted reader reads it again, which
 *  empties its error while in flight, and the window keeps saying the refusal rather than flipping back to waiting. */
export const heldRefusal = (held: Error | null, read: { data: unknown; error: Error | null }): Error | null =>
  read.data !== undefined ? null : (read.error ?? held);

/** What the window decided from its first answers, each kept once reached: whether this is a first run, the refusals held, and that the view is decided at all. */
export type Decided = { first: boolean | null; desks: Error | null; link: Error | null; decided: boolean };
export const UNDECIDED: Decided = { first: null, desks: null, link: null, decided: false };

type Read<T> = { data: T | undefined; error: Error | null };

/** `prev` with the reads' answers folded in, `prev` itself when nothing changed. A first run is decided once, so a link landing mid-session does not flip the view; a refusal decides the view too, and once decided it stays so. */
export function decide(prev: Decided, desks: Read<DeskRow[]>, link: Read<LinkNode>, welcomed: boolean): Decided {
  const first = prev.first ?? (link.data !== undefined && desks.data !== undefined ? firstRun(desks.data, link.data, welcomed) : null);
  const refusedDesks = heldRefusal(prev.desks, desks);
  const refusedLink = heldRefusal(prev.link, link);
  const decided = prev.decided || first !== null || refusedDesks !== null || refusedLink !== null;
  return first === prev.first && refusedDesks === prev.desks && refusedLink === prev.link && decided === prev.decided ? prev : { first, desks: refusedDesks, link: refusedLink, decided };
}
