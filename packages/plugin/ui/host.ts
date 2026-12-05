// The host's services a pane calls in either realm, each the frame-safe form of a window-only name: in
// the window the shell's acts (`bindShell`) and the book's pick (`state/account.ts`), in a frame the
// host's over its channel (`via`), which says a frame's note under its plugin's name.
import { useEffect, useMemo, useState } from "react";
import type { Form } from "@taji/kit/link/forms";
import type { View } from "../plugin";
import { useBookAccount } from "../state/account";
import { via, type Transport } from "../state/transport";

/** What the shell binds (`bindShell`, `shell.ts`): held here, so the names below reach it through no window module. */
export type Shell = {
  openPane(kind: string): void;
  openView(view: View): void;
  openLink(form: Form, target?: string): void;
  unlockAgain(): void;
  pickSymbol(): Promise<string | null>;
  say(note: string): void;
};
export const bound: Partial<Shell> = {};

/** `note` as the host's note holds it: one line, at most 200 characters. */
export const noteLine = (note: string): string => String(note).replace(/[\x00-\x1f\x7f]+/g, " ").slice(0, 200);

/** The host's symbol search; the picked item, or null when dismissed. */
export function pickSymbol(): Promise<string | null> {
  if (via) return via.pickSymbol();
  return bound.pickSymbol?.() ?? Promise.resolve(null);
}

/** One line in the host's note (where a refusal is said), at most 200 chars; a frame's is prefixed with its plugin's name. */
export function say(note: string): void {
  if (via) return via.say(note);
  bound.say?.(noteLine(note));
}

type Picked = { id: string; alias: string; live: boolean } | null;

function useWindowPick(): Picked {
  const row = useBookAccount();
  return useMemo(() => (row ? { id: row.id, alias: row.alias, live: row.live } : null), [row?.id, row?.alias, row?.live]);
}

function useFramedPick(transport: Transport): Picked {
  const [pick, setPick] = useState<Picked>(null);
  useEffect(() => transport.picked(setPick), [transport]);
  return pick;
}

/** The account the book picker shows, following it; null with none. */
export function usePickedAccount(): Picked {
  // `via` is set once, before a frame's first render: each realm calls the same hooks on every render.
  return via ? useFramedPick(via) : useWindowPick();
}
