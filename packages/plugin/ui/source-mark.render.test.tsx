import { setProviders } from "@taji/kit/link/forms";
import { textOf } from "@taji/kit/test/text";
import { afterAll, beforeAll, expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import SourceMark, { TAJI, type SourceMarkProps } from "./SourceMark";

beforeAll(() => setProviders([{ id: "one", name: "One Data" }, { id: "two", name: "Two Data" }]));
afterAll(() => setProviders([]));

const words = (props: Partial<SourceMarkProps>) => textOf(renderToStaticMarkup(<SourceMark eid="x" product="chains" by={[]} {...props} />));

test("each provider is named once, in the order it served, and Taji's own figures say Taji", () => {
  expect(words({ by: ["one"] })).toBe("One Data");
  expect(words({ by: ["two", null, "one", "two"] })).toBe("Two Data and One Data");
  expect(words({ by: ["one", TAJI] })).toBe("One Data and Taji");
});

test("late data says how late, on its provider's name", () => {
  expect(words({ by: ["one"], delay: { provider: "one", delay_s: 900 } })).toBe("One DataD· Delayed 15m");
  expect(words({ delay: { provider: "two", delay_s: null } })).toBe("Two DataD· Delayed");
});

test("nothing served draws nothing", () => {
  expect(words({ by: [null, undefined] })).toBe("");
});
