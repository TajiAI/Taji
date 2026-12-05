// The sound files (`sounds/render.ts` makes them): each a hashed asset of the bundle, served
// by the kernel beside the page, same origin under its CSP, fetched once and decoded into
// memory, so a cue still plays once the kernel is gone (Taji stopped).
import { ownUrl, type Named, type OwnSound } from "./sounds/names";

// Each `new URL` names its file literally, so the bundler finds and hashes it.
const FILES: Record<Named, string> = {
  "3 Notes Reverb": new URL("./sounds/3-notes-reverb.wav", import.meta.url).href,
  "Alarm Clock": new URL("./sounds/alarm-clock.wav", import.meta.url).href,
  "Beep-beep": new URL("./sounds/beep-beep.wav", import.meta.url).href,
  Calling: new URL("./sounds/calling.wav", import.meta.url).href,
  Chirpy: new URL("./sounds/chirpy.wav", import.meta.url).href,
  Fault: new URL("./sounds/fault.wav", import.meta.url).href,
  "Hand Bell": new URL("./sounds/hand-bell.wav", import.meta.url).href,
  Thin: new URL("./sounds/thin.wav", import.meta.url).href,
  "Taji chime": new URL("./sounds/taji-chime.wav", import.meta.url).href,
};

/** The file a sound plays. */
export const fileOf = (sound: Named): string => FILES[sound];

let context: AudioContext | null = null;
const decoded = new Map<string, Promise<AudioBuffer | null>>();
let tokenOf: (() => string) | null = null;

/** Supplies the wire token for own-sound fetches on the phone's door. */
export function setSoundToken(get: () => string): void {
  tokenOf = get;
}

/** The file at `url`, fetched (at `priority`) and decoded once; null for one that would not load, which is asked again
 *  next time. */
function buffer(audio: AudioContext, url: string, priority: RequestPriority = "auto"): Promise<AudioBuffer | null> {
  let held = decoded.get(url);
  if (!held) {
    const token = tokenOf?.();
    held = fetch(url, { priority, ...(token ? { headers: { "x-taji-token": token } } : {}) })
      .then((answer) => (answer.ok ? answer.arrayBuffer() : Promise.reject(new Error(`${answer.status}`))))
      .then((bytes) => audio.decodeAudioData(bytes))
      .catch(() => null);
    void held.then((one) => one ?? decoded.delete(url));
    decoded.set(url, held);
  }
  return held;
}

/** Where the page has audio, its one context; none in a test. */
const audio = (): AudioContext | null => (typeof AudioContext === "undefined" ? null : (context ??= new AudioContext()));

/** Every sound of Taji's decoded now, while the kernel answers: Taji's window does this at load, behind its own reads. */
export function holdSounds(): void {
  const one = audio();
  if (one) for (const url of Object.values(FILES)) void buffer(one, url, "low");
}

/** The file at `url` at `volume` (0 to 1): an own sound (`ownUrl`), or one of Taji's; nothing where the page has no
 *  audio or may not play yet. Resolves once it has played, or at once when it will not. */
export async function playFile(url: string, volume: number): Promise<void> {
  const one = audio();
  if (!one) return;
  const samples = await buffer(one, url);
  if (!samples) return;
  await one.resume().catch(() => {});
  const source = one.createBufferSource();
  const gain = one.createGain();
  source.buffer = samples;
  gain.gain.value = Math.min(1, Math.max(0, volume));
  source.connect(gain).connect(one.destination);
  const ended = new Promise<void>((done) => source.addEventListener("ended", () => done(), { once: true }));
  source.start();
  await ended;
}

/** `sound` at `volume`: one of Taji's, else the user's own of that name in `own`; nothing for a name that is neither.
 *  Resolves once it has played. */
export function playSound(sound: string, volume: number, own: readonly OwnSound[] = []): Promise<void> {
  const mine = own.find((one) => one.name === sound);
  const url = FILES[sound as Named] ?? (mine && ownUrl(mine.file));
  return url ? playFile(url, volume) : Promise.resolve();
}

/** How long the sound in `bytes` plays, in seconds; null for bytes this page cannot decode. */
export async function lengthOf(bytes: Uint8Array): Promise<number | null> {
  const one = audio();
  if (!one) return null;
  return one.decodeAudioData(bytes.slice().buffer).then(
    (samples) => samples.duration,
    () => null,
  );
}
