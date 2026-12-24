// An approval's order put in the ticket by hand (`approvals/<id>/edit`), from its card, the phone's sheet or its notice, and
// the ticket shown with it. The kernel serves whether it would take the order (`editable`) and refuses what it cannot; the
// window adds only what it holds already, whether the ticket is full.
import type { DraftNode } from "@taji/kit/trade/ticket";
import { useNode, useStage, type LinkNode } from "@taji/plugin";
import { approvalPost, chooseBook, openView, setStage } from "@taji/plugin/window";
import type { components } from "@taji/wire";
import { showTab } from "./tab";

type Held = Pick<components["schemas"]["Approval"], "id" | "account" | "body" | "editable">;

/** Each approval whose order this window put in the ticket, or is putting there: it ends `declined`, yet nobody said no. */
const taken = new Set<string>();
export const isTaken = (id: string) => taken.has(id);

const FULL = "The ticket holds a draft; send or clear it first";

/** `full` why its ticket has no room for `approval`'s order, null where it has; `take` puts it there, answering the kernel's answer. */
export function useIntoTicket({ id, account, body, editable }: Held) {
  const live = useNode<LinkNode>("link").data?.accounts.find((row) => row.id === account)?.live;
  const draft = useNode<DraftNode | null>(editable ? `trading/${account}/draft` : null).data;
  const stage = useStage();
  // The draft its place names is the order itself.
  const full = draft && draft.rev !== (body as { rev?: string } | null)?.rev ? FULL : null;
  const take = async (answerMs?: number) => {
    // Before the post: the kernel frames the end first and answers after.
    taken.add(id);
    const answer = await approvalPost(id, "edit", answerMs);
    if (answer.status >= 400) taken.delete(id);
    if (answer.status !== 200) return answer;
    const to = live ? "live" : "paper";
    if (to === stage || (await setStage(to))) chooseBook(account, to);
    openView("desk");
    showTab("desk");
    return answer;
  };
  return { full, take };
}
