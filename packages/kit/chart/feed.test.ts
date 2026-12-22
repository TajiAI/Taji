import { expect, test } from "bun:test";
import { setProviders } from "../link/forms";
import { feedLines } from "./feed";

setProviders([
  { id: "samplefeed", name: "Samplefeed" },
  { id: "yahoo", name: "Yahoo Finance" },
]);

test("an interval no linked source serves, of a symbol one does, says which intervals it has, never to link a source", () => {
  const reason = "samplefeed: serves 1m and 5m and 30m and 1h and 4h; taji: is not in the table; yahoo: data is off: turn it on in Connections";
  expect(feedLines(reason, "not_served", "SPY")).toEqual(["No linked source serves this interval for SPY.", "Samplefeed serves 1m, 5m, 30m, 1h and 4h."]);
});
