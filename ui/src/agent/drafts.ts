// A desk's one draft, its composer text and chips, kept in setting `taji.agent.draft.<desk>`: the seam both pages
// already share, so every composer of the desk, in the main page or the Agent's OS window, shows it.
import { useLayoutEffect, useMemo, useRef, useSyncExternalStore } from "react";
import type { ComposerRuntime, QuoteInfo } from "@assistant-ui/react";
import { keep, onSettings, setting, verbOnLeave } from "@taji/plugin";
import { drawnComposer } from "./composer";
import type { Chip } from "./Chat";

export type Draft = { text: string; chips: Chip[] };

const EMPTY: Draft = { text: "", chips: [] };
const KEEP_AFTER_MS = 300;
const keyOf = (desk: string) => `taji.agent.draft.${desk}`;
const valueOf = (draft: Draft) => (draft.text === "" && draft.chips.length === 0 ? null : draft);

/** Typed on this page and not yet kept, by desk. */
const waiting = new Map<string, Draft>();
let timer: ReturnType<typeof setTimeout> | undefined;
const wakes = new Set<() => void>();

export function draftOf(desk: string | null): Draft {
  if (desk === null) return EMPTY;
  return waiting.get(desk) ?? setting<Draft | null>(keyOf(desk), null) ?? EMPTY;
}

export function keepDraft(desk: string, change: Partial<Draft>): void {
  waiting.set(desk, { ...draftOf(desk), ...change });
  wakes.forEach((wake) => wake());
  clearTimeout(timer);
  timer = setTimeout(flushDrafts, KEEP_AFTER_MS);
}

export function flushDrafts(): void {
  clearTimeout(timer);
  const kept = [...waiting];
  waiting.clear();
  for (const [desk, draft] of kept) keep(keyOf(desk), valueOf(draft));
}

addEventListener("pagehide", () => {
  clearTimeout(timer);
  for (const [desk, draft] of waiting) verbOnLeave("ui/settings/set", { key: keyOf(desk), value: valueOf(draft) });
  waiting.clear();
});

export function onDrafts(wake: () => void): () => void {
  wakes.add(wake);
  const off = onSettings(wake);
  return () => {
    wakes.delete(wake);
    off();
  };
}

/** What of words handed back a draft does not hold: their quote and images, and why they came back. */
export type Back = { quote?: QuoteInfo; files?: File[]; line?: string };
/** By desk, until its composer takes it: this page's alone, a file being no setting. */
const backs = new Map<string, Back>();

/** Leaves `back` for the composer of `desk`, not there to take it yet; its `text` goes after the words the desk's draft holds. */
export function leaveBack(desk: string, { text, ...back }: Back & { text?: string }): void {
  const kept = draftOf(desk).text;
  if (text) keepDraft(desk, { text: kept ? `${kept}\n${text}` : text });
  const was = backs.get(desk);
  backs.set(desk, { quote: back.quote ?? was?.quote, files: [...(was?.files ?? []), ...(back.files ?? [])], line: back.line ?? was?.line });
}

/** What was left for `desk`'s composer, left no longer. */
export function takeBack(desk: string): Back | undefined {
  const back = backs.get(desk);
  backs.delete(desk);
  return back;
}

/** The desk's draft text in this conversation's composer, and the composer's text into the draft. Called after
 *  `useExternalStoreRuntime`: its layout effect swaps the thread's composer on a new session, and every layout cleanup
 *  runs before any layout effect, so the subscription never hears the new empty composer before the apply seeds it. */
export function useDraftText(desk: string | null, session: string | null, composer: ComposerRuntime): void {
  const kept = useSyncExternalStore(onDrafts, () => draftOf(desk).text);
  const was = useRef<{ desk: string | null; session: string | null } | null>(null);
  useLayoutEffect(() => {
    const moved = was.current?.desk !== desk || was.current?.session !== session;
    was.current = { desk, session };
    const now = composer.getState().text;
    if (now === kept) return;
    // Another page's keep never takes the words from under the user's caret.
    if (!moved && now !== "" && document.hasFocus() && document.activeElement === drawnComposer("field")) return;
    composer.setText(kept);
  }, [desk, session, kept]);
  // One subscription per conversation: a new session's composer is heard from its seeded text.
  const thread = useMemo(() => ({ desk, session }), [desk, session]);
  useLayoutEffect(() => {
    const { desk } = thread;
    if (desk === null) return;
    // The composer notifies on every adapter set, each render: only an edit is kept, else a focused field left as it
    // was would take back another page's keep.
    let heard = composer.getState().text;
    const off = composer.subscribe(() => {
      const text = composer.getState().text;
      if (text === heard) return;
      heard = text;
      if (text !== draftOf(desk).text) keepDraft(desk, { text });
    });
    return () => {
      off();
      flushDrafts();
    };
  }, [thread]);
}
