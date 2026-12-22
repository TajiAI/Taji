// The posts a pane makes on an account, the chart's, the ladder's and the ticket's alike: the one post the MCP tools
// make for each (`agent/src/mcp/wire.ts`), the same verb on the same node with the same body. Every post that moves
// money (a place, close, reverse, cancel, an approval's answer) goes under one budget, its lost answer said as
// unknown, never retried.
import { act, type Patch } from "../state/act";
import { rereadWhere } from "../state/store";
import { kernelNow, verb, verbWithin } from "../state/wire";
import { say } from "../ui/host";
import { words } from "@taji/kit/trade/refusal";

type Answer = Awaited<ReturnType<typeof verb>>;

export const PLACE_BUDGET_MS = 15_000;
export const ORDER_UNKNOWN = "Order status unknown. Check Positions.";
export const APPROVAL_UNKNOWN = "Approval status unknown. Check Positions.";
export const DECLINE_UNKNOWN = "Decline status unknown.";
export const RESUME_UNKNOWN = "Taji did not answer. Check whether trading is still halted.";

/**
 * `path` posted under `answerMs` (excluding any step-up wait). An unknown outcome (`NO_ANSWER`, a rejected fetch, or
 * >=500 with `body === null`) starts a re-read of the reads `reread` takes and answers status 0 with `reason`.
 */
async function postWithin(path: string, body: unknown | (() => unknown), answerMs: number, reason: string, reread: (read: string) => boolean): Promise<Answer> {
  let answer: Answer | null;
  try {
    answer = await verbWithin(path, body, answerMs);
  } catch {
    answer = null;
  }
  if (answer !== null && answer.status !== 0 && !(answer.status >= 500 && answer.body === null)) return answer;
  // Not awaited: a read lost as the post was would hold the act's answer past its budget.
  void rereadWhere(reread);
  return { status: 0, body: { error: "no_answer", reason } };
}

const EXPIRING = /^(draft\/place|positions\/[^/]+\/(close|reverse))$/;

/** An order act posted to `account`'s `path`; an unknown outcome re-reads its orders, plans and `account` (positions) and says `ORDER_UNKNOWN`. */
export function orderPost(account: string, path: string, body: unknown, answerMs = PLACE_BUDGET_MS): Promise<Answer> {
  const node = `trading/${account}`;
  // Past the budget the window waits for its answer, the kernel refuses a place that reaches it, and a close or reverse
  // that has cancelled or sent no order yet, `expired`; one that has goes through, though this window has given up on
  // it. Stamped per post: the resend after a Face ID gets its own budget.
  const sent = EXPIRING.test(path) ? () => ({ ...(body as object), expires_ms: kernelNow() + PLACE_BUDGET_MS }) : body;
  return postWithin(`${node}/${path}`, sent, answerMs, ORDER_UNKNOWN, (read) => read === `${node}/account` || read.startsWith(`${node}/orders`) || read.startsWith(`${node}/plans`));
}

/** A parked act approved or declined; an unknown outcome re-reads the approvals and every account's orders and positions. */
export const approvalPost = (id: string, act: "approve" | "decline", answerMs = PLACE_BUDGET_MS): Promise<Answer> =>
  postWithin(`approvals/${id}/${act}`, {}, answerMs, act === "approve" ? APPROVAL_UNKNOWN : DECLINE_UNKNOWN, (read) => read === "approvals" || /^trading\/[^/]+\/(account$|orders)/.test(read));

/** Halted trading resumed, `reason` the one the user read; an unknown outcome re-reads every account. */
export const resumeTrading = (reason: string, answerMs = PLACE_BUDGET_MS): Promise<Answer> =>
  postWithin("trading/resume", { reason }, answerMs, RESUME_UNKNOWN, (read) => /^trading\/[^/]+\/account$/.test(read));

/** `account` names an order act's account: its post goes under the order budget. */
export type Post = { path: string; body: unknown; patches?: Patch[]; account?: string };

/** An answer that knows whether its sender listens: a subclass, since `await` never calls the `then` set on a plain promise. */
class Sent extends Promise<Answer> {
  static override get [Symbol.species]() {
    return Promise;
  }
  heard = false;
  override then<A = Answer, B = never>(took?: ((answer: Answer) => A | PromiseLike<A>) | null, failed?: ((reason: unknown) => B | PromiseLike<B>) | null): Promise<A | B> {
    this.heard = true;
    return super.then(took, failed);
  }
}

/** `post` by `orderPost` when it names an account, through `act` when it carries patches, else bare. A refusal its caller
 *  does not listen for is said on the host's note. */
export function send(post: Post, answerMs = PLACE_BUDGET_MS): Promise<Answer> {
  const answer =
    post.account !== undefined
      ? orderPost(post.account, post.path.slice(`trading/${post.account}/`.length), post.body, answerMs)
      : post.patches
        ? act(post.path, post.body, post.patches)
        : verb(post.path, post.body);
  const sent = new Sent((resolve, reject) => void answer.then(resolve, reject));
  void answer.then((got) => {
    if (got.status !== 200 && !sent.heard) say(words(got.body));
  });
  return sent;
}

/**
 * An order staged on `account`'s draft from the chart: an axis or context-menu
 * row, or a working order's chip or Modify order. `replaces` names
 * the working order its place cancels first; `qty` and `pairs` absent take the
 * kernel's defaults.
 */
export const stageOrder = (
  account: string,
  o: {
    symbol: string;
    price: string;
    spot: string;
    side: "buy" | "sell";
    order_type: "limit" | "stop" | "market";
    live: boolean;
    replaces?: string;
    pairs?: { take?: string; stop: string }[];
    qty?: string;
    tif?: string;
    track?: "bid" | "mid" | "ask";
  },
): Post => ({ path: `trading/${account}/draft/stage`, body: o });

export type Draft = Parameters<typeof stageOrder>[1];

/** How an act's staged draft is placed: not at all (the ticket asks), as a one-click act, or once confirmed. */
export type Place = "none" | "one_click" | "confirmed";

/** Every share of ours in `symbol` at market, the orders of ours working there withdrawn first; `live` on a live row;
 *  `expect` the signed net the user was shown, refused `moved` where the position no longer is. */
export const closePosition = (account: string, symbol: string, live: boolean, expect: string): Post => ({
  // `BTC/USD`'s slash would split the path's one symbol segment.
  path: `trading/${account}/positions/${encodeURIComponent(symbol)}/close`,
  body: { live, expect },
  account,
});

/** `closePosition`, then once flat the same quantity the other way at market. */
export const reversePosition = (account: string, symbol: string, live: boolean, expect: string): Post => ({
  path: `trading/${account}/positions/${encodeURIComponent(symbol)}/reverse`,
  body: { live, expect },
  account,
});

/** `post` as a one-click act: the user was shown no confirm, which the kernel refuses while One-click trading is off. */
export const asOneClick = (post: Post): Post => ({ ...post, body: { ...(post.body as object), one_click: true } });

/** Whether `answer` is the kernel's refusal of a one-click act: One-click trading is off there, and the act asks instead. */
export const oneClickOff = (answer: { status: number; body: unknown }): boolean =>
  answer.status === 409 && (answer.body as { error?: unknown } | null)?.error === "one_click_off";

/** One order by its id: an intent id of ours, or the venue's own. */
export const cancelOrder = (account: string, id: string): Post => ({ path: `trading/${account}/orders/${id}/cancel`, body: {}, account });
