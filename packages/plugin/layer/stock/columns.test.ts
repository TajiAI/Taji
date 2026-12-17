import { expect, test } from "bun:test";
import { checkShapes, type Columns, type Input } from "../index";
import { columns } from "./columns";

const tokens = { up: 0x00ff00ff, down: 0xff0000ff, ink: 0xffffffff, accent: 0xffd700ff, muted: 0x808080ff };
const T = 1_790_000_000;
const view = { x0: T * 1000, x1: (T + 10) * 1000, y0: 0, y1: 100 };

const input = (style: Input<never>["style"], served: Record<string, number[]>, at: number[]) =>
  ({
    rows: { length: at.length, ts_utc: Float64Array.from(at, (s) => T + s), ...Object.fromEntries(Object.entries(served).map(([k, v]) => [k, Float64Array.from(v)])) },
    units: {},
    view,
    lod: { msPerPx: 1, pricePerPx: 1 },
    style,
    tokens,
    zone: "UTC",
    read: null,
  }) as unknown as Input<never>;
const STACK = { columns: "buy,sell,unknown" };

test("columns: each row a column over its span, the named sizes stacked bottom-up in up, down, then ink, the tallest in view at 1", () => {
  const i = input(STACK, { span_ms: [5000, 5000], buy: [3, 1], sell: [1, Number.NaN], unknown: [4, 0] }, [0, 5]);
  const out = columns.build(i);
  expect(() => checkShapes(out, i.rows as Columns<unknown>)).not.toThrow();
  const r = out.rects!;
  const t = (s: number) => (T + s) * 1000;
  expect([...r.x0]).toEqual([t(0), t(0), t(0), t(5)]);
  expect([...r.x1]).toEqual([t(5), t(5), t(5), t(10)]);
  expect([...r.y0]).toEqual([0, 0.375, 0.5, 0]);
  expect([...r.y1]).toEqual([0.375, 0.5, 1, 0.125]);
  expect([...r.rgba]).toEqual([tokens.up, tokens.down, tokens.ink, tokens.up]);
  expect([...r.row]).toEqual([0, 0, 0, 1]);
});

test("columns: the scale is the tallest stack in view, not one off it", () => {
  const out = columns.build(input(STACK, { span_ms: [1000, 1000], buy: [100, 2], sell: [0, 2], unknown: [0, 0] }, [-5, 1]));
  expect([...out.rects!.y1]).toEqual([25, 0.5, 1]);
});

test("columns: no span_ms or no named columns draws nothing and says why; a named column not served is refused", () => {
  expect(columns.build(input(STACK, { buy: [1], sell: [1], unknown: [1] }, [0]))).toEqual({ note: "needs span_ms" });
  expect(columns.build(input({}, { span_ms: [1000], buy: [1] }, [0]))).toEqual({ note: "names no columns" });
  expect(() => columns.build(input(STACK, { span_ms: [1000], buy: [1], sell: [1] }, [0]))).toThrow("taji.columns column `unknown` is not served");
});
