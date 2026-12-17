import { expect, test } from "bun:test";
import { Decimal, makeData, makeVector, type Vector } from "apache-arrow";
import { decimalNumber, decimalString, num, nums, small } from "./arrow";

/** `mantissas` as a Decimal128(38, 10) column, null where null. */
const decimals = (mantissas: (bigint | null)[]): Vector => {
  const words = new Uint32Array(mantissas.length * 4);
  const valid = new Uint8Array(Math.ceil(mantissas.length / 8));
  mantissas.forEach((m, i) => {
    const bits = BigInt.asUintN(128, m ?? 0n);
    for (let w = 0; w < 4; w++) words[i * 4 + w] = Number((bits >> BigInt(32 * w)) & 0xffff_ffffn);
    if (m !== null) valid[i >> 3]! |= 1 << (i & 7);
  });
  const nullCount = mantissas.filter((m) => m === null).length;
  return makeVector(makeData({ type: new Decimal(10, 38, 128), length: mantissas.length, nullCount, data: words, nullBitmap: nullCount ? valid : undefined }));
};
/** `mantissas` read back through apache-arrow's own getter. */
const cells = (...mantissas: bigint[]) => {
  const column = decimals(mantissas);
  return mantissas.map((_, i) => column.get(i) as Uint32Array);
};
/** What a column's cells read one at a time, null as NaN. */
const each = (column: Vector) => Array.from({ length: column.length }, (_, i) => num(column.get(i) as Uint32Array | null));

test("a mantissa inside a safe integer divides once", () => {
  const [price, negative, tiny] = cells(1_875_000_000_000n, -1_234_567_890_123n, 1n);
  expect(num(price)).toBe(187.5);
  expect(num(negative)).toBe(-123.4567890123);
  expect(num(tiny)).toBe(1e-10);
});

/** The division the BigInt path made: the mantissa exact as a bigint, one rounding. */
const divided = (m: bigint) => Number(m) / 1e10;

test("a mantissa inside 53 bits reads without a bigint, equal to the bigint's division", () => {
  const safe = 2n ** 53n - 1n;
  const mantissas = [1n, -1n, 1_875_000_000_000n, safe, -safe, (0x1f_ffffn << 32n) | 0xdead_beefn, -((0x1f_ffffn << 32n) | 1n), 0x1_0000_0000n, -0x1_0000_0000n];
  const read = cells(...mantissas);
  expect(read[5]![1]).toBe(0x1f_ffff);
  mantissas.forEach((m, i) => {
    expect(small(read[i]!)).toBe(divided(m));
    expect(num(read[i]!)).toBe(divided(m));
  });
});

test("a mantissa past 53 bits takes the text path", () => {
  for (const m of [2n ** 53n + 1n, 2n ** 53n, -(2n ** 53n), -(10n ** 30n + 3n), 10n ** 30n + 3n]) {
    const [cell] = cells(m);
    expect(small(cell!)).toBeNull();
    expect(num(cell!)).toBe(Number(decimalString(cell!)));
  }
});

test("10,000 random 53-bit mantissas read as the bigint path does", () => {
  // Seeded (a 32-bit xorshift), so a failing mantissa is the same one every run.
  let state = 0x9e3779b9;
  const word = () => {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return state >>> 0;
  };
  const random53 = () => (BigInt(word() >>> 11) << 32n) | BigInt(word());
  const mantissas = Array.from({ length: 10_000 }, (_, i) => (i % 2 ? -random53() : random53()));
  const read = cells(...mantissas);
  mantissas.forEach((m, i) => expect(small(read[i]!)).toBe(divided(m)));
});

test("a column reads in place as its cells do: nulls NaN, past 53 bits the text, every chunk and a slice at its offset", () => {
  const first = decimals([1_875_000_000_000n, null, -1n, 2n ** 53n + 1n, -(10n ** 30n + 3n)]);
  const second = decimals([null, 5n, 2n ** 53n - 1n]);
  const both = first.concat(second);
  expect(both.data).toHaveLength(2);
  expect(Array.from(nums(both))).toEqual(each(both));
  expect(Array.from(nums(both))).toEqual([187.5, NaN, -1e-10, Number("900719.9254740993"), -1e20, NaN, 5e-10, divided(2n ** 53n - 1n)]);
  const sliced = both.slice(1, 7);
  expect(Array.from(nums(sliced))).toEqual(each(sliced));
});

test("a mantissa past a safe integer parses its exact text", () => {
  // 2^53 + 1 is no f64: the text parse rounds it as `Number` of the decimal would.
  const [big, negative] = cells(2n ** 53n + 1n, -(10n ** 30n + 3n));
  expect(num(big)).toBe(Number("900719.9254740993"));
  expect(num(negative)).toBe(-1e20);
});

test("a decimal's text is exact and trimmed", () => {
  const [price, whole, small, negative] = cells(1_875_000_000_000n, 420_000_000_000n, 5n, -(10n ** 30n + 3n));
  expect(decimalString(price)).toBe("187.5");
  expect(decimalString(whole)).toBe("42");
  expect(decimalString(small)).toBe("0.0000000005");
  expect(decimalString(negative)).toBe("-100000000000000000000.0000000003");
  expect(num(null)).toBeNaN();
});

test("a decimal sent as text is one number, null where absent, empty or not a number", () => {
  expect(decimalNumber("187.5")).toBe(187.5);
  expect(decimalNumber("-0.0000000001")).toBe(-1e-10);
  expect(decimalNumber(42)).toBe(42);
  for (const none of [null, undefined, "", " ", "NaN", "abc", Number.NaN, true, {}]) expect(decimalNumber(none)).toBeNull();
});
