// The sound files, rendered: Taji's own notes and the alert chime. Each is a run of struck notes: start (s),
// pitch (Hz), length (s), wave; each note rises to its level in 10 ms and decays
// exponentially over its length.
// `bun packages/kit/trade/sounds/render.ts` writes them beside this file; render.test.ts
// fails while a written file is not this table's.
import { CHIME, type Named } from "./names";

type Wave = "sine" | "square" | "sawtooth" | "triangle";
type Note = [at: number, hz: number, long: number, wave: Wave];

const NOTES: Record<Named, { level: number; notes: Note[] }> = {
  "3 Notes Reverb": { level: 0.3, notes: [[0, 659.3, 0.9, "sine"], [0.16, 784, 0.9, "sine"], [0.32, 1046.5, 1.2, "sine"]] },
  "Alarm Clock": { level: 0.3, notes: [0, 0.12, 0.24, 0.36].map((at): Note => [at, 1760, 0.08, "square"]) },
  "Beep-beep": { level: 0.3, notes: [[0, 1000, 0.12, "sine"], [0.2, 1000, 0.12, "sine"]] },
  Calling: { level: 0.3, notes: [[0, 880, 0.18, "triangle"], [0.22, 1174.7, 0.18, "triangle"], [0.44, 880, 0.18, "triangle"]] },
  Chirpy: { level: 0.3, notes: [[0, 2093, 0.06, "sine"], [0.08, 2637, 0.06, "sine"], [0.16, 3136, 0.08, "sine"]] },
  Fault: { level: 0.3, notes: [[0, 220, 0.25, "sawtooth"], [0.28, 196, 0.35, "sawtooth"]] },
  "Hand Bell": { level: 0.3, notes: [[0, 1318.5, 1.4, "sine"], [0, 2637, 0.6, "sine"]] },
  Thin: { level: 0.3, notes: [[0, 3520, 0.15, "sine"]] },
  // Two sine notes a fifth apart, each struck and decaying.
  [CHIME]: { level: 0.35, notes: [[0, 880, 0.7, "sine"], [0.14, 1318.5, 0.7, "sine"]] },
};

export const NAMED = Object.keys(NOTES) as Named[];

/** A name's file beside this one: `3 Notes Reverb` is `3-notes-reverb.wav`. */
export const fileOf = (name: Named) => `${name.toLowerCase().replace(/[^a-z0-9]+/g, "-")}.wav`;

const RATE = 44_100;
const FLOOR = 0.0001;

const wave = (kind: Wave, phase: number) => {
  const p = phase - Math.floor(phase);
  if (kind === "sine") return Math.sin(2 * Math.PI * p);
  if (kind === "square") return p < 0.5 ? 1 : -1;
  if (kind === "sawtooth") return 2 * p - 1;
  return 1 - 4 * Math.abs(p - 0.5);
};

/** Web Audio's `exponentialRampToValueAtTime`: from `a` to `b` over `span` seconds, at `t` into it. */
const ramp = (a: number, b: number, t: number, span: number) => a * (b / a) ** Math.min(1, Math.max(0, t / span));

/** `name` as 16-bit mono PCM at 44.1 kHz, its RIFF header first. */
export function render(name: Named): Uint8Array<ArrayBuffer> {
  const { level, notes } = NOTES[name];
  const end = Math.max(...notes.map(([at, , long]) => at + long)) + 0.05;
  const samples = new Int16Array(Math.ceil(end * RATE));
  for (let n = 0; n < samples.length; n++) {
    const t = n / RATE;
    let sum = 0;
    for (const [at, hz, long, kind] of notes) {
      const into = t - at;
      if (into < 0 || into > long + 0.05) continue;
      const gain = into < 0.01 ? ramp(FLOOR, level, into, 0.01) : ramp(level, FLOOR, into - 0.01, long - 0.01);
      sum += gain * wave(kind, hz * into);
    }
    samples[n] = Math.round(Math.max(-1, Math.min(1, sum)) * 32_767);
  }
  const bytes = new Uint8Array(44 + samples.byteLength);
  const head = new DataView(bytes.buffer);
  const text = (at: number, word: string) => [...word].forEach((c, i) => head.setUint8(at + i, c.charCodeAt(0)));
  text(0, "RIFF");
  head.setUint32(4, 36 + samples.byteLength, true);
  text(8, "WAVE");
  text(12, "fmt ");
  head.setUint32(16, 16, true);
  head.setUint16(20, 1, true); // PCM
  head.setUint16(22, 1, true); // mono
  head.setUint32(24, RATE, true);
  head.setUint32(28, RATE * 2, true);
  head.setUint16(32, 2, true);
  head.setUint16(34, 16, true);
  text(36, "data");
  head.setUint32(40, samples.byteLength, true);
  bytes.set(new Uint8Array(samples.buffer), 44);
  return bytes;
}

if (import.meta.main) {
  for (const name of NAMED) await Bun.write(new URL(`./${fileOf(name)}`, import.meta.url), render(name));
}
