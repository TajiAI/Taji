// One-click trading, the one path every chart act takes (the legend's
// Buy and Sell, the trading keys, the axis and plot menus, the DOM): the act stages
// its draft, so the ticket opens prefilled on it, and with One-click trading on
// places it at once on every row, live included (the
// setting is the opt-in). Off, the ticket's Buy or Sell
// places it. Whether the place goes unasked is the kernel's
// call: it refuses a one-click place while its setting is off, and the draft then
// waits on the ticket.
import { markSending } from "./sending";
import { oneClickOff, stageOrder, type Draft, type Place } from "./acts";
import { placeDraft } from "./send";
import { verb } from "../state/wire";
import { said } from "@taji/kit/trade/refusal";
import { tradingSettings } from "./settings";

/** `draft` staged on `account` (`staged` told once it holds), then placed as `place` says (`placed` told the id it answered): the refusal as a sentence, else null. */
export async function trade(
  account: string,
  draft: Draft,
  place: Place = tradingSettings().one_click ? "one_click" : "none",
  staged?: () => void,
  placed?: (id: string | null) => void,
): Promise<string | null> {
  const post = stageOrder(account, draft);
  const answer = await verb(post.path, post.body);
  if (answer.status !== 200) return said(answer.body);
  staged?.();
  if (place === "none") return null;
  // The kernel places live only when the place repeats it.
  // The place names the draft this act staged, never one read since.
  const rev = (answer.body as { rev?: string } | null)?.rev;
  const sent = await placeDraft(account, { rev, ...(draft.live ? { live: true } : {}), ...(place === "one_click" ? { one_click: true } : {}) });
  if (oneClickOff(sent)) return null;
  if (sent.status !== 202) return said(sent.body);
  placed?.((sent.body as { intent_id?: string } | null)?.intent_id ?? null);
  markSending(account);
  return null;
}
