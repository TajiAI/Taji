// An account whose trading the kernel holds halted: nothing it sends goes out until Taji starts again.
import type { components } from "@taji/wire";
import { useNode } from "./store";

/** Why `account` cannot trade while its halt is on, in a sentence: the reason of its newest `trading_halted` event, where that says one; else null. */
export function useHalted(account: string | null): string | null {
  const halted = useNode<Partial<components["schemas"]["AccountBook"]> | null>(account ? `trading/${account}/account` : null).data?.halt === true;
  const rows = useNode<components["schemas"]["EventLog"]>(halted ? "events" : null).data?.rows ?? [];
  if (!halted) return null;
  const why = rows.findLast((row) => row.kind === "trading_halted" && row.account?.id === account)?.words?.replace(/\.$/, "");
  return `Trading is halted${why ? `: ${why}` : ""}. Restart Taji to trade again.`;
}
