// Bars as `/ws/market` encodes them, for the fake kernel and the walk's fake socket; a brick style's rows as the kernel's styled schema.
import { Bool, Field, Float64, makeData, makeVector, RecordBatch, Schema, Struct, Table, TimestampMicrosecond, Uint32, Uint64, Uint8, Utf8, tableToIPC, vectorFromArray } from "apache-arrow";
import type { BarFrame } from "../state/bars";
import type { Row } from "@taji/kit/chart/row";
import { decimals } from "./data";

/** One batch of bars as `/ws/market` encodes it: `get/bars`' columns, then `closed`. */
export function barRows(frames: BarFrame[]): Uint8Array {
  const price = (of: (frame: BarFrame) => number) => makeVector(decimals(frames.map(of)));
  const utc = () => makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: frames.length, data: BigInt64Array.from(frames.map((frame) => BigInt(frame.t) * 1_000_000n)) }));
  return tableToIPC(
    new Table({
      symbol: vectorFromArray(frames.map((frame) => frame.symbol), new Utf8()),
      provider: vectorFromArray(frames.map(() => null), new Utf8()),
      start_dt: utc(),
      knowable: utc(),
      open: price((frame) => frame.o),
      high: price((frame) => frame.h),
      low: price((frame) => frame.l),
      close: price((frame) => frame.c),
      volume: price((frame) => frame.v),
      vwap: makeVector(decimals(frames.map(() => null))),
      closed: vectorFromArray(frames.map((frame) => frame.closed), new Bool()),
    }),
    "stream",
  );
}

/** A brick style's rows as `get/bars?style=` and a styled `/ws/market` stream encode them: `n`, `start_dt`, the bar, `closed`, `up`, `back`. */
export function brickRows(symbol: string, bricks: (Row & { n: number; up: boolean; back?: number })[]): Uint8Array {
  const price = (of: (one: (typeof bricks)[number]) => number | null) => makeVector(decimals(bricks.map(of)));
  return tableToIPC(
    new Table({
      symbol: vectorFromArray(bricks.map(() => symbol), new Utf8()),
      n: vectorFromArray(bricks.map((one) => BigInt(one.n)), new Uint64()),
      start_dt: makeVector(makeData({ type: new TimestampMicrosecond("UTC"), length: bricks.length, data: BigInt64Array.from(bricks.map((one) => BigInt(one.t) * 1_000_000n)) })),
      open: price((one) => one.o),
      high: price((one) => one.h),
      low: price((one) => one.l),
      close: price((one) => one.c),
      volume: price((one) => one.v),
      closed: vectorFromArray(bricks.map((one) => one.closed !== false), new Bool()),
      up: vectorFromArray(bricks.map((one) => one.up), new Bool()),
      back: price((one) => one.back ?? null),
    }),
    "stream",
  );
}

/**
 * One binding's slice as `/ws/market`'s `indicators` stream encodes it: `start_dt`, then a nullable Float64 per output (its `kind`,
 * `title`, `color`, `width`, `line`, `price_line`, and where set `colors`, a char's `char` and `at`, a marker's `shape` and `at`, `offset`, `computed` and `visible: "false"` in the field's metadata), then a
 * nullable UInt8 per slot column (`<output>:color` or `fill:<k>`, its `of` in the metadata), a UInt32 RGBA one where `rgba`; the binding's look in the schema's.
 */
export function indicatorRows(
  look: Record<string, string>,
  outputs: { name: string; kind: string; title?: string; color?: string; colors?: string[]; width?: number; line?: string; priceLine?: boolean; offset?: number; visible?: boolean; char?: string; shape?: string; at?: string; computed?: boolean }[],
  times: number[],
  columns: (number | null)[][],
  slots: { of: string; v: (number | null)[]; rgba?: boolean }[] = [],
): Uint8Array {
  const slotName = (of: string) => (of.startsWith("fill:") ? of : `${of}:color`);
  const fields = [
    new Field("start_dt", new TimestampMicrosecond("UTC"), false),
    ...outputs.map(({ name, kind, title = name, color = "", colors, width = 1, line = "solid", priceLine = false, offset = 0, visible = true, char, shape, at, computed }) => {
      const meta: [string, string][] = [["kind", kind], ["title", title], ["color", color], ["width", String(width)], ["line", line], ["price_line", String(priceLine)]];
      if (colors) meta.push(["colors", JSON.stringify(colors)]);
      if (char) meta.push(["char", char], ["at", at ?? "value"]);
      if (shape) meta.push(["shape", shape], ["at", at ?? "below"]);
      if (computed) meta.push(["computed", "true"]);
      if (offset) meta.push(["offset", String(offset)]);
      if (!visible) meta.push(["visible", "false"]);
      return new Field(name, new Float64(), true, new Map(meta));
    }),
    ...slots.map(({ of, rgba }) => new Field(slotName(of), rgba ? new Uint32() : new Uint8(), true, new Map([["of", of]]))),
  ];
  const children = [
    makeData({ type: new TimestampMicrosecond("UTC"), length: times.length, data: BigInt64Array.from(times.map((t) => BigInt(t) * 1_000_000n)) }),
    ...columns.map((column) => vectorFromArray(column, new Float64()).data[0]!),
    ...slots.map(({ v, rgba }) => vectorFromArray(v, rgba ? new Uint32() : new Uint8()).data[0]!),
  ];
  const data = makeData({ type: new Struct(fields), length: times.length, children, nullCount: 0 });
  return tableToIPC(new Table(new RecordBatch(new Schema(fields, new Map(Object.entries(look))), data)), "stream");
}
