import type { DeskRow } from "@taji/kit/shell/layout";
import type { View } from "@taji/plugin";
import { keep, type LinkNode } from "@taji/plugin";

/** The setting set by the welcome's Continue: the welcome shows until the user has continued past it once. */
export const WELCOMED = "taji.welcomed";

/** A first run where the welcome was never continued past: at most the one desk Taji opens on, no account but the sim, and no venue linked. */
export function firstRun(desks: DeskRow[], link: LinkNode): boolean {
  return desks.length <= 1 && link.accounts.every((row) => row.brokerage === "sim") && Object.keys(link.venues).length === 0;
}

/** A first run's steps after the welcome, in order. */
export type Step = "agents" | "seal" | "accounts" | "plugins";

/** The steps a first run lists, fixed at its entry: the agent apps only where Taji can register them (`platforms` not
 *  null), the vault's seal only on an unsealed vault. */
export function stepsFor({ platforms, unsealed }: { platforms: boolean; unsealed: boolean }): Step[] {
  return [...(platforms ? (["agents"] as const) : []), ...(unsealed ? (["seal"] as const) : []), "accounts", "plugins"];
}

/** The step after `at`, or the desk after the last. */
export function nextStep(steps: Step[], at: Step): Step | "desk" {
  return steps[steps.indexOf(at) + 1] ?? "desk";
}

/** The window's own doors, as `Shell` reads them at open. */
export type Doors = { first: boolean; connections: boolean; settings: boolean; accounts: boolean; catalog: boolean };

/** The view the window opens on. On a first run the welcome holds the window. */
export function opening(doors: Doors): View {
  if (doors.first) return "first";
  if (doors.connections) return "connections";
  if (doors.settings) return "settings";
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

/** `prev` with the reads' answers folded in, `prev` itself when nothing changed. Past the welcome no answer of `link`'s makes a first run, so the desk draws without waiting on it. A first run is decided once, so a link landing mid-session does not flip the view; a refusal decides the view too, and once decided it stays so. */
export function decide(prev: Decided, desks: Read<DeskRow[]>, link: Read<LinkNode>, welcomed: boolean): Decided {
  const first = prev.first ?? (desks.data === undefined ? null : welcomed ? false : link.data === undefined ? null : firstRun(desks.data, link.data));
  const refusedDesks = heldRefusal(prev.desks, desks);
  const refusedLink = heldRefusal(prev.link, link);
  const decided = prev.decided || first !== null || refusedDesks !== null || refusedLink !== null;
  return first === prev.first && refusedDesks === prev.desks && refusedLink === prev.link && decided === prev.decided ? prev : { first, desks: refusedDesks, link: refusedLink, decided };
}
