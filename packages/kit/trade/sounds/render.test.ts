import { expect, test } from "bun:test";
import { fileOf, NAMED, render } from "./render";

test("every sound file is its notes' render (`bun packages/kit/trade/sounds/render.ts` rewrites them)", async () => {
  for (const name of NAMED) {
    const written = new Uint8Array(await Bun.file(new URL(`./${fileOf(name)}`, import.meta.url)).arrayBuffer());
    const made = render(name);
    expect(written.length).toBe(made.length);
    // A sample may round one step apart on another engine's Math.sin: the header exact, each sample within one.
    expect(written.subarray(0, 44)).toEqual(made.subarray(0, 44));
    const was = new Int16Array(written.buffer, 44);
    const now = new Int16Array(made.buffer, 44);
    expect(was.every((v, n) => Math.abs(v - now[n]!) <= 1)).toBe(true);
  }
});

test("a file is 16-bit mono PCM at 44.1 kHz, as long as its last note", () => {
  const thin = render("Thin");
  const head = new DataView(thin.buffer);
  expect([head.getUint16(20, true), head.getUint16(22, true), head.getUint32(24, true), head.getUint16(34, true)]).toEqual([1, 1, 44_100, 16]);
  expect(head.getUint32(40, true) / 2 / 44_100).toBeCloseTo(0.2, 2);
});
