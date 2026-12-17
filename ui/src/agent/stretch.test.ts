import { expect, test } from "bun:test";
import { Player, type Report, Resample, Stretch } from "./stretch";

const HZ = 24_000;

function sine(hz: number, seconds: number): Float32Array {
  const out = new Float32Array(Math.round(HZ * seconds));
  for (let i = 0; i < out.length; i++) out[i] = 0.5 * Math.sin((2 * Math.PI * hz * i) / HZ);
  return out;
}

/** Everything `input` stretches to, cut after its last sounding sample, and the source samples consumed. */
function run(input: Float32Array, speed: number): { out: Float32Array; consumed: number } {
  const stretch = new Stretch(HZ);
  stretch.speed = speed;
  stretch.push(input);
  const block = new Float32Array(128);
  const out = new Float32Array(Math.ceil((input.length / speed) * 1.5) + 128);
  let consumed = 0;
  for (let at = 0; at + block.length <= out.length; at += block.length) {
    consumed += stretch.pull(block);
    out.set(block, at);
  }
  let end = out.length;
  while (end > 0 && out[end - 1] === 0) end--;
  return { out: out.subarray(0, end), consumed };
}

function frequency(samples: Float32Array): number {
  // The middle half, away from the first frame and the flushed tail.
  const from = Math.floor(samples.length / 4);
  const to = Math.floor((samples.length * 3) / 4);
  let crossings = 0;
  for (let i = from + 1; i < to; i++) if (samples[i - 1]! < 0 !== samples[i]! < 0) crossings++;
  return crossings / 2 / ((to - from) / HZ);
}

test("the output is the input over the speed", () => {
  for (const speed of [0.75, 1.25, 1.5, 1.75, 2]) {
    const input = sine(200, 5);
    const { out, consumed } = run(input, speed);
    expect(consumed).toBe(input.length);
    expect(Math.abs(out.length / (input.length / speed) - 1)).toBeLessThan(0.02);
  }
});

test("a 200 Hz sine keeps its pitch", () => {
  for (const speed of [0.75, 2]) {
    const { out } = run(sine(200, 5), speed);
    expect(Math.abs(frequency(out) / 200 - 1)).toBeLessThan(0.02);
  }
});

test("speed 1 copies through bit for bit", () => {
  const input = new Float32Array(HZ);
  // A fixed linear-congruential walk: arbitrary samples, the same ones every run.
  let seed = 1;
  for (let i = 0; i < input.length; i++) input[i] = ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32) * 2 - 1;
  const { out, consumed } = run(input, 1);
  expect(consumed).toBe(input.length);
  expect(out).toEqual(input);
});

test("clear drops what was pushed", () => {
  const stretch = new Stretch(HZ);
  stretch.push(sine(200, 1));
  stretch.clear();
  const block = new Float32Array(128);
  expect(stretch.pull(block)).toBe(0);
  expect(block.every((sample) => sample === 0)).toBe(true);
});

/** `samples` as the kernel's `audio` frames carry them: PCM s16le. */
function s16le(samples: Float32Array): Uint8Array {
  const view = new DataView(new ArrayBuffer(samples.length * 2));
  for (let i = 0; i < samples.length; i++) view.setInt16(i * 2, Math.round(samples[i]! * 0x7fff), true);
  return new Uint8Array(view.buffer);
}

test("the resampler maps 24 kHz to the context's rate", () => {
  for (const rate of [48_000, 44_100]) {
    const resample = new Resample(HZ, rate);
    const frame = new Float32Array(1);
    // The frames rendered before the next would need a source sample past one second's.
    let consumed = 0;
    let frames = 0;
    for (;;) {
      const need = resample.need(1);
      if (consumed + need > HZ) break;
      consumed += need;
      resample.run(new Float32Array(need).fill(0.5), frame);
      frames++;
    }
    expect(Math.abs(frames - rate)).toBeLessThanOrEqual(1);
  }
});

test("clear ramps to silence over 20 ms and reports what was played", () => {
  const rate = 48_000;
  const reports: Report[] = [];
  const player = new Player(HZ, rate, (report) => reports.push(report));
  player.audio("u1", s16le(new Float32Array(HZ).fill(0.5)));
  const block = new Float32Array(128);
  for (let i = 0; i < 20; i++) player.render(block);
  expect(reports.some((report) => "id" in report && report.id === "u1" && report.ms > 0)).toBe(true);
  reports.length = 0;
  player.clear();
  const out: number[] = [];
  let cleared: { id: string | null; ms: number } | undefined;
  while (!cleared) {
    player.render(block);
    out.push(...block);
    for (const report of reports) if ("cleared" in report) cleared = report.cleared;
  }
  const ramp = rate * 0.02;
  for (let i = 0; i < ramp; i++) expect(out[i]!).toBeCloseTo(0.5 * (1 - i / ramp), 4);
  expect(out.slice(ramp).every((sample) => sample === 0)).toBe(true);
  expect(cleared.id).toBe("u1");
  // At speed 1 each output frame plays half a source sample.
  const ms = ((20 * 128 + out.length) / 2 / HZ) * 1000;
  expect(Math.abs(cleared.ms - ms)).toBeLessThanOrEqual(1);
  reports.length = 0;
  for (let i = 0; i < 20; i++) {
    player.render(block);
    expect(block.every((sample) => sample === 0)).toBe(true);
  }
  expect(reports).toEqual([]);
});

test("a chunk after a gap continues its utterance's played count", () => {
  const reports: Report[] = [];
  const player = new Player(HZ, 48_000, (report) => reports.push(report));
  const block = new Float32Array(128);
  player.audio("u1", s16le(new Float32Array(HZ / 10).fill(0.5)));
  for (let i = 0; i < 200; i++) player.render(block);
  const before = reports.filter((report) => "id" in report).at(-1);
  expect(before).toMatchObject({ id: "u1" });
  player.audio("u1", s16le(new Float32Array(HZ / 10).fill(0.5)));
  reports.length = 0;
  for (let i = 0; i < 20; i++) player.render(block);
  const after = reports.filter((report) => "id" in report).at(0);
  expect(after && "ms" in after && before && "ms" in before && after.ms > before.ms).toBe(true);
});
