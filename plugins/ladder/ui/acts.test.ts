import type { Post } from "@taji/plugin/window";
import { expect, test } from "bun:test";
import type { Order } from "@taji/kit/book/trades";
import { orderAt } from "@taji/kit/book/rows";
import { opensTicket } from "@taji/plugin/test";
import { askedOver, confirmOf, domActs, GONE, postEach, UNREAD, UNSENT, type Asked, type Hands, type Fields, type Heard } from "./acts";

const ord = (key: string, over: Partial<Order> = {}) =>
  ({ key, symbol: "AAPL", side: "Buy", type: "Limit", qty: "10", resting: "10", limit: "100", stop: null, take: null, loss: null, status: "working", word: "Working", at: null, venueHeld: false, cancelable: true, ...over }) as Order;

/**
 * Fake hands over a fake kernel: each call logged; `refuse` names the replaced keys whose stage, or place, is refused,
 * and with `off` refuses every one-click cancel and exit as One-click trading off. A place answers the id `new`; `later`
 * are the row's frames after it, and `resting` the orders that work at the asked price.
 */
function hands(oneClick: boolean, refuse: { stage?: string[]; place?: string[]; off?: boolean } = {}, later: Heard[] = [], resting: string[] = []) {
  const log: string[] = [];
  /** Whether each cancel and exit went as a one-click act. */
  const flags: boolean[] = [];
  const instant = (ask?: () => void) => {
    flags.push(ask !== undefined);
    if (ask && refuse.off) ask();
    return null;
  };
  const said: (string | null)[] = [];
  const marked: boolean[] = [];
  const asks: { asked: Asked; go: () => Promise<void> }[] = [];
  const sent: Fields[] = [];
  /** The kernel's orders now, by key, over the one acted on; null when it is no longer working. */
  const now = new Map<string, Partial<Order> | null>();
  /** The kernel's orders cannot be read. */
  const down = { on: false };
  const h: Hands = {
    symbol: "AAPL",
    oneClick,
    trade: async (fields: Fields, place, staged) => {
      const key = `AAPL|${fields.replaces ?? ""}`;
      sent.push(fields);
      marked.push(!opensTicket(key));
      if (refuse.stage?.includes(fields.replaces ?? "")) return { refused: "Not bound", id: null };
      staged();
      log.push(`${place ? "place" : "stage"} ${fields.replaces ?? fields.side}`);
      if (refuse.place?.includes(fields.replaces ?? "")) return { refused: "Insufficient buying power", id: null };
      return { refused: null, id: place ? "new" : null };
    },
    listen: () => {
      const frames = [...later];
      return { next: async () => frames.shift() ?? null, end: () => frames.splice(0) };
    },
    rests: async (id) => resting.includes(id),
    follow: () => log.push("follow"),
    working: async (orders) => (down.on ? null : orders.flatMap((o) => (now.get(o.key) === null ? [] : [{ ...o, ...now.get(o.key) }]))),
    cancel: async (orders, ask) => (log.push(`cancel ${orders.map((o) => o.key).join(",")}`), instant(ask)),
    exit: async (which, ask) => (log.push(which), instant(ask)),
    ask: (asked, go) => (asks.push({ asked, go }), log.push(`ask ${Object.keys(asked)[0]}`)),
    say: (line) => say(line),
  };
  const say = (line: string | null) => said.push(line);
  return { h, log, flags, said, marked, asks, sent, now, down };
}

test("the DOM's row becomes the book's once its draft is staged, even when the place is refused", async () => {
  const { h, log, said } = hands(true, { place: [""] });
  await domActs(h).send({ side: "buy", price: "100.00", order_type: "limit", qty: "1" });
  expect(log).toEqual(["follow", "place buy"]);
  expect(said).toEqual(["Insufficient buying power"]);
});

test("a stage the kernel never answers says nothing sent and rejects nowhere", async () => {
  const { h, said, marked } = hands(true);
  h.trade = async () => {
    throw new TypeError("fetch failed");
  };
  await domActs(h).send({ side: "buy", price: "100.00", order_type: "limit", qty: "1" });
  expect(said).toEqual([UNSENT]);
  expect(marked).toEqual([]);
});

test("One-click off: a cancel, Flatten and Reverse ask; on, they go at once", async () => {
  const off = hands(false);
  const acts = domActs(off.h);
  await acts.cancel([ord("a"), ord("b")]);
  await acts.exit("close");
  await acts.exit("reverse");
  expect(off.log).toEqual(["ask cancel", "ask exit", "ask exit"]);
  const on = hands(true);
  await domActs(on.h).cancel([ord("a"), ord("b")]);
  await domActs(on.h).exit("reverse");
  expect(on.log).toEqual(["cancel a,b", "reverse"]);
  expect(on.flags).toEqual([true, true]);
  // The confirm, once given, cancels them all.
  await off.asks[0]!.go();
  expect(off.log.at(-1)).toBe("cancel a,b");
  expect(off.flags).toEqual([false]);
});

test("a one-click cancel, Flatten or Reverse the kernel refuses as One-click off asks as off does; the confirm goes unflagged", async () => {
  const { h, log, flags, asks, said } = hands(true, { off: true });
  const acts = domActs(h);
  await acts.cancel([ord("a")]);
  await acts.exit("close");
  await acts.exit("reverse");
  expect(log).toEqual(["cancel a", "ask cancel", "close", "ask exit", "reverse", "ask exit"]);
  expect(asks.map((one) => one.asked)).toEqual([{ cancel: [ord("a")] }, { exit: "close" }, { exit: "reverse" }]);
  expect(said).toEqual([null, null, null]);
  await asks[2]!.go();
  expect(log.at(-1)).toBe("reverse");
  expect(flags).toEqual([true, true, true, false]);
});

test("a chip's drop moves its one order: the ticket opens on its modify with One-click off, placed on; a stop limit stays", async () => {
  const off = hands(false);
  await domActs(off.h).reprice(ord("a"), "101.00");
  await domActs(off.h).reprice(ord("c", { type: "Stop limit" }), "101.00");
  expect(off.log).toEqual(["follow", "stage a"]);
  expect(off.asks).toEqual([]);
  const on = hands(true);
  await domActs(on.h).reprice(ord("a"), "101.00");
  expect(on.log).toEqual(["follow", "place a"]);
});

test("a draft the DOM places is marked while its act runs, and never after: placed, refused, or already staged", async () => {
  const placed = hands(true);
  await domActs(placed.h).send({ side: "sell", price: "99.00", order_type: "limit", qty: "1" });
  expect(placed.marked).toEqual([true]);
  expect(opensTicket("AAPL|")).toBe(true);
  const refused = hands(true, { stage: [""] });
  await domActs(refused.h).send({ side: "sell", price: "99.00", order_type: "limit", qty: "1" });
  expect(refused.said).toEqual(["Not bound"]);
  expect(opensTicket("AAPL|")).toBe(true);
  // The same key twice: Frame sees no new key, and the mark still ends with each act.
  const again = hands(true);
  await domActs(again.h).send({ side: "sell", price: "99.00", order_type: "limit", qty: "1" });
  await domActs(again.h).send({ side: "sell", price: "99.00", order_type: "limit", qty: "1" });
  expect(opensTicket("AAPL|")).toBe(true);
  // One it only stages, One-click off, is never marked: the ticket opens on it.
  const staged = hands(false);
  await domActs(staged.h).send({ side: "sell", price: "99.00", order_type: "limit", qty: "1" });
  expect(staged.marked).toEqual([false]);
});

test("a drop moves its order as the kernel holds it at the drop: what still rests, else nothing and says so", async () => {
  const { h, log, said, sent, now } = hands(true);
  now.set("a", { resting: "6" });
  await domActs(h).reprice(ord("a"), "101.00");
  expect(sent.map((f) => f.qty)).toEqual(["6"]);
  now.set("a", null);
  await domActs(h).reprice(ord("a"), "102.00");
  expect(log).toEqual(["follow", "place a"]);
  expect(said.at(-1)).toBe(GONE);
});

test("a cancel confirmed cancels only the orders still working at Confirm, and says so when none are", async () => {
  const { h, log, said, asks, now } = hands(false);
  await domActs(h).cancel([ord("a"), ord("b"), ord("c")]);
  now.set("b", null);
  await asks[0]!.go();
  expect(log.at(-1)).toBe("cancel a,c");
  now.set("a", null).set("c", null);
  await asks[0]!.go();
  expect(log.at(-1)).toBe("cancel a,c");
  expect(said.at(-1)).toBe(GONE);
});

test("with the orders unread at a drop or a Confirm, nothing is sent and the DOM says so", async () => {
  const { h, log, said, asks, down } = hands(false);
  down.on = true;
  await domActs(h).reprice(ord("a"), "101.00");
  await domActs(h).cancel([ord("a")]);
  await asks[0]!.go();
  expect(log).toEqual(["ask cancel"]);
  expect(said).toEqual([UNREAD, UNREAD]);
});

const failed = (tail: string, err: string): Heard => ({ event: "failed", tail, err });
const changed = (tail: string): Heard => ({ event: "changed", tail, err: "" });

test("the venue's refusal of this act's order after the 202 is said in the DOM's line: the new order's, the moved one's, the draft's", async () => {
  for (const tail of ["orders/new", "orders/a", "draft"]) {
    const refused = hands(true, {}, [failed(tail, "Insufficient buying power")]);
    await domActs(refused.h).reprice(ord("a"), "101.00");
    expect(refused.said).toEqual([null, "Insufficient buying power"]);
  }
  const placed = hands(true);
  await domActs(placed.h).send({ side: "buy", price: "100.00", order_type: "limit", qty: "1" });
  expect(placed.said).toEqual([null]);
});

test("another order's refusal in the window leaves the DOM's line empty, and the listen ends once this act's order works", async () => {
  const foreign = hands(true, {}, [failed("orders/other", "Not shortable"), changed("orders/new"), failed("orders/new", "late")], ["new"]);
  await domActs(foreign.h).send({ side: "buy", price: "100.00", order_type: "limit", qty: "1" });
  expect(foreign.said).toEqual([null]);
});

test("a confirm acts on the symbol and row it was asked on, and closes when they or the position move", async () => {
  const first = hands(false);
  await domActs(first.h).exit("close");
  // The panel moved to MSFT before the confirm: the act is still AAPL's hands'.
  const later = hands(false);
  later.h.symbol = "MSFT";
  domActs(later.h);
  await first.asks[0]!.go();
  expect(first.log).toEqual(["ask exit", "close"]);
  expect(later.log).toEqual([]);
  const pos = { net: "5", basis: "100" };
  const at = askedOver("AAPL", "taji_sim", pos);
  expect([askedOver("MSFT", "taji_sim", pos), askedOver("AAPL", "alpaca_paper_999000008", pos), askedOver("AAPL", "taji_sim", { net: "3", basis: "100" }), askedOver("AAPL", "taji_sim", null)].includes(at)).toBe(false);
  expect(askedOver("AAPL", "taji_sim", { ...pos })).toBe(at);
});

test("the DOM's confirms carry the confirm wording alone: one order its symbol and order, several a count", () => {
  const position = { symbol: "AAPL", net: "-5", basis: "100.5" };
  const of = (asked: Asked) => confirmOf(asked, position);
  expect(of({ exit: "close" })).toEqual({ title: "Close position", keep: "Cancel", act: "Close position", tone: "danger", lines: ["AAPL · Short 5 @ 100.50"] });
  expect(of({ exit: "reverse" })?.lines).toEqual(["AAPL · Short 5 @ 100.50"]);
  const working = [ord("a", { resting: "4" }), ord("b", { venueHeld: true })];
  expect(confirmOf({ exit: "close" }, position, working)?.lines.slice(1)).toEqual(["Cancels 1 working order:", "Buy Limit 4 @ 100.00"]);
  const one = { title: "Cancel order", keep: "Keep order", act: "Cancel order", tone: "danger" as const };
  expect(of({ cancel: [ord("a", { resting: "4" })] })).toEqual({ ...one, lines: ["AAPL", "Buy Limit 4 @ 100.00"] });
  expect(of({ cancel: [ord("a", { side: "Sell" })] })?.lines).toEqual(["AAPL", "Sell Limit 10 @ 100.00"]);
  expect(of({ cancel: [ord("a"), ord("b", { side: "Sell" })] })).toEqual({ ...one, lines: ["Are you sure you want to cancel 2 AAPL orders?"] });
  expect(confirmOf({ exit: "close" }, null)).toBe(null);
});

test("a stop limit's cancel confirm names its stop price beside its limit", () => {
  const o = ord("a", { type: "Stop limit", limit: "100", stop: "99" });
  expect(confirmOf({ cancel: [o] }, null)?.lines).toEqual(["AAPL", "Buy Stop limit 10 @ 100.00 (stop 99.00)"]);
  expect(orderAt(ord("a", { type: "Stop", limit: null, stop: "99" }))).toBe("99.00");
  expect(orderAt(ord("a", { type: "Market", limit: null, stop: null }))).toBe("—");
});

/** A fake `send`: each post's `(path, body)` it hears logged, answered as `answers` names the path, else 200. */
function fakeVerb(answers: Record<string, { status: number; body: unknown }> = {}) {
  const heard: [string, unknown][] = [];
  const send = async ({ path, body }: Post) => {
    heard.push([path, body]);
    return answers[path] ?? { status: 200, body: {} };
  };
  return { heard, send };
}

const POSTS = [
  { path: "trading/acct/orders/a/cancel", body: {} },
  { path: "trading/acct/orders/b/cancel", body: {} },
  { path: "trading/acct/orders/c/cancel", body: {} },
];
const OFF = { status: 409, body: { error: "one_click_off", reason: "One-click trading is off" } };

test("a one-click act flags every post it makes", async () => {
  const { heard, send } = fakeVerb();
  let asked = 0;
  expect(await postEach(send, POSTS, () => asked++)).toBeNull();
  expect(heard).toEqual(POSTS.map((post) => [post.path, { one_click: true }]));
  expect(asked).toBe(0);
});

test("a one-click act the kernel refuses as off posts nothing further and asks", async () => {
  const { heard, send } = fakeVerb({ "trading/acct/orders/b/cancel": OFF });
  let asked = 0;
  expect(await postEach(send, POSTS, () => asked++)).toBeNull();
  expect(heard.map(([path]) => path)).toEqual(["trading/acct/orders/a/cancel", "trading/acct/orders/b/cancel"]);
  expect(asked).toBe(1);
});

test("a confirmed act posts each body without the key and reads every refusal as one", async () => {
  const { heard, send } = fakeVerb({ "trading/acct/orders/a/cancel": OFF, "trading/acct/orders/b/cancel": { status: 409, body: { error: "gone", reason: "The order is gone" } } });
  expect(await postEach(send, POSTS)).toBe("One-click trading is off");
  expect(heard).toEqual(POSTS.map((post) => [post.path, {}]));
});
