import { afterEach, expect, test } from "bun:test";
import { hold } from "@taji/plugin/state/settings";

type Ramp = [kind: "set" | "ramp", value: number, at: number];
const gains: Ramp[][] = [];
const tones: { ramps: Ramp[]; started: number }[] = [];
let created = 0;

const param = (ramps: Ramp[]) => ({
  setValueAtTime: (value: number, at: number) => void ramps.push(["set", value, at]),
  exponentialRampToValueAtTime: (value: number, at: number) => void ramps.push(["ramp", value, at]),
});
class FakeContext {
  state = "running";
  currentTime = 10;
  destination = {};
  constructor() {
    created++;
  }
  createGain() {
    const ramps: Ramp[] = [];
    gains.push(ramps);
    return { gain: param(ramps), connect() {} };
  }
  createOscillator() {
    const tone = { ramps: [] as Ramp[], started: -1 };
    tones.push(tone);
    return { type: "", frequency: param(tone.ramps), connect() {}, start: (at: number) => void (tone.started = at), stop() {} };
  }
}
globalThis.AudioContext = FakeContext as unknown as typeof AudioContext;
const { chime } = await import("./chimes");

afterEach(() => {
  gains.length = tones.length = 0;
  hold("voice.volume", null);
});

const hz = (tone: { ramps: Ramp[] }) => tone.ramps.map(([, value]) => value);
const near = (a: number, b: number) => expect(a).toBeCloseTo(b, 6);

test("ready glides 220 to 262 Hz for 65 ms, then 294 to 370 Hz from 55 ms for 85 ms", () => {
  chime("ready");
  expect(tones.map(hz)).toEqual([[220, 262], [294, 370]]);
  near(tones[0]!.started, 10);
  near(tones[0]!.ramps[1]![2], 10.065);
  near(tones[1]!.started, 10.055);
  near(tones[1]!.ramps[1]![2], 10.14);
});

test("end, error and ring glide at the spec's pitches", () => {
  chime("end");
  chime("error");
  chime("ring");
  expect(tones.map(hz)).toEqual([[330, 277], [247, 196], [131, 82], [131, 82], [262, 294]]);
  near(tones[3]!.started, 10.16);
});

test("the gain peaks at a quarter of the kept volume, rises from and falls to a floor, and one context serves every chime", () => {
  hold("voice.volume", 40);
  chime("ring");
  const [set, up, hold_, down] = gains[0]!;
  expect([set![1] < 0.001, up![1], hold_![1], down![1] < 0.001]).toEqual([true, 0.1, 0.1, true]);
  expect(up![2]).toBeGreaterThan(set![2]);
  expect(down![2]).toBeGreaterThan(hold_![2]);
  expect(created).toBe(1);
});

test("at volume 0 nothing is scheduled", () => {
  hold("voice.volume", 0);
  chime("ready");
  expect(tones).toEqual([]);
});
