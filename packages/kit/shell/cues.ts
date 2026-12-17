// Sound cues: which outcome plays which sound, heard whoever acted, on by default. Filled is
// Trading settings' Execution sound row (`@taji/plugin`'s `trade/settings.ts`); every other cue,
// the master switch and the who filter are `taji.sounds` in the kernel's settings,
// which the agent sets too (`ui/settings/set`). Pure, so a test holds it and the
// window's process, which decides every cue in Taji's window, imports it
// (`window/src/cues.ts`). Chart Settings' Sounds tab sets them (`chart/ChartSettings.tsx`).
import { known, type OwnSound } from "../trade/sounds/names";

/** Trading settings' key in the kernel's settings. */
export const TRADING_KEY = "taji.trading";

/** Trading settings' Execution sound row: Filled's cue. */
export type Execution = { sound: boolean; sound_volume: number; sound_name: string };
/** On, at half volume, rising (an account's changes are heard by default). */
export const EXECUTION: Execution = { sound: true, sound_volume: 50, sound_name: "3 Notes Reverb" };

/** Every cue this window plays; `filled` is Execution sound's. */
export const CUES = ["filled", "partial", "cancelled", "rejected", "placed", "modified", "exit_fired", "exit_failed", "plugin", "trading_halted", "feed_lost", "feed_restored", "broker_lost", "broker_restored", "taji_stopped"] as const;
export type Cue = (typeof CUES)[number];

/** The cue an `events` row plays by its `kind`, or null for one that is none (`parked`, `relink`, a plugin's row that is
 *  no notice, so a plugin rings only as its `notices` consent and 30 s limit allow); a `refused` act sounds as `rejected`. */
export const cueOf = ({ kind, notice }: { kind: string; notice?: boolean }): Cue | null => {
  if (kind === "plugin" && notice !== true) return null;
  const cue = kind === "refused" ? "rejected" : kind;
  return (CUES as readonly string[]).includes(cue) ? (cue as Cue) : null;
};

/** Who acted, off the order's `intent.source`; null (the reconciler's discovery, a source unread, a halt) always plays. */
export type Who = "you" | "agent" | "seat" | "exit";
export const WHO: Who[] = ["you", "agent", "seat", "exit"];

/** The cues' key in the kernel's settings; Trading settings' is the kit's `TRADING_KEY`. */
export const SOUNDS_KEY = "taji.sounds";

/** A cue's sound is one of Taji's, or one of the user's own by name (`ui/sounds`). */
export type CueSetting = { on: boolean; sound: string };
export type SoundsSettings = { on: boolean; volume: number; who: Record<Who, boolean>; cues: Record<Exclude<Cue, "filled">, CueSetting> };

/** A fill rises, a refusal is low and harsh, a partial is short so a run of them stays quiet, a halt rings, a connection lost calls and back chirps. */
export const SOUNDED: SoundsSettings = {
  on: true,
  volume: 50,
  who: { you: true, agent: true, seat: true, exit: true },
  cues: {
    partial: { on: true, sound: "Thin" },
    cancelled: { on: true, sound: "Beep-beep" },
    rejected: { on: true, sound: "Fault" },
    placed: { on: false, sound: "Hand Bell" },
    modified: { on: false, sound: "Hand Bell" },
    exit_fired: { on: true, sound: "3 Notes Reverb" },
    exit_failed: { on: true, sound: "Fault" },
    plugin: { on: true, sound: "Alarm Clock" },
    trading_halted: { on: true, sound: "Alarm Clock" },
    feed_lost: { on: true, sound: "Calling" },
    feed_restored: { on: true, sound: "Chirpy" },
    broker_lost: { on: true, sound: "Calling" },
    broker_restored: { on: true, sound: "Chirpy" },
    taji_stopped: { on: true, sound: "Calling" },
  },
};

/** Cues that are never folded into a burst: something needs the user. */
const URGENT: ReadonlySet<Cue> = new Set(["rejected", "exit_failed", "plugin", "trading_halted", "feed_lost", "broker_lost", "taji_stopped"]);
/** One kind within this many ms of its last plays once. */
export const BURST_MS = 1000;
/** An urgent cue again this soon is one event heard twice (a page's refusal, then the kernel's `refused` or `rejected` row in `events`). */
export const ECHO_MS = 250;

/** `saved` over the defaults, field by field: a field of another type, or a sound that is none of Taji's or `own`, is the default's. */
export function heldSounds(saved: unknown, own: readonly OwnSound[] = []): SoundsSettings {
  const of = (value: unknown) => (typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : {});
  const top = of(saved);
  const who = of(top.who);
  const cues = of(top.cues);
  return {
    on: typeof top.on === "boolean" ? top.on : SOUNDED.on,
    volume: typeof top.volume === "number" ? Math.min(100, Math.max(0, top.volume)) : SOUNDED.volume,
    who: Object.fromEntries(WHO.map((one) => [one, typeof who[one] === "boolean" ? who[one] : SOUNDED.who[one]])) as Record<Who, boolean>,
    cues: Object.fromEntries(
      Object.entries(SOUNDED.cues).map(([cue, fallback]) => {
        const saved = of(cues[cue]);
        return [cue, { on: typeof saved.on === "boolean" ? saved.on : fallback.on, sound: known(saved.sound, own) ? saved.sound : fallback.sound }];
      }),
    ) as SoundsSettings["cues"],
  };
}

/** `taji.trading`'s Execution sound fields over their defaults, as `@taji/plugin`'s `trade/settings.ts` `held` reads them. */
export function heldExecution(saved: unknown, own: readonly OwnSound[] = []): Execution {
  const top = typeof saved === "object" && saved !== null && !Array.isArray(saved) ? (saved as Record<string, unknown>) : {};
  return {
    sound: typeof top.sound === "boolean" ? top.sound : EXECUTION.sound,
    sound_volume: typeof top.sound_volume === "number" ? top.sound_volume : EXECUTION.sound_volume,
    sound_name: known(top.sound_name, own) ? top.sound_name : EXECUTION.sound_name,
  };
}

/** Who an order's `intent.source` names. */
export function whoOf(source: unknown): Who | null {
  if (source === "Human") return "you";
  if (source === "EodFlatten" || source === "EmergencyFlatten") return "exit";
  if (source && typeof source === "object") {
    if ("Exit" in source) return "exit";
    if ("Agent" in source) return "agent";
    if ("Seat" in source) return "seat";
  }
  return null;
}

/** The sound `cue` plays and at what volume (0 to 1), or null: off, the master off, or who acted filtered out. */
export function soundOf(cue: Cue, who: Who | null, sounds: SoundsSettings, trading: Execution): { sound: string; volume: number } | null {
  if (!sounds.on || (who !== null && !sounds.who[who])) return null;
  if (cue === "filled") return trading.sound ? { sound: trading.sound_name, volume: trading.sound_volume / 100 } : null;
  const one = sounds.cues[cue];
  return one.on ? { sound: one.sound, volume: sounds.volume / 100 } : null;
}

/** The burst gate: whether `cue` plays at `now` (ms), each kind once within `BURST_MS` of its last, the urgent but for an echo. */
export function burst(): (cue: Cue, now: number) => boolean {
  const last = new Map<Cue, number>();
  return (cue, now) => {
    const was = last.get(cue);
    if (was !== undefined && now - was < (URGENT.has(cue) ? ECHO_MS : BURST_MS)) return false;
    last.set(cue, now);
    return true;
  };
}

/** Taji's window's door for cues (`window/src/preload.ts`): each one its process decides, played here; absent in a browser. */
export type CueBridge = { on: (play: (cue: { sound: string; volume: number; file?: string }) => void) => () => void; refused: () => Promise<void> };
export const cueBridge = (): CueBridge | undefined =>
  typeof window === "undefined" ? undefined : (window as unknown as { taji?: { cue?: CueBridge } }).taji?.cue;

/** An exit's `failed trading/exits` frame worth a cue: one that did not fire, expired, went unconfirmed or was released; a feed lapse that reopens itself is not. */
export const exitFailed = (err: string | null | undefined): boolean => typeof err === "string" && err.length > 0 && !/lapsed.*reopening/.test(err);
