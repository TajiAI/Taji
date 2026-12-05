import { afterEach, expect, test } from "bun:test";
import { ACCENT_KEY, ACCENTS, followLook, look, onLook } from "./look";
import { hold } from "./state/settings";

const globals = globalThis as Record<string, unknown>;
const realDocument = globals.document;

afterEach(() => {
  hold(ACCENT_KEY, null);
  if (realDocument === undefined) delete globals.document;
  else globals.document = realDocument;
});

test("before followLook, look is gold", () => {
  expect(ACCENTS).toEqual(["gold", "sky", "iris", "graphite"]);
  expect(look()).toBe("gold");
});

test("followLook stamps <html data-accent> and follows the accent setting", () => {
  const dataset: Record<string, string> = {};
  globals.document = { documentElement: { dataset } };
  const seen: string[] = [];
  const off = onLook(() => seen.push(`${dataset.accent}:${look()}`));

  try {
    followLook();
    expect(dataset).toEqual({ accent: "gold" });
    expect(seen).toEqual([]);

    // Unrelated setting change neither restamps nor notifies.
    hold("taji.unrelated", true);
    hold("taji.unrelated", null);
    expect(seen).toEqual([]);

    // Valid accents stamp; unknown accent falls back to gold.
    hold(ACCENT_KEY, "sky");
    expect(dataset).toEqual({ accent: "sky" });
    expect(seen).toEqual(["sky:sky"]);

    hold(ACCENT_KEY, "crimson");
    expect(dataset).toEqual({ accent: "gold" });
    expect(seen).toEqual(["sky:sky", "gold:gold"]);
  } finally {
    off();
  }
});
