import { expect, test } from "bun:test";
import { named, setProviders } from "./forms";

test("a provider is its row's name, else its slug; Taji's own figures are Taji's with no row, as in a written pane's frame", () => {
  setProviders([{ id: "one", name: "One Data" }]);
  expect(["one", "two", "taji", "store"].map(named)).toEqual(["One Data", "two", "Taji", "Store"]);
  setProviders([]);
});
