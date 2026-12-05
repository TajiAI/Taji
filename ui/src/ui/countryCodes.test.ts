import { expect, test } from "bun:test";
import { readdirSync } from "node:fs";
import { REGIONS as HOTLISTS } from "../../../plugins/watchlist/ui/hotlists";
import { CODE_OF, codeOf } from "@taji/kit/ui/countryCodes";

const ART = new Set(readdirSync(new URL("./flags", import.meta.resolve("@taji/kit/ui/countryCodes"))).filter((file) => file.endsWith(".svg")).map((file) => file.slice(0, -4).toUpperCase()));
const names = HOTLISTS.flatMap(([, countries]) => countries.map(([name]) => name));

test("every Hotlists country has its own flag, none another's", () => {
  expect(names.filter((name) => !ART.has(codeOf(name)))).toEqual([]);
  expect(new Set(names.map(codeOf)).size).toBe(names.length);
  expect(Object.keys(CODE_OF).sort()).toEqual([...names].sort());
});

// ICU's English names for each code, where the Hotlists word differs; Bun 1.4.4's ICU names CN "China mainland" and HK "Hong Kong", Node 26's "China" and "Hong Kong SAR China".
const ICU_NAMES: Record<string, string[]> = {
  USA: ["United States"],
  "Czech Republic": ["Czechia"],
  Turkey: ["Türkiye"],
  UAE: ["United Arab Emirates"],
  China: ["China", "China mainland"],
  "Hong Kong": ["Hong Kong SAR China", "Hong Kong"],
};

test("each Hotlists country's code is that country's: ICU names the code as the country", () => {
  const region = new Intl.DisplayNames(["en"], { type: "region" });
  expect(names.filter((name) => !(ICU_NAMES[name] ?? [name]).includes(region.of(codeOf(name)) ?? ""))).toEqual([]);
});

test("every flag shipped is used, and a code with none falls to the disc", () => {
  expect([...ART].sort()).toEqual([...new Set(names.map(codeOf))].sort());
  expect(ART.has(codeOf("XX"))).toBe(false);
});
