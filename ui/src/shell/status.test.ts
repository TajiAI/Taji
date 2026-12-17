import { expect, test } from "bun:test";
import { status, type Feed } from "./status";

const at = (feed: Feed, more: Partial<Parameters<typeof status>[0]> = {}) => status({ venue: "alpaca", state: "bound", feed, open: true, ...more });

test("the Connections dot follows each feed state", () => {
  expect(at("live").dot).toBe("live");
  expect(at("dialing").dot).toBe("reconnecting");
  expect(at("lapsed").dot).toBe("reconnecting");
  expect(at("none").dot).toBe("closed");
});

test("a live feed on an unbound venue is not live; a connecting one is reconnecting", () => {
  expect(at("live", { state: "unbound" }).dot).toBe("closed");
  expect(at("live", { state: "locked" }).dot).toBe("closed");
  expect(at("live", { state: "connecting" }).dot).toBe("reconnecting");
});

test("the page's own link overrides the feed", () => {
  expect(at("live", { open: false }).dot).toBe("reconnecting");
});

test("the tooltip's three lines: venue, feed, page", () => {
  expect(at("dialing").lines).toEqual(["Alpaca · linked", "Feed connecting", "Taji connected"]);
  expect(at("none", { state: "unbound", open: false }).lines).toEqual(["Alpaca · not linked", "No live feed", "Taji reconnecting"]);
  expect(at("none", { venue: "sim" }).lines).toEqual(["Paper account", "No live feed", "Taji connected"]);
  expect(at("live", { venue: "sim", state: "locked" }).lines).toEqual(["Paper account · vault locked", "Live feed", "Taji connected"]);
  expect(at("none", { state: "connecting" }).lines[0]).toBe("Alpaca · connecting");
  expect(at("none", { state: "locked" }).lines[0]).toBe("Alpaca · vault locked");
  expect(at("none", { state: "failed" }).lines[0]).toBe("Alpaca · failed");
});
