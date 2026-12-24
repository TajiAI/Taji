// Every one-shot `get/<product>` read of the page, on its `/ws/market`: `{type: "get", id, product, query}` where `query`
// is that product's `GET /get/<product>` query string, answered by one `rows` frame (the Arrow page), a `json` frame (a
// product that answers JSON) or an `error` frame. A get not yet answered is asked again at every open, since a reopen loses it, and refused 401 once the socket is closed for good (the kernel refused its token).
import { Table, tableFromIPC } from "apache-arrow";
import { closedForGood, market } from "./market";
import type { MarketEvent } from "./socket";
import { ANSWER_MS, NO_ANSWER } from "./wire";

/** An `error` frame's status and body, as an HTTP refusal's. */
export type Refusal = { status: number; body: unknown };
/** A `json` frame's parsed body; `done` gets it beside an empty table. */
type Body = { body: unknown };
/** `cursor`: where the next page of `table` starts, null where it is the whole answer. */
type Asked = { product: string; query: string; done(table: Table, refusal: Refusal | null, json?: Body, cursor?: string | null): void };

const asked = new Map<string, Asked>();
const TOKEN_REFUSED: Refusal = { status: 401, body: { error: "unauthorized", reason: "the kernel refused this page's token (it was relaunched); open Taji again" } };
let ids = 0;
let send: ((msg: object) => void) | null = null;

const ask = (id: string, { product, query }: Asked) => send?.({ type: "get", id, product, query });

function frame(header: MarketEvent, arrow: Uint8Array | null): void {
  const id = header.id;
  const one = asked.get(id);
  if (!one || (header.type !== "rows" && header.type !== "json" && header.type !== "error")) return;
  asked.delete(id);
  if (header.type === "rows") one.done(arrow ? tableFromIPC(arrow) : new Table(), null, undefined, header.cursor);
  else if (header.type === "json") one.done(new Table(), null, { body: header.body });
  else one.done(new Table(), { status: Number(header.status), body: header.error });
}

/** `product`'s `query` read once, its table (empty on a refusal or a JSON body) and the refusal or body to `done`; the stop drops the answer. A kernel silent for `answerMs` is a refusal of `NO_ANSWER`. */
export function socketGet(product: string, query: string, done: Asked["done"], answerMs = ANSWER_MS): () => void {
  if (closedForGood()) {
    queueMicrotask(() => done(new Table(), TOKEN_REFUSED));
    return () => {};
  }
  const id = `r${++ids}`;
  const one: Asked = {
    product,
    query,
    done: (...answer) => {
      clearTimeout(lapse);
      done(...answer);
    },
  };
  const lapse = setTimeout(() => {
    if (asked.delete(id)) done(new Table(), NO_ANSWER);
  }, answerMs);
  asked.set(id, one);
  send ??= market({
    frame,
    opened: () => {
      for (const [again, pending] of asked) ask(again, pending);
    },
    down: (terminal) => {
      if (!terminal) return;
      for (const [id, pending] of [...asked]) {
        asked.delete(id);
        pending.done(new Table(), TOKEN_REFUSED);
      }
    },
  });
  ask(id, one);
  return () => {
    clearTimeout(lapse);
    asked.delete(id);
  };
}
