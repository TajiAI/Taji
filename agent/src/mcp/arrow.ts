// Arrow IPC answers of `/get/<product>` as `{ meta, rows }` (and `fields` where a column carries metadata). Nothing passes through a float: an
// instant is read as integer microseconds and a Decimal128 as a BigInt, so a price is the
// kernel's exact decimal.
import { DataType, tableFromIPC, type Vector } from "apache-arrow";

/** `fields` is each column's own metadata, for the columns that carry any (an indicator output's look, a slot column's `of`); absent when none does. */
export type Decoded = {
  meta: Record<string, unknown>;
  fields?: Record<string, Record<string, unknown>>;
  rows: Record<string, unknown>[];
};

/** Schema metadata the kernel writes as JSON; every other key stays the string it is. */
const JSON_META = ["missing", "source", "expiries", "spot", "feed", "legend", "levels", "fills", "show", "drawings"];

/** Field metadata written as JSON. */
const JSON_FIELD = ["colors"];

/** An instant of `unit` (apache-arrow's `TimeUnit`: 0 s, 1 ms, 2 µs, 3 ns) as RFC 3339 UTC. */
function instant(raw: bigint, unit: number): string {
  const micros = unit === 0 ? raw * 1_000_000n : unit === 1 ? raw * 1000n : unit === 2 ? raw : raw / 1000n;
  const secs = micros >= 0n ? micros / 1_000_000n : -((-micros + 999_999n) / 1_000_000n);
  const frac = String(micros - secs * 1_000_000n).padStart(6, "0").replace(/0+$/, "");
  return new Date(Number(secs) * 1000).toISOString().slice(0, 19) + (frac ? `.${frac}` : "") + "Z";
}

/** The exact decimal of a two's complement 128-bit integer at `scale`, trailing zeros trimmed. */
function decimal(words: Uint32Array, at: number, scale: number): string {
  let value = 0n;
  for (let i = 3; i >= 0; i--) value = (value << 32n) | BigInt(words[at + i] as number);
  value = BigInt.asIntN(128, value);
  const abs = value < 0n ? -value : value;
  const unit = 10n ** BigInt(scale);
  const frac = String(abs % unit).padStart(scale, "0").replace(/0+$/, "");
  return `${value < 0n ? "-" : ""}${abs / unit}${frac ? `.${frac}` : ""}`;
}

function column(vector: Vector): unknown[] {
  const type = vector.type;
  const out: unknown[] = [];
  let row = 0;
  for (const chunk of vector.data) {
    for (let j = 0; j < chunk.length; j++, row++) {
      if (!vector.isValid(row)) {
        out.push(null);
        continue;
      }
      const at = chunk.offset + j;
      if (DataType.isDecimal(type)) out.push(decimal(chunk.values as Uint32Array, at * 4, type.scale));
      else if (DataType.isTimestamp(type)) out.push(instant((chunk.values as BigInt64Array)[at] as bigint, type.unit));
      else if (DataType.isDate(type)) out.push(new Date((chunk.values as Int32Array)[at]! * 86_400_000).toISOString().slice(0, 10));
      else {
        const value = vector.get(row);
        // A 64-bit integer (a styled bars row's `n`) is a count, so a JSON number.
        if (typeof value === "bigint") out.push(Number(value));
        else out.push(DataType.isList(type) ? Array.from(value as Iterable<unknown>) : value);
      }
    }
  }
  return out;
}

export function decodeArrow(bytes: Uint8Array): Decoded {
  const table = tableFromIPC(bytes);
  const meta: Record<string, unknown> = {};
  for (const [key, value] of table.schema.metadata) meta[key] = JSON_META.includes(key) ? JSON.parse(value) : value;
  const fields: Record<string, Record<string, unknown>> = {};
  for (const field of table.schema.fields) {
    if (field.metadata.size === 0) continue;
    fields[field.name] = Object.fromEntries(
      Array.from(field.metadata, ([key, value]) => [key, JSON_FIELD.includes(key) ? JSON.parse(value) : value]),
    );
  }
  const columns = table.schema.fields.map((field, i) => [field.name, column(table.getChildAt(i) as Vector)] as const);
  const rows = Array.from({ length: table.numRows }, (_, i) =>
    Object.fromEntries(columns.map(([name, cells]) => [name, cells[i]])),
  );
  return Object.keys(fields).length ? { meta, fields, rows } : { meta, rows };
}
