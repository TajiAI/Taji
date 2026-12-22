// The DOM's acts over the hands its panel lends: a draft staged on the DOM's row, which the book then follows; a
// cancel, Flatten or Reverse instant under One-click trading, else asked,
// and asked too when the kernel refuses the instant one as One-click trading off; a
// chip's drop moving its one order. A draft the DOM places at once is marked so the ticket does not open over the DOM.
import { exitConfirm, orderAt, qty, type Asking } from "@taji/kit/book/rows";
import type { Order } from "@taji/kit/book/trades";
import { said as sentence } from "@taji/kit/trade/refusal";
import { markDomDraft, asOneClick, oneClickOff, type Draft, type Post } from "@taji/plugin/window";
import { move } from "@taji/kit/book/trades";

/** A draft's fields the DOM fills; the panel adds the symbol, spot and stage. */
export type Fields = Omit<Draft, "symbol" | "spot" | "live">;
/** What waits on a confirm, One-click trading off. */
export type Asked = { exit: "close" | "reverse" } | { cancel: Order[] };

export type Hands = {
  symbol: string;
  oneClick: boolean;
  /** `fields` staged on the DOM's row, placed as a one-click act where `place` says, `staged` told once the stage holds: the refusal, and the id a place answered. */
  trade: (fields: Fields, place: boolean, staged: () => void) => Promise<{ refused: string | null; id: string | null }>;
  /** The row's frames from the call on, each by its path under the row; `next` answers null once the listen ends or times out. */
  listen: () => { next: () => Promise<Heard | null>; end: () => void };
  /** Whether order `id` works at `price` as the kernel holds it now. */
  rests: (id: string, price: string) => Promise<boolean>;
  /** The book follows the row the DOM staged on. */
  follow: () => void;
  /** `orders` as the kernel holds them now, read again, those no longer working dropped; null when the read fails. */
  working: (orders: Order[]) => Promise<Order[] | null>;
  /** Given an `ask`, a one-click act, which calls `ask` instead when the kernel refuses it as one. */
  cancel: (orders: Order[], ask?: () => void) => Promise<string | null>;
  exit: (which: "close" | "reverse", ask?: () => void) => Promise<string | null>;
  /** A confirm shown on `asked`; `go` acts on the symbol and row it was asked on. */
  ask: (asked: Asked, go: () => Promise<void>) => void;
  say: (line: string | null) => void;
};

/** A `/ws/live` frame on the DOM's row: `tail` is `draft` or `orders/<id>`, `err` a refusal's sentence. */
export type Heard = { event: string; tail: string; err: string };

export const GONE = "The order is no longer working";
export const UNSENT = "Nothing sent: Taji did not answer";
export const UNREAD = "Couldn't confirm the order is still working; nothing sent";

/** Each post in turn over `send`: the first refusal or lost answer as a sentence, else null. Given an `ask`, each is a
 *  one-click act, and the kernel refusing one as such posts nothing more and asks. */
export async function postEach(send: (post: Post) => Promise<{ status: number; body: unknown }>, posts: Post[], ask?: () => void): Promise<string | null> {
  let refused: string | null = null;
  for (const post of posts) {
    const answer = await send(ask ? asOneClick(post) : post);
    if (ask && oneClickOff(answer)) {
      ask();
      break;
    }
    if (answer.status === 0 || answer.status >= 400) refused ??= sentence(answer.body);
  }
  return refused;
}

export function domActs(h: Hands) {
  const run = async (refused: Promise<string | null>) => h.say(await refused);
  /** `fields` staged as a draft, and placed where `place` says; the venue's refusal of this act's order after the 202 is said too. */
  const send = async (fields: Fields, place = h.oneClick) => {
    const unmark = place ? markDomDraft(`${h.symbol}|${fields.replaces ?? ""}`) : () => {};
    const heard = place ? h.listen() : null;
    try {
      let answer: Awaited<ReturnType<Hands["trade"]>>;
      try {
        answer = await h.trade(fields, place, h.follow);
      } catch {
        // The stage's post threw (the kernel is unreachable), so nothing was placed.
        return h.say(UNSENT);
      } finally {
        unmark();
      }
      h.say(answer.refused);
      if (heard && answer.refused === null) {
        const later = await refusalOf(heard, [answer.id, fields.replaces ?? null], fields.price);
        if (later) h.say(later);
      }
    } finally {
      heard?.end();
    }
  };
  /** The refusal framed for this act's draft or orders `ids`, else null once one of them works at `price`. */
  const refusalOf = async (heard: ReturnType<Hands["listen"]>, ids: (string | null)[], price: string) => {
    for (let one = await heard.next(); one; one = await heard.next()) {
      const id = one.tail.startsWith("orders/") ? one.tail.slice("orders/".length) : null;
      if (one.tail !== "draft" && !(id && ids.includes(id))) continue;
      if (one.event === "failed") return one.err;
      if (id && (await h.rests(id, price))) return null;
    }
    return null;
  };
  /** Only what still works when the act goes: an order may fill while a confirm is open or a chip is dragged. */
  const cancelNow = async (orders: Order[]) => {
    const now = await h.working(orders);
    return now === null ? UNREAD : now.length ? h.cancel(now) : GONE;
  };
  const ask = (asked: Asked) => h.ask(asked, () => run("cancel" in asked ? cancelNow(asked.cancel) : h.exit(asked.exit)));
  return {
    send,
    cancel: (orders: Order[]) => (h.oneClick ? run(h.cancel(orders, () => ask({ cancel: orders }))) : ask({ cancel: orders })),
    exit: (which: "close" | "reverse") => (h.oneClick ? run(h.exit(which, () => ask({ exit: which }))) : ask({ exit: which })),
    /** A chip dropped at `to`: the ticket opens on its order's modify, or One-click trading places it. */
    reprice: async (order: Order, to: string) => {
      const now = await h.working([order]);
      if (now === null || now.length === 0) return h.say(now === null ? UNREAD : GONE);
      const fields = move(now[0]!, to);
      if (fields) await send(fields);
    },
  };
}

/** What a confirm was asked over: a change of symbol, row or position closes it. */
export const askedOver = (symbol: string, account: string | null, position: { net: string; basis: string | null } | null) =>
  [symbol, account ?? "", position?.net ?? "", position?.basis ?? ""].join("|");

/** The confirm `asked` shows, its wording alone; `working` are the row's orders on the symbol, which an exit withdraws. */
export function confirmOf(asked: Asked, position: { symbol: string; net: string; basis: string | null } | null, working: Order[] = []): Asking | null {
  if ("exit" in asked) return position && exitConfirm(asked.exit, position.symbol, position.net, position.basis, working);
  const [one, ...more] = asked.cancel;
  if (!one) return null;
  const lines = more.length
    ? [`Are you sure you want to cancel ${asked.cancel.length} ${one.symbol} orders?`]
    : [one.symbol, `${one.side} ${one.type} ${qty(one.resting)} @ ${orderAt(one)}`];
  return { title: "Cancel order", keep: "Keep order", act: "Cancel order", tone: "danger", lines };
}
