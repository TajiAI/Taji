// The staged draft's place: the one path the ticket's Send, the chart line's Buy or Sell chip and the chain's Submit
// take, and the edit in flight and the unposted fields they wait on.
import { invalidate } from "../state/store";
import { verb } from "../state/wire";
import { orderPost, PLACE_BUDGET_MS } from "./acts";
import { markSending } from "./sending";
import { said } from "@taji/kit/trade/refusal";
import { edits, fieldsHeld, placeAfter } from "@taji/kit/trade/rules";
import { revAfter, type TicketNode } from "@taji/kit/trade/ticket";

export type Answer = Awaited<ReturnType<typeof verb>>;
/** The place's answer, `unposted` when a field shows text no commit posted, null where nothing was placed. */
export type Placed = Answer | "unposted" | null;

/** The edit in flight: a place waits for it, so a press never eats the field edit it committed. */
export const inflight = edits<Answer>();
/** The ticket's mounted fields. */
export const fields = fieldsHeld();
export const UNPOSTED = "Press Enter on the changed field to send it, or Esc to put it back";

/** A post to `account`'s draft; its answer re-reads the ticket and the draft. */
export async function draftPost(account: string, path: string, body: unknown): Promise<Answer> {
  const answer = await verb(`trading/${account}/${path}`, body);
  await Promise.all([invalidate(`trading/${account}/ticket`), invalidate(`trading/${account}/draft`)]);
  return answer;
}

/** Each place out, and for `ROW_MS` past its answer: its caller says a refusal, which its account's outcomes say too. */
const places = new Set<{ account: string; answer: Promise<Answer> }>();
const ROW_MS = 5000;

/** `draft/place` on `account` by `orderPost`, then a re-read of the ticket and draft started. The caller says its refusal (`placeSaid`). */
export async function placeDraft(account: string, body: unknown, answerMs = PLACE_BUDGET_MS): Promise<Answer> {
  const place = { account, answer: orderPost(account, "draft/place", body, answerMs) };
  places.add(place);
  try {
    return await place.answer;
  } finally {
    setTimeout(() => places.delete(place), ROW_MS);
    // Not awaited: a read lost as the place answered would hold Send busy.
    void Promise.all([invalidate(`trading/${account}/ticket`), invalidate(`trading/${account}/draft`)]);
  }
}

/** Whether a place of this page's on `account` was refused with `words`, which its ticket, line or note then says: once a place, asked past any still out. */
export async function placeSaid(account: string, words: string): Promise<boolean> {
  for (const place of [...places].filter((one) => one.account === account)) {
    const { status, body } = await place.answer;
    if (status >= 400 && (body as { reason?: unknown } | null)?.reason === words && places.delete(place)) return true;
  }
  return false;
}

/** A post from the chart line to `base`'s node `path`, then `reread` nodes re-read; a `draft/` post is an edit a place waits for. */
export async function linePost(base: string, path: string, body: unknown, reread: string[]): Promise<Answer> {
  const posting = verb(`${base}/${path}`, body);
  const got = await (path.startsWith("draft/") ? inflight.track(posting) : posting);
  await Promise.all(reread.map((node) => invalidate(`${base}/${node}`)));
  return got;
}

let placing = false;

const STALE = { error: "stale_draft", reason: "the draft changed since it was read; nothing placed" };

/** The kernel's reason when a place or an arm was refused for legs only Taji would hold (`held_exits`): the words its
 *  confirm asks with, whose accept sends again with `held: true`. Else null. */
export const heldWhy = (got: Answer | null): string | null =>
  got?.status === 409 && (got.body as { error?: unknown } | null)?.error === "held_exits" ? String((got.body as { reason?: unknown }).reason) : null;

/** A place refused for legs only Taji would hold: the kernel's reason, and the revs the refused place named, which the
 *  accept (`HeldConfirm`) sends again with `held: true`. */
export type HeldAsk = { why: string; shown: string; drawn: string };

/** `got`'s held ask, the place having named `shown` and `drawn`; null for any other answer. */
export const heldAsk = (got: Placed, shown: string, drawn: string): HeldAsk | null => {
  const why = got === "unposted" ? null : heldWhy(got);
  return why === null ? null : { why, shown, drawn };
};

/** `account`'s draft placed, naming `shown`, the rev of the ticket the press rendered, or the answer's of the edit it
 *  waited for (`stale_draft` when the draft moved since: re-read, never re-sent); the place repeating `live` (the kernel
 *  places live only then), a one-click act's saying `oneClick`, and `held` accepting the legs Taji would hold
 *  (`heldWhy`); a second press while one is on the wire places
 *  nothing. `drawn` is the rev of the draft read whose fields the press showed: where it is not `shown` and no edit of
 *  this client's named the rev, the two reads disagree on the terms, so nothing is posted, both are re-read, and the
 *  answer is the kernel's own `stale_draft`. */
export async function sendDraft(account: string, shown: string, drawn: string, live: boolean, oneClick = false, held = false, answerMs = PLACE_BUDGET_MS): Promise<Placed> {
  if (placing) return null;
  placing = true;
  try {
    const body = { ...(live ? { live: true } : {}), ...(oneClick ? { one_click: true } : {}), ...(held ? { held: true } : {}) };
    const answer = await placeAfter(
      inflight.now(),
      (edited) => {
        const rev = revAfter(edited, shown);
        if (rev === shown && drawn !== shown) {
          void Promise.all([invalidate(`trading/${account}/ticket`), invalidate(`trading/${account}/draft`)]);
          return Promise.resolve({ status: 409, body: STALE });
        }
        return placeDraft(account, { rev, ...body }, answerMs);
      },
      fields.unposted,
    );
    if (answer !== "unposted" && answer?.status === 202) markSending(account);
    return answer;
  } finally {
    placing = false;
  }
}

/** What stops the draft from being sent, in the words the ticket shows: the kernel's refusal, an unrouted account, a pair it drops; null where it can go. */
export function heldReason({ disposition, route, drops }: Pick<TicketNode, "disposition" | "route" | "drops">): string | null {
  if (disposition.tone === "bad") return said(disposition.chip);
  if ("error" in route) return said(`${route.error}: ${route.reason}`);
  return drops === null ? null : said(drops);
}

/** The line's side chip held off, with the words it shows: a send under way or asked, no stage, a line drag held, or what stops the draft. */
export function sideHeld(o: { busy: boolean; asking: boolean; stage: unknown; dragging: boolean; ticket: Pick<TicketNode, "can_send" | "disposition" | "route" | "drops"> }): { disabled: boolean; tip: string | undefined } {
  const why = o.ticket.can_send ? undefined : (heldReason(o.ticket) ?? undefined);
  return { disabled: o.busy || o.asking || o.stage === null || o.dragging || !o.ticket.can_send, tip: why ?? (o.dragging ? "Finish moving the line" : undefined) };
}

/** The line's Buy or Sell chip pressed: with One-click trading on the draft places at once, else `ask` opens the confirm that places. */
export const pressSend = (oneClick: boolean, place: () => void, ask: () => void): void => (oneClick ? place() : ask());

/** What the entry pill's type word flips to, as a `draft/edit` patch; null for a type that does not flip. A market line sits at the spot, which the limit takes. */
export function flipped(type: string, spot: string): { order_type: string; price?: string } | null {
  return type === "market" ? { order_type: "limit", price: spot } : type === "limit" ? { order_type: "market" } : null;
}
