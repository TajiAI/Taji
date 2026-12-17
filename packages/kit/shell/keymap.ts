// The live keymap: `SHORTCUTS` as the defaults, the user's `taji.keys` setting over them. The dispatchers ask `is`, every
// hint asks `keysOf`, and the ⌘/ sheet records a chord through `check` and stores `canonical`.
import { useSyncExternalStore } from "react";
import { type Chord, chords, NAMED, SHORTCUTS, type ShortcutId } from "./shortcuts";

export const mac = () => /Mac|iPhone|iPad/i.test((navigator as { userAgentData?: { platform: string } }).userAgentData?.platform ?? navigator.platform);

/** A modifier glyph's word off a Mac, in the order they print there. */
const WORDS: [string, string][] = [
  ["⌃", "Ctrl"],
  ["⌘", "Ctrl"],
  ["⌥", "Alt"],
  ["⇧", "Shift"],
];

/** A shortcut written in Mac glyphs ("⌥ ⇧ B") split into its modifier words and the rest, for anywhere but a Mac. */
function words(keys: string): { mods: string[]; rest: string[] } {
  const mods = WORDS.filter(([glyph]) => keys.includes(glyph)).map(([, word]) => word);
  const rest = WORDS.reduce((left, [glyph]) => left.replaceAll(glyph, " "), keys).replaceAll("↵", "Enter").replaceAll("⌫", "Backspace").split(" ").filter(Boolean);
  return { mods, rest };
}

/** A shortcut as this platform prints it: Mac glyphs on a Mac, else words joined by " + " ("Alt + Shift + B"). */
export function keyText(keys: string, onMac = mac()): string {
  if (onMac) return keys;
  const { mods, rest } = words(keys);
  return [...mods, rest.join(" ")].filter(Boolean).join(" + ");
}

/** A key's chips: one per modifier (its glyph on a Mac, else its word), then the rest as one ("Double click"). */
export function keyChips(keys: string, onMac = mac()): string[] {
  if (!onMac) {
    const { mods, rest } = words(keys);
    return [...mods, rest.join(" ")].filter(Boolean);
  }
  const tokens = keys.split(" ");
  const mod = (token: string) => WORDS.some(([glyph]) => glyph === token);
  return [...tokens.filter(mod), tokens.filter((token) => !mod(token)).join(" ")].filter(Boolean);
}

/** The letter each key's place types on the active layout (`KeyS` → `o` on Dvorak), where the browser says (Chromium's Keyboard Map). */
let layout: ReadonlyMap<string, string> | null = null;
/** The layout map to read letters by; a test's own, or null where the browser offers none. */
export function setLayout(map: ReadonlyMap<string, string> | null) {
  layout = map;
}
type KeyboardMap = { getLayoutMap?: () => Promise<ReadonlyMap<string, string>> };
function readLayout() {
  (globalThis.navigator as { keyboard?: KeyboardMap } | undefined)?.keyboard?.getLayoutMap?.().then(setLayout, () => {});
}
// Read at load and again on focus: the layout may change while the window is away.
if (typeof window !== "undefined") {
  readLayout();
  window.addEventListener("focus", readLayout);
}

const LATIN = /^[a-z]$/i;
/**
 * The letter a key names, upper case, and whether it is known: the one it types, so a Dvorak or AZERTY layout's keys are
 * their own letters; where it types none (Option's rewrites on a Mac, `†` for T) the one the layout map gives its place;
 * failing both (a Cyrillic layout, no map) the letter at its QWERTY place, a guess.
 */
export function letterOf(e: Pick<KeyboardEvent, "key" | "code">): { letter: string | null; known: boolean } {
  if (LATIN.test(e.key)) return { letter: e.key.toUpperCase(), known: true };
  const mapped = layout?.get(e.code);
  if (mapped && LATIN.test(mapped)) return { letter: mapped.toUpperCase(), known: true };
  return { letter: /^Key[A-Z]$/.test(e.code) ? e.code.slice(3) : null, known: false };
}

type Press = Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">;

const PUNCT = ",./\\;'[]-=`";
const CODE_PUNCT: Record<string, string> = { Comma: ",", Period: ".", Slash: "/", Backslash: "\\", Semicolon: ";", Quote: "'", BracketLeft: "[", BracketRight: "]", Minus: "-", Equal: "=", Backquote: "`" };

/** The chord an event is, its modifiers as reported: a letter by `letterOf`'s rule, a digit or other punctuation by the key's place (⌥ rewrites `key` on a Mac), a named key as `key` spells it. */
export function pressed(e: Press): Chord {
  const digit = /^Digit(\d)$/.exec(e.code)?.[1];
  const key = letterOf(e).letter ?? digit ?? (e.key.length === 1 && PUNCT.includes(e.key) ? e.key : undefined) ?? (Object.hasOwn(CODE_PUNCT, e.code) ? CODE_PUNCT[e.code] : undefined) ?? e.key;
  return { ctrl: e.ctrlKey, meta: e.metaKey, alt: e.altKey, shift: e.shiftKey, key };
}

/** The stored form of a chord: modifiers in the table's order (⌃ ⌘ ⌥ ⇧), then the key in its glyphs. */
export function canonical(chord: Chord): string {
  const glyph = Object.entries(NAMED).find(([, key]) => key === chord.key)?.[0];
  const key = glyph ?? (/^[a-z]$/i.test(chord.key) ? chord.key.toUpperCase() : chord.key);
  return [chord.ctrl && "⌃", chord.meta && "⌘", chord.alt && "⌥", chord.shift && "⇧", key].filter(Boolean).join(" ");
}

const sameChord = (a: Chord, b: Chord) => a.ctrl === b.ctrl && a.meta === b.meta && a.alt === b.alt && a.shift === b.shift && a.key === b.key;

/** The user's chords by row, replaced whole by each `setKeymap`. */
export type Overrides = Readonly<Record<string, string | null>>;
let overrides: Record<string, string | null> = {};
let refused: Record<string, string> = {};
const listeners = new Set<() => void>();

/** The row's live chord in the table's glyph form: the user's (`held`, `useKeymap`'s answer), else the default; null where the user cleared it. */
export function keysOf(id: ShortcutId, held: Overrides = overrides): string | null {
  return Object.hasOwn(held, id) ? held[id]! : SHORTCUTS[id].keys;
}

/** The row's default chord, which the ⌘/ sheet's Reset restores; a hint asks `keysOf`. */
export const defaultKeys = (id: ShortcutId): string => SHORTCUTS[id].keys;

/**
 * Spread on a control: the tooltip's chord, and the same chord in ARIA's form ("Meta+W", Control off a Mac, as `route` binds
 * it) for assistive tech; a gesture has no ARIA form, and a row the user cleared names no key. `nth` picks one key of a range row ("⌥ 1–9"). `here: false` on a pane's
 * control while its pane is not the focused one names no key: the key acts on the focused pane (its symbol, for ⇧B).
 */
export function tipKeys(id: ShortcutId, { nth, here = true }: { nth?: number; here?: boolean } = {}, onMac = mac()): { "data-tip-keys"?: string; "aria-keyshortcuts"?: string } {
  const live = keysOf(id);
  if (!here || live === null) return {};
  const keys = nth === undefined ? live : live.replace(/\d–\d$/, String(nth));
  const named = chords(keys)
    .map((chord) => [(chord.ctrl || (chord.meta && !onMac)) && "Control", chord.meta && onMac && "Meta", chord.alt && "Alt", chord.shift && "Shift", chord.key].filter(Boolean).join("+"))
    .join(" ");
  return { "data-tip-keys": keys, "aria-keyshortcuts": named || undefined };
}

/** The row's live chord as this platform prints it; empty where the user cleared it. */
export function keyLabel(id: ShortcutId, onMac?: boolean): string {
  const keys = keysOf(id);
  return keys === null ? "" : keyText(keys, onMac);
}

/** Whether the event is one of the row's live chords. ⌘ is Meta on a Mac and Ctrl elsewhere, ⌃ is Ctrl; with `lenient`, Ctrl alone also takes a ⌘ chord (the chart's rule). */
export function is(event: Press, id: ShortcutId, lenient = false): boolean {
  const keys = keysOf(id);
  if (keys === null) return false;
  const p = pressed(event);
  const onMac = mac();
  return chords(keys).some((c) => {
    if (c.key !== p.key || c.alt !== p.alt || c.shift !== p.shift) return false;
    if (p.ctrl === (c.ctrl || (!onMac && c.meta)) && p.meta === (onMac && c.meta)) return true;
    return lenient && onMac && c.meta && !c.ctrl && p.ctrl && !p.meta;
  });
}

const FIXED: Partial<Record<ShortcutId, string>> = {
  interval: "A digit or comma opens the interval box only on the chart",
  intervalComma: "A digit or comma opens the interval box only on the chart",
  dockApp: "Each dock app has its own number",
  escape: "Esc always cancels",
  settings: "The app menu names it",
  shortcuts: "The app menu names it",
};

/** True for a command row; else the reason the row's keys are fixed. */
export function changeable(id: ShortcutId): true | string {
  if (Object.hasOwn(FIXED, id)) return FIXED[id]!;
  const via: readonly string[] = [SHORTCUTS[id].via].flat();
  if (via.includes("gesture")) return "A pointer gesture";
  if (via.includes("local")) return "Its list owns its keys";
  return true;
}

const RESERVED: [string, string?][] = [["Tab", "focus"], ["⇧ Tab", "focus"], ["↵", "enter"], ["Esc", "cancel"], ["⌘ Q"], ["⌘ H"], ["⌘ ⌥ H"], ["⌘ M"], ["⌘ ⇧ W"], ["⌘ `"], ["⌘ Tab"], ["⌘ Space"]];
/** The command rows that act from a text field (`keys.ts`'s `windowKey`). */
export const WINDOW_KEYS = ["closePane", "newLayout", "splitRight", "newConversation", "search", "voice", "keep"] as const;

/** Whether `keys` can be `id`'s chord now: fine, refused with its reason, or held by another command row. */
export function check(id: ShortcutId, keys: string): { ok: true } | { refused: string } | { clash: ShortcutId } {
  const fixed = changeable(id);
  if (fixed !== true) return { refused: fixed };
  const parsed = chords(keys);
  if (parsed.length !== 1) return { refused: "Press one key with its modifiers" };
  const chord = parsed[0]!;
  const text = keyText(canonical(chord));
  const reserved = RESERVED.find(([reserved]) => sameChord(chords(reserved)[0]!, chord));
  if (reserved) return { refused: reserved[1] ? `${text} is kept for ${reserved[1]}` : `${text} is the system's` };
  if (!chord.ctrl && !chord.meta && !chord.alt && chord.key.length === 1) return { refused: `${text} would type` };
  // `route` leaves every ⌃ chord to the system and the field (⌃A, ⌃E on a Mac).
  if (chord.ctrl && [SHORTCUTS[id].via].flat().includes("route")) return { refused: `${SHORTCUTS[id].label} takes ⌘, not ⌃` };
  if ((WINDOW_KEYS as readonly ShortcutId[]).includes(id) && !chord.meta) return { refused: `${SHORTCUTS[id].label} needs ⌘ to act from a text field` };
  // Rows that share this row's default (⌫ on a drawing and on the watchlist) act in different places.
  const home = chords(SHORTCUTS[id].keys);
  const holders = (Object.keys(SHORTCUTS) as ShortcutId[]).filter((other) => {
    const held = keysOf(other);
    return other !== id && held !== null && chords(held).some((c) => sameChord(c, chord)) && !chords(SHORTCUTS[other].keys).some((c) => home.some((h) => sameChord(c, h)));
  });
  const wall = holders.find((other) => changeable(other) !== true);
  if (wall) return { refused: `${text} is ${SHORTCUTS[wall].label}` };
  return holders[0] ? { clash: holders[0] } : { ok: true };
}

/** Takes the `taji.keys` setting's value; an entry that cannot apply is left to `broken`. A cleared row (null) applies first, so a Reassign's pair holds in any key order. */
export function setKeymap(stored: unknown): void {
  const entries = stored && typeof stored === "object" && !Array.isArray(stored) ? Object.entries(stored) : [];
  overrides = {};
  refused = {};
  for (const [id, value] of [...entries.filter(([, v]) => v === null), ...entries.filter(([, v]) => v !== null)]) {
    if (!Object.hasOwn(SHORTCUTS, id)) refused[id] = "Not a command";
    else if (value !== null && typeof value !== "string") refused[id] = "Not a key";
    else if (changeable(id as ShortcutId) !== true) refused[id] = changeable(id as ShortcutId) as string;
    else if (value === null) overrides[id] = null;
    else {
      const verdict = check(id as ShortcutId, value);
      if ("ok" in verdict) overrides[id] = canonical(chords(value)[0]!);
      else refused[id] = "refused" in verdict ? verdict.refused : `${keyText(canonical(chords(value)[0]!))} is ${SHORTCUTS[verdict.clash].label}`;
    }
  }
  for (const listener of listeners) listener();
}

/** The stored entries that did not apply, each with its reason. */
export const broken = (): Record<string, string> => ({ ...refused });

export function subscribeKeymap(listener: () => void): () => void {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

/** The user's chords, one object per keymap: a component that reads `keysOf` calls it to render again on a change. The server snapshot lets a string render (`renderToString`) read it. */
export const useKeymap = (): Overrides => useSyncExternalStore(subscribeKeymap, () => overrides, () => overrides);
