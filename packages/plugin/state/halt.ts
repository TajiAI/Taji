// An account whose trading the kernel holds halted: nothing it sends goes out until the user resumes it.
import type { components } from "@taji/wire";
import { useNode } from "./store";

export type Halt = { reason: string; line: string };

/** Why `account` cannot trade while its halt is on, as the kernel states it (what a resume sends back) and in a sentence; else null. */
export function useHalted(account: string | null): Halt | null {
  const reason = useNode<Partial<components["schemas"]["AccountBook"]> | null>(account ? `trading/${account}/account` : null).data?.halt_reason;
  return typeof reason === "string" ? { reason, line: `Trading is halted: ${reason.replace(/\.$/, "")}.` } : null;
}
