// The call's chimes: sine glides at the kept volume, Antigravity's structure with Taji's pitches.
import { setting } from "@taji/plugin";

export type Chime = "ready" | "end" | "error" | "ring";

/** One glide: `from` to `to` Hz over `ms`, starting `at` ms in. */
type Glide = readonly [from: number, to: number, at: number, ms: number];

const CHIMES: Record<Chime, readonly Glide[]> = {
  ready: [[220, 262, 0, 65], [294, 370, 55, 85]],
  end: [[330, 277, 0, 65], [247, 196, 55, 85]],
  error: [[131, 82, 0, 120], [131, 82, 160, 120]],
  ring: [[262, 294, 0, 120]],
};

/** The envelope's edges, so a chime does not click. */
const ATTACK = 0.005;
const RELEASE = 0.03;
// The peak at volume 100: about −12 dBFS, so a chime sits near the voice's level, not over it.
const PEAK = 0.25;
// An exponential ramp cannot reach 0.
const FLOOR = 0.0001;

let context: AudioContext | null = null;

export function chime(which: Chime): void {
  const volume = (setting<number>("voice.volume", 100) / 100) * PEAK;
  if (volume <= 0) return;
  context ??= new AudioContext();
  if (context.state === "suspended") void context.resume();
  const t0 = context.currentTime;
  // Each glide has its own envelope: one gain across both would cut the first note off mid-sound.
  for (const [from, to, at, ms] of CHIMES[which]) {
    const start = t0 + at / 1_000;
    const stop = start + ms / 1_000;
    const gain = context.createGain();
    gain.gain.setValueAtTime(FLOOR, start);
    gain.gain.exponentialRampToValueAtTime(volume, start + ATTACK);
    gain.gain.setValueAtTime(volume, stop);
    gain.gain.exponentialRampToValueAtTime(FLOOR, stop + RELEASE);
    gain.connect(context.destination);
    const osc = context.createOscillator();
    osc.type = "sine";
    osc.frequency.setValueAtTime(from, start);
    osc.frequency.exponentialRampToValueAtTime(to, stop);
    osc.connect(gain);
    osc.start(start);
    osc.stop(stop + RELEASE);
  }
}
