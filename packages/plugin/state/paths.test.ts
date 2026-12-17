import { expect, test } from "bun:test";
import { covers } from "./paths";

const desk = "01a0c125-6139-7732-97cd-13fe98a23aa6";

test("a frame covers itself, its children and its ancestors", () => {
  expect(covers(`desk/${desk}/chart/1/objects`, `desk/${desk}/chart/1/objects`)).toBe(true);
  expect(covers(`desk/${desk}/chart/1/objects`, `desk/${desk}/chart/1/objects/abc`)).toBe(true);
  // An ancestor read holds the frame's node inside it.
  expect(covers("trading/acct/account/money", "trading/acct/account")).toBe(true);
  expect(covers(`desk/${desk}/layout`, `desk/${desk}/chart/1/view`)).toBe(false);
});

test("a chart frame that names a pane never touches another pane's reads", () => {
  expect(covers(`desk/${desk}/chart/2/objects`, `desk/${desk}/chart/1/objects`)).toBe(false);
  expect(covers(`desk/${desk}/chart/2/objects`, `desk/${desk}/chart/2/objects?from=1`)).toBe(true);
});

test("a seat's product frame rereads that product's reads, whatever their words, and no other product's", () => {
  expect(covers("get/watchrank.score", "get/watchrank.score?symbols=AMD%2CNVDA")).toBe(true);
  expect(covers("get/watchrank.score", "get/watchrank.scores?symbols=AMD")).toBe(false);
  expect(covers("get/watchrank.score", "get/news?symbols=AMD")).toBe(false);
});

test("an indicator frame rereads the pane's bindings, not another pane's", () => {
  expect(covers(`desk/${desk}/chart/1/indicators/abc`, `desk/${desk}/chart/1/indicators`)).toBe(true);
  expect(covers(`desk/${desk}/chart/1/indicators/abc`, `desk/${desk}/chart/2/indicators`)).toBe(false);
});

test("the kernel's figures move with the pane's view and a drawing's object", () => {
  const chart = `desk/${desk}/chart/1`;
  expect(covers(`${chart}/view`, `${chart}/profile?from=1&to=2`)).toBe(true);
  expect(covers(`${chart}/view`, `${chart}/drawings/values`)).toBe(true);
  expect(covers(`${chart}/objects/abc`, `${chart}/drawings/values`)).toBe(true);
  expect(covers(`${chart}/objects`, `${chart}/drawings/values`)).toBe(true);
  expect(covers(`${chart}/objects/abc`, `${chart}/profile`)).toBe(false);
  expect(covers(`desk/${desk}/chart/2/objects/abc`, `${chart}/drawings/values`)).toBe(false);
});

test("a draft frame also means the ticket moved", () => {
  expect(covers("trading/acct/draft", "trading/acct/ticket")).toBe(true);
  expect(covers("trading/acct/draft", "trading/other/ticket")).toBe(false);
  expect(covers("trading/acct/orders", "trading/acct/ticket")).toBe(false);
});

test("a fills frame rereads the account's trades and analytics, which the kernel computes from them", () => {
  expect(covers("trading/acct/fills", "trading/acct/trades")).toBe(true);
  expect(covers("trading/acct/fills", "trading/acct/analytics")).toBe(true);
  expect(covers("trading/acct/fills", "trading/other/trades")).toBe(false);
  expect(covers("trading/acct/orders", "trading/acct/analytics")).toBe(false);
});

test("an order's frame rereads the working set", () => {
  expect(covers("trading/acct/orders/abc", "trading/acct/orders?working=1")).toBe(true);
  expect(covers("trading/acct/orders/abc", "trading/other/orders?working=1")).toBe(false);
});

test("the active desk moving is a new list of desks", () => {
  expect(covers("ui/active", "desks")).toBe(true);
  expect(covers("ui/active", "link")).toBe(false);
  expect(covers("link", "link")).toBe(true);
  expect(covers("link", `desk/${desk}/layout`)).toBe(false);
});

test("a link frame means reach and freshness moved; a cache set frames the cache", () => {
  expect(covers("link", "data/coverage/equity")).toBe(true);
  expect(covers("link/venue/link", "data/freshness")).toBe(true);
  expect(covers("link/data/link", "data/freshness/option")).toBe(true);
  expect(covers("linked", "data/coverage/equity")).toBe(false);
  expect(covers("link", "data/cache")).toBe(false);
  expect(covers("data/cache/set", "data/cache")).toBe(true);
  expect(covers("data/cache", "data/cache?x=1")).toBe(true);
});

test("a link frame also means coverage moved", () => {
  expect(covers("link", "data/coverage")).toBe(true);
  expect(covers("link/venues/tradestation", "data/coverage")).toBe(true);
  expect(covers("desks", "data/coverage")).toBe(false);
  expect(covers("link", "desks")).toBe(false);
});

test("the window's own presence and settings frames reread only themselves, never the ui node", () => {
  for (const leaf of ["ui/settings", "ui/cursor", "ui/point", "ui/takeaway"]) {
    expect(covers(leaf, "ui")).toBe(false);
    expect(covers(leaf, leaf)).toBe(true);
    expect(covers(leaf, `${leaf}/x`)).toBe(true);
  }
  expect(covers("ui/settings/set", "ui/settings")).toBe(true);
  expect(covers("ui/settings/set", "ui")).toBe(false);
  // The ui node is {display_tz, stage}: those still move it, and a ui frame still rereads every leaf.
  expect(covers("ui/display_tz", "ui")).toBe(true);
  expect(covers("ui/stage", "ui")).toBe(true);
  expect(covers("ui", "ui/settings")).toBe(true);
  expect(covers("ui/active", "desks")).toBe(true);
});

test("the book across accounts moves on its own frame alone; its lists on what each is built from, never on the book's", () => {
  // The kernel frames `trading/book` after each frame on what the book reads; the window re-reads it once, on that.
  expect(covers("trading/book", "trading/book?stage=live")).toBe(true);
  for (const frame of ["trading/acct/account", "trading/acct/orders", "trading/acct/fills", "trading/exits", "link"]) {
    expect([frame, covers(frame, "trading/book?stage=live")]).toEqual([frame, false]);
  }
  // A held mark's `account` frames the book every second: no list under it is re-read for that.
  for (const list of ["trades", "orders", "fills"]) {
    expect([list, covers("trading/book", `trading/book/${list}?stage=live`)]).toEqual([list, false]);
    expect([list, covers("trading/acct/account", `trading/book/${list}?stage=live`)]).toEqual([list, false]);
    expect([list, covers("link", `trading/book/${list}?stage=live`)]).toEqual([list, true]);
    expect([list, covers("link/accounts", `trading/book/${list}?stage=live`)]).toEqual([list, true]);
  }
  for (const frame of ["trading/acct/orders", "trading/acct/orders/abc", "trading/exits"]) {
    expect([frame, covers(frame, "trading/book/orders?stage=live&item=equity:AMD")]).toEqual([frame, true]);
    expect([frame, covers(frame, "trading/book/trades?stage=live")]).toEqual([frame, false]);
  }
  for (const list of ["trades", "fills"]) expect([list, covers("trading/acct/fills", `trading/book/${list}?stage=live&item=equity:AMD`)]).toEqual([list, true]);
  expect(covers("trading/acct/fills", "trading/book/orders?stage=live")).toBe(false);
  expect(covers("trading/acct/draft", "trading/book/orders?stage=live")).toBe(false);
  // `trading/book` names no account called `book`: no trades or analytics of one hang off it.
  expect(covers("trading/book/fills", "trading/book/analytics")).toBe(false);
});
