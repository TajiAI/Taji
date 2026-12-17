import { expect, test } from "bun:test";
import Ajv from "ajv";
import addFormats from "ajv-formats";
import examples from "../../../engine/crates/taji/tests/fixtures/wire/data-read-examples.json";
import schemas from "../../../engine/crates/taji/tests/fixtures/wire/data-read.schema.json";

const integer = (min: number, max: number) => ({
  type: "number" as const,
  validate: (n: number) => Number.isInteger(n) && n >= min && n <= max,
});
const ajv = addFormats(new Ajv({ strict: false, allErrors: true }))
  // A tick's `ts_event`/`ts_init` are ns, past 2^53: an i64 is any integer in its range.
  .addFormat("int64", integer(-(2 ** 63), 2 ** 63))
  .addFormat("uint", integer(0, Number.MAX_SAFE_INTEGER))
  .addFormat("uint32", integer(0, 0xffff_ffff))
  .addFormat("uint64", integer(0, Number.MAX_SAFE_INTEGER))
  .addFormat("double", { type: "number", validate: Number.isFinite });

test("every read example validates against the schema it names", () => {
  const rows = examples as { example: string; schema: keyof typeof schemas; value: unknown }[];
  expect(rows.length).toBeGreaterThan(0);
  for (const { example, schema, value } of rows) {
    const valid = ajv.compile(schemas[schema]);
    expect({ example, errors: valid(value) ? null : valid.errors }).toEqual({ example, errors: null });
  }
});
