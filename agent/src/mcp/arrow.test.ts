import { expect, test } from "bun:test";
import {
  Field,
  Float64,
  RecordBatch,
  Schema,
  Table,
  TimestampSecond,
  Uint8,
  tableFromArrays,
  tableToIPC,
  vectorFromArray,
} from "apache-arrow";
import { decodeArrow } from "./arrow";

test("a 64-bit integer is a JSON number", () => {
  const { rows } = decodeArrow(tableToIPC(tableFromArrays({ n: new BigUint64Array([0n, 49999n]) }), "stream"));
  expect(JSON.stringify(rows)).toBe('[{"n":0},{"n":49999}]');
});

const field = (name: string, type: Float64 | Uint8 | TimestampSecond, metadata: [string, string][] = []) =>
  new Field(name, type, true, new Map(metadata));

/** An indicator stream as the kernel writes it: `start_dt`, output columns, slot columns, look metadata. */
// The timestamp builder takes milliseconds.
function indicators(fields: Field[], columns: unknown[][], metadata: [string, string][]): Uint8Array {
  const table = new Table(Object.fromEntries(fields.map((f, i) => [f.name, vectorFromArray(columns[i] as number[], f.type)])));
  const schema = new Schema(fields, new Map(metadata));
  return tableToIPC(new Table(schema, table.batches.map((batch) => new RecordBatch(schema, batch.data))), "stream");
}

test("an indicator's field metadata, slot column and look metadata decode to the contract", () => {
  const drawings = '{"lines":[{"x1":60,"y1":1.5,"x2":120,"y2":2,"color":"#2962ff","width":1,"style":"solid"}],"tables":[]}';
  const fills = '[{"between":{"plots":["a","b"]},"title":"Cloud Fill","colors":["#00ff00","#ff0000"],"alpha":0.1}]';
  const show = '{"values":true,"inputs":true,"scale_labels":true,"lines":true,"boxes":true,"labels":true,"tables":true,"interval":true}';
  const bytes = indicators(
    [
      field("start_dt", new TimestampSecond()),
      field("hist", new Float64(), [
        ["kind", "columns"],
        ["title", "Histogram"],
        ["color", "#26a69a"],
        ["colors", '["#26a69a","#b2dfdb","#ffcdd2","#ff5252"]'],
        ["width", "1"],
      ]),
      field("sig", new Float64(), [["kind", "line"], ["width", "2"], ["visible", "false"]]),
      field("hist:color", new Uint8(), [["of", "hist"]]),
      field("fill:0", new Uint8(), [["of", "fill:0"]]),
    ],
    [
      [60_000, 120_000, 180_000],
      [0.5, null, -1],
      [1, 2, 3],
      [0, null, 3],
      [1, 0, null],
    ],
    [
      ["name", "MACD"],
      ["legend", '[{"text":"12","key":"fast"},{"text":"26"}]'],
      ["levels", '[{"value":0,"color":"#787b86"}]'],
      ["fills", fills],
      ["show", show],
      ["drawings", drawings],
    ],
  );
  const { meta, fields = {}, rows } = decodeArrow(bytes);
  expect(meta.name).toBe("MACD");
  expect(meta.legend).toEqual([{ text: "12", key: "fast" }, { text: "26" }]);
  expect(meta.levels).toEqual([{ value: 0, color: "#787b86" }]);
  expect((meta.fills as { colors: string[] }[])[0]?.colors).toEqual(["#00ff00", "#ff0000"]);
  expect((meta.show as { interval: boolean }).interval).toBe(true);
  expect((meta.drawings as { lines: unknown[] }).lines).toHaveLength(1);
  expect(fields.hist).toEqual({
    kind: "columns",
    title: "Histogram",
    color: "#26a69a",
    colors: ["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"],
    width: "1",
  });
  expect(fields.sig).toEqual({ kind: "line", width: "2", visible: "false" });
  expect(fields["hist:color"]).toEqual({ of: "hist" });
  expect(fields["fill:0"]).toEqual({ of: "fill:0" });
  expect(fields.start_dt).toBeUndefined();
  expect(rows.map((r) => r["hist:color"])).toEqual([0, null, 3]);
  expect(rows.map((r) => r["fill:0"])).toEqual([1, 0, null]);
  expect(rows[0]).toMatchObject({ start_dt: "1970-01-01T00:01:00Z", hist: 0.5, sig: 1 });
});

test("a zero-output binding is rows of start_dt, no fields, and drawings when it drew", () => {
  const drawn = decodeArrow(indicators([field("start_dt", new TimestampSecond())], [[60_000, 120_000]], [["drawings", '{"lines":[],"tables":[]}']]));
  expect(drawn.rows).toEqual([{ start_dt: "1970-01-01T00:01:00Z" }, { start_dt: "1970-01-01T00:02:00Z" }]);
  expect("fields" in drawn).toBe(false);
  expect(drawn.meta.drawings).toEqual({ lines: [], tables: [] });
  const bare = decodeArrow(indicators([field("start_dt", new TimestampSecond())], [[60_000]], []));
  expect("drawings" in bare.meta).toBe(false);
});
