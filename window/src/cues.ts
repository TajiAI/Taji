// Sound cues, decided here for Taji's window, open or closed to the tray, and played by `main.ts` through the
// window's page or through a page that never shows while the window is closed. What happened is the kernel's `events`
// node: each `changed events` frame reads the rows after the last one read, and a row whose `kind` is a cue plays (a
// plugin's only as a notice), whoever its `source` names, by the kernel's `ui/settings`. Nothing sounds for what stood before the first read (the
// baseline). The window alone hears its connections, which it debounces so a blip never sounds: a connection lost
// calls and back chirps, the feed off `data/liveness` (lapsed at once, dialing past `DIAL_MS`, back after `STEADY_MS`
// live), the broker off an account's `refresh_failed` standing `BROKER_MS`, and Taji itself stopping (`main.ts`'s
// probe); and an exit Taji held that failed, off `trading/exits`. A `parked` row sounds nothing: `main.ts` tells it to the OS. The user's own sounds (`ui/sounds`) play by their
// file.
//
// Limits: an alert's chime plays from the open page alone (`plugins/chart/ui/toasts.tsx`), and a streamed venue
// reconciles every 60 s, so one failed read calls broker lost.
import { burst, cueOf, exitFailed, heldExecution, heldSounds, SOUNDS_KEY, soundOf, TRADING_KEY, whoOf, type Cue, type Who } from "../../packages/kit/shell/cues";
import type { OwnSound } from "../../packages/kit/trade/sounds/names";

type Read = (path: string) => Promise<{ status: number; body: unknown }>;
/** A cue's sound at `volume`; `file` names an own one, under `<state dir>/sounds/`. */
export type Play = (sound: string, volume: number, file?: string) => void;
/** Runs `then` in `ms`: `setTimeout`, a test's own clock. */
export type Later = (ms: number, then: () => void) => void;

/** A re-dial this long is a feed lost; one back this long is restored; a venue read failing this long is the broker lost. */
export const DIAL_MS = 10_000;
export const STEADY_MS = 3_000;
export const BROKER_MS = 10_000;

const ACCOUNT = /^trading\/([^/]+)\/account$/;

/** `events`, or the rows after `?after=`: the newest `seq`, and the rows oldest first, as much of each as is read here. */
type Events = { seq: number; rows: { kind: string; title: string; source: unknown; notice?: boolean }[] };
/** `trading/<acct>/account`: the venue's reads failing since `at`. */
type AccountNode = { refresh_failed?: { at: string; why: string } | null };

export type Cues = {
  /** Reads the baseline once: the newest `events` row, each account's venue failure, the feed. Frames before it ends wait on it. */
  start(): Promise<void>;
  /** One `/ws/live` frame. */
  frame(event: "changed" | "failed", frame: { path?: string; err?: string }): void;
  /** The page's own act refused, which frames nothing here: a rejected cue, the user's. */
  refused(): Promise<void>;
  /** `ui/settings` or `ui/sounds` changed: read again at the next cue. */
  forget(): void;
  /** The kernel stopped unasked: Taji's own connection lost. */
  stopped(): Promise<void>;
};

export function cues(read: Read, play: Play, parked: (title: string) => void, now: () => number = Date.now, later: Later = (ms, then) => void setTimeout(then, ms)): Cues {
  /** The newest `events` row read, null until a read answers: that read's rows predate the window and stay silent. `reading` chains the reads after it one at a time in frame order, so none replays a row. */
  let seq: number | null = null;
  let reading: Promise<void> | null = null;
  /** Whether the feed's loss sounded; each account's venue failure (its `refresh_failed.at`) and whether it sounded. */
  let feedLost = false;
  const brokers = new Map<string, { at: string | null; lost: boolean }>();
  const gate = burst();
  let based: Promise<void> | null = null;
  /** `ui/settings` and `ui/sounds`, read at the first cue after either changed. */
  let settings: Promise<{ map: Record<string, unknown>; own: OwnSound[] }> | null = null;

  const body = async (path: string): Promise<unknown> => {
    const answer = await read(path);
    return answer.status === 200 ? answer.body : null;
  };
  const list = <T>(value: unknown): T[] => (Array.isArray(value) ? (value as T[]) : []);
  const hear = async (cue: Cue, by: Who | null) => {
    settings ??= Promise.all([body("ui/settings"), body("ui/sounds").catch(() => null)]).then(
      ([map, own]) => ({ map: (map ?? {}) as Record<string, unknown>, own: list<OwnSound>(own) }),
      () => ((settings = null), { map: {}, own: [] }),
    );
    const { map, own } = await settings;
    const sound = soundOf(cue, by, heldSounds(map[SOUNDS_KEY], own), heldExecution(map[TRADING_KEY], own));
    if (sound && gate(cue, now())) play(sound.sound, sound.volume, own.find((one) => one.name === sound.sound)?.file);
  };
  const first = async () => {
    seq = ((await body("events")) as Events | null)?.seq ?? null;
    const link = (await body("link")) as { accounts?: { id: string }[] } | null;
    for (const { id } of link?.accounts ?? []) {
      const at = ((await body(`trading/${id}/account`)) as AccountNode | null)?.refresh_failed?.at ?? null;
      brokers.set(id, { at, lost: at !== null });
    }
    feedLost = ((await body("data/liveness")) as { state?: string } | null)?.state === "lapsed";
  };
  /** The rows after the cursor, each a cue by its `kind`. */
  const caught = async () => {
    const page = (await body(seq === null ? "events" : `events?after=${seq}`)) as Events | null;
    if (!page) return;
    const rows = seq === null ? [] : page.rows;
    seq = page.seq;
    for (const row of rows) {
      if (row.kind === "parked") parked(row.title);
      const cue = cueOf(row);
      if (cue) await hear(cue, whoOf(row.source));
    }
  };
  /** An account's broker lost and back. */
  const trading = async (path: string, id: string) => {
    const book = (await body(path)) as AccountNode | null;
    if (!book) return;
    const broker = brokers.get(id) ?? { at: null, lost: false };
    brokers.set(id, broker);
    const at = book.refresh_failed?.at ?? null;
    if (at === null) {
      broker.at = null;
      if (broker.lost) {
        broker.lost = false;
        await hear("broker_restored", null);
      }
    } else if (at !== broker.at) {
      broker.at = at;
      later(BROKER_MS, () =>
        after(async () => {
          const still = ((await body(path)) as AccountNode | null)?.refresh_failed?.at;
          if (still !== at || broker.lost) return;
          broker.lost = true;
          await hear("broker_lost", null);
        }),
      );
    }
  };
  /** The feed's worst state: lapsed is lost at once, a re-dial once it outlasts `DIAL_MS`; back once live `STEADY_MS`. */
  const feed = async (settled = false): Promise<void> => {
    const state = ((await body("data/liveness")) as { state?: string } | null)?.state;
    if (state === "lapsed" || (state === "dialing" && settled)) {
      if (feedLost) return;
      feedLost = true;
      return hear("feed_lost", null);
    }
    if (state === "dialing") {
      if (!feedLost) later(DIAL_MS, () => after(() => feed(true)));
      return;
    }
    // No upstream open: nothing is lost any more, and nothing came back.
    if (state === "none") feedLost = false;
    if (state !== "live" || !feedLost) return;
    if (!settled) return later(STEADY_MS, () => after(() => feed(true)));
    feedLost = false;
    await hear("feed_restored", null);
  };
  const after = (work: () => Promise<void>) => void (based ?? Promise.resolve()).then(work).catch(() => {});

  return {
    start: () => (based ??= first().catch(() => {})),
    forget: () => void (settings = null),
    refused: () => hear("rejected", "you"),
    stopped: () => hear("taji_stopped", null),
    frame(event, { path, err }) {
      if (!path) return;
      if (path === "events") {
        if (event === "changed") reading = (reading ?? based ?? Promise.resolve()).then(caught).catch(() => {});
        return;
      }
      // The kernel frames `data/hub` beside it; one read answers both.
      if (path === "data/liveness") {
        if (event === "changed") after(() => feed());
        return;
      }
      const book = ACCOUNT.exec(path)?.[1];
      if (book && event === "changed") return after(() => trading(path, book));
      if (path === "trading/exits" && event === "failed" && exitFailed(err)) after(() => hear("exit_failed", "exit"));
    },
  };
}
