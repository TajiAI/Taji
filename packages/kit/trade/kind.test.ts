import { expect, test } from "bun:test";
import Ajv from "ajv";
import addFormats from "ajv-formats";
import doors from "../../../engine/crates/taji/tests/fixtures/wire/order-kinds.schema.json";
import type { KernelInstrument } from "../chart/instrument";
import { orderKind } from "./kind";

const ajv = addFormats(new Ajv({ strict: false, allErrors: true })).addFormat("uint32", {
  type: "number",
  validate: (n: number) => Number.isInteger(n) && n >= 0 && n <= 0xffff_ffff,
});

const INSTRUMENTS: [string, KernelInstrument][] = [
  ["equity", { Equity: { symbol: "AAPL" } }],
  ["crypto", { Crypto: { pair: "BTC/USD" } }],
  ["future", { Future: { root: "MNQ", year: 2026, month: 12 } }],
  ["option", { Option: { root: "AAPL", expiry: "2026-10-16", strike: "190", right: "Call" } }],
];

test("every class's limit and stop is a kind its door's schema takes", () => {
  for (const [cls, instrument] of INSTRUMENTS) {
    const door = (doors as { class: string; schema: object }[]).find((row) => row.class === cls);
    expect(door).toBeDefined();
    const valid = ajv.compile(door?.schema ?? {});
    for (const entry of [{ Limit: "1.00" }, { Stop: "1.00" }]) {
      const kind = orderKind({ instrument, side: "Buy", qty: "1", entry, tif: cls === "crypto" ? "Gtc" : "Day" });
      expect({ kind, errors: valid(kind) ? null : valid.errors }).toEqual({ kind, errors: null });
    }
  }
});
