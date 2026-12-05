// Every sound's name, apart from the page: the window's process (`window/src/cues.ts`) decides cues by these too.

/** Taji's own execution sounds (`render.ts`). */
export const SOUNDS = ["3 Notes Reverb", "Alarm Clock", "Beep-beep", "Calling", "Chirpy", "Fault", "Hand Bell", "Thin"] as const;
export type Sound = (typeof SOUNDS)[number];

/** The alert's own sound (`chart/toasts.tsx`), beside the execution sounds. */
export const CHIME = "Taji chime";
export type Named = Sound | typeof CHIME;

/** One of the user's own sounds, `ui/sounds`' row: its name in every pick, its file under `<state dir>/sounds/`. */
export type OwnSound = { name: string; file: string };
/** Where the kernel serves an own sound: beside the page, same origin, read by the page that never signs in too. */
export const ownUrl = (file: string): string => `/app/sounds/${encodeURIComponent(file)}`;
/** A sound a cue may name: one of Taji's, or one of the user's `own`. */
export const known = (value: unknown, own: readonly OwnSound[]): value is string =>
  SOUNDS.includes(value as Sound) || own.some((one) => one.name === value);
