// The host's services a pane calls in either realm, each the frame-safe form of a window-only name: in
// the window the shell's acts (`bindShell`) and the book's pick (`state/account.ts`), in a frame the
// host's over its channel (`via`), which says a frame's note under its plugin's name.
import { useCallback, useEffect, useMemo, useState } from "react";
import type { Form } from "@taji/kit/link/forms";
import type { View } from "../plugin";
import { bookAccount, usePicked } from "../state/account";
import { said } from "@taji/kit/trade/refusal";
import { via, type Transport } from "../state/transport";
import { Refused } from "../state/wire";

/** What the shell binds (`bindShell`, `shell.ts`): held here, so the names below reach it through no window module. */
export type Shell = {
  openPane(kind: string): void;
  openView(view: View): void;
  openLink(form: Form, target?: string): void;
  unlockAgain(): void;
  pickSymbol(): Promise<string | null>;
  say(note: string, refused: boolean): void;
  mention(path: string, name: string, text: string): void;
  /** Drafts a question: "drafted" (its text filled the draft, or it had none), "kept" (the trader's words stood), "full" (the draft's mention cap left no room for the chip). */
  ask(id: string, text: string, rows: string | null): Answer;
};
/** What the composer did with an ask; "none" when the window has no composer. */
export type Answer = "drafted" | "kept" | "full" | "none";
export const bound: Partial<Shell> = {};

/** `note` as the host's note holds it: one line, at most 200 characters. */
export const noteLine = (note: string): string => String(note).replace(/[\x00-\x1f\x7f]+/g, " ").slice(0, 200);

/** The host's symbol search; the picked item, or null when dismissed. */
export function pickSymbol(): Promise<string | null> {
  if (via) return via.pickSymbol();
  return bound.pickSymbol?.() ?? Promise.resolve(null);
}

/** The pane's linked chart set to `symbol`, as its symbol search would: a frame's goes to its host, which refuses it for a pane linked to no
 *  chart; the window binds none, where a pane sets its chart through its own acts. */
export function setChartSymbol(symbol: string): Promise<void> {
  return via ? via.setChartSymbol(symbol) : Promise.resolve();
}

/** One plain line in the host's note, at most 200 chars; a frame's is prefixed with its plugin's name. */
export function say(note: string): void {
  if (via) return via.say(note);
  bound.say?.(noteLine(note), false);
}

/** A refusal's `body` (or its line) on the same note, marked as one; the frame's channel carries a line alone. */
export function sayRefused(body: unknown): void {
  if (via) return via.say(said(body));
  bound.say?.(said(body), true);
}

/** `text` as a chip on the desk's draft under `taji://<path>`, the composer shown; the window's composer binds it (`bindShell`), a frame has none and nothing happens. */
export function mention(path: string, name: string, text: string): void {
  bound.mention?.(path, name, text);
}

/** A question a pane drafts: `text` for the composer, `rows` (any JSON value) on its chip. */
export type Ask = { text?: string; rows?: unknown };

/** `ask` as the composer takes it: `text` a string without control characters but newline and tab, at most 2,000 characters; `rows` as JSON,
 *  at most 16 KiB, else 413 `too_large`; neither, or a `text` that is no string, 400. */
export function asked({ text, rows }: Ask): { text: string; rows: string | null } {
  if (text !== undefined && typeof text !== "string") throw new Refused("ask", 400, { error: "bad_ask", reason: "An ask's text is a string" });
  const words = String(text ?? "").replace(/[\x00-\x08\x0b-\x1f\x7f]/g, "").slice(0, 2000);
  const json = rows === undefined ? null : (JSON.stringify(rows) ?? null);
  if (!words && json === null) throw new Refused("ask", 400, { error: "bad_ask", reason: "An ask carries text or rows" });
  if (json !== null && new TextEncoder().encode(json).length > 16 * 1024) throw new Refused("ask", 413, { error: "too_large", reason: "An ask's rows are 16 KiB of JSON at most" });
  return { text: words, rows: json };
}

/** A question drafted in the composer, shown and focused: `text` its draft when the draft is empty, `rows` a chip `taji://plugin/<id>/ask/<n>`.
 *  Nothing is sent until the trader sends it. Answers the window's state, never rejecting for it: "drafted", "kept" (the trader's own
 *  draft stood over `text`; the chip is added either way), "full" (the draft's mentions leave no room: nothing added, the composer says why)
 *  or "none" (no composer in this window). It rejects only the pane's own mistakes: 400 `bad_ask`, 413 `too_large`, and a frame's 403 `scope` without focus. */
export async function ask(question: Ask): Promise<Answer> {
  if (via) return via.ask(question);
  const { text, rows } = asked(question);
  return bound.ask?.("taji", text, rows) ?? "none";
}

type Picked = { id: string; alias: string; live: boolean } | null;

/** In the window, the book's pick as `usePickedAccount(cls)` answers it, for any `cls`: what the host hands each frame following one. */
export function usePicks(): (cls?: string) => Picked {
  const { rows, book, stage } = usePicked();
  return useCallback(
    (cls?: string) => {
      const row = bookAccount(rows, book, stage, cls);
      return row ? { id: row.id, alias: row.alias, live: row.live } : null;
    },
    [rows, book, stage],
  );
}

function useWindowPick(cls?: string): Picked {
  const pick = usePicks()(cls);
  return useMemo(() => pick, [pick?.id, pick?.alias, pick?.live]);
}

function useFramedPick(transport: Transport, cls?: string): Picked {
  const [pick, setPick] = useState<Picked>(null);
  useEffect(() => transport.picked(setPick, cls), [transport, cls]);
  return pick;
}

/** The account the book picker shows, following it; given `cls`, the book's account among those that trade it; null with none. */
export function usePickedAccount(cls?: string): Picked {
  // `via` is set once, before a frame's first render: each realm calls the same hooks on every render.
  return via ? useFramedPick(via, cls) : useWindowPick(cls);
}
