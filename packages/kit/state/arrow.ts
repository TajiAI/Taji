// The kernel's exact decimals as the page reads them: an Arrow cell, or a JSON figure sent as text. A Decimal128(38, 10) cell
// is apache-arrow 21.2's four little-endian u32 words of a two's-complement
// mantissa (`src/visitor/get.ts:262`, stride 128 / 32 per `src/type.ts:864`).

import type { Vector } from "apache-arrow";

const SCALE = 10;

function mantissa(cell: Uint32Array): bigint {
  let m = 0n;
  for (let i = cell.length - 1; i >= 0; i--) m = (m << 32n) | BigInt(cell[i]);
  return cell[cell.length - 1] & 0x8000_0000 ? m - (1n << BigInt(32 * cell.length)) : m;
}

/** A price whose mantissa is a safe integer, off its low two words with no bigint (the cell at `at` in a column's
 *  words): the upper two are its sign; null past it. */
export function small(words: Uint32Array, at = 0): number | null {
  const low = words[at]!, mid = words[at + 1]!, upper = words[at + 2]!, top = words[at + 3]!;
  // Both operands exact (`10 ** 10 === 1e10`), so the one division rounds once.
  if (upper === 0 && top === 0 && mid < 0x20_0000) return (mid * 2 ** 32 + low) / 1e10;
  if (upper !== 0xffff_ffff || top !== 0xffff_ffff || mid < 0xffe0_0000) return null;
  const m = (mid - 2 ** 32) * 2 ** 32 + low;
  return m >= -Number.MAX_SAFE_INTEGER ? m / 1e10 : null;
}

/** A price as the chart's number, correctly rounded: the one place a price leaves exactness. Null is NaN. */
export function num(cell: Uint32Array | null): number {
  if (cell === null) return NaN;
  return small(cell) ?? Number(decimalString(cell));
}

/** A Decimal128(38, 10) column's every cell as `num` reads it, null NaN, off each chunk's words in place: apache-arrow's
 *  `get` wraps a cell per row, the most of a bars frame's decode. */
export function nums(column: Vector): Float64Array {
  const out = new Float64Array(column.length);
  let row = 0;
  for (const data of column.data) {
    // A slice's values start at its offset; its validity bits do not.
    const words = data.values as Uint32Array;
    for (let i = 0; i < data.length; i++, row++) {
      const at = i * 4;
      out[row] = data.nullCount !== 0 && !data.getValid(i) ? NaN : (small(words, at) ?? Number(decimalString(words.subarray(at, at + 4))));
    }
  }
  return out;
}

/** A price's exact text, trailing zeros trimmed. */
export function decimalString(cell: Uint32Array): string {
  const m = mantissa(cell);
  const digits = (m < 0n ? -m : m).toString().padStart(SCALE + 1, "0");
  const fraction = digits.slice(-SCALE).replace(/0+$/, "");
  return `${m < 0n ? "-" : ""}${digits.slice(0, -SCALE)}${fraction ? `.${fraction}` : ""}`;
}

/** A decimal the kernel sends as text (a JSON figure, a metadata value) as a number: null where absent, empty or not a
 *  number (any other JSON value too), never 0. The one place a decimal string becomes a number; a figure shown exact stays its text. */
export function decimalNumber(text: unknown): number | null {
  if (typeof text !== "number" && (typeof text !== "string" || text.trim() === "")) return null;
  const n = Number(text);
  return Number.isFinite(n) ? n : null;
}
