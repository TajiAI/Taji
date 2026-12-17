import { expect, test } from "bun:test";
import { detailsQuery } from "./NewsPage";

test("no symbol asks no details: the route refuses an empty symbol", () => {
  expect(detailsQuery("")).toBe(null);
  expect(detailsQuery("AAPL")).toBe("symbols=equity%3AAAPL");
});
