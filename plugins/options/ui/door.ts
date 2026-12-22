// The builder's door to the draft and its fixed words: every draft write goes through `useDraftDoor`, which refuses
// while the stage is unknown (STAGE_LOADING) or no account at the stage trades options.
import { draft, refusalLine, STAGE_LOADING, usePickedAccount, useStage, type DraftVerb } from "@taji/plugin";

/** The descriptions the presets that have one show; the rest show none. */
export const DESCRIPTIONS: Record<string, string> = {
  long_call: "Buy a call: bet on a rise with limited risk.",
  long_put: "Buy a put: bet on a fall with limited risk.",
  short_iron_condor: "Sell two spreads: earn premium if the price stays in a range.",
  // Its first sentence alone: the full text trails off at "Don't forget to s…".
  scratch: "First select the underlying asset and option type — call or put.",
};

/** A refused draft write in one sentence: the kernel's reason, without its inner tags; its status and words where it gives none. */
export function draftRefusal(status: number, body: unknown): string {
  const reason = (body as { reason?: unknown } | null)?.reason;
  if (typeof reason !== "string" || !reason.trim()) return refusalLine(status, body);
  const said = reason.replace(/(^|: )(?:refused|config): /g, "$1");
  return `${said.charAt(0).toUpperCase()}${said.slice(1).replace(/\.$/, "")}.`;
}

/** A draft write's door: the book's option account at the stage, else why not. */
export function useDraftDoor() {
  const stage = useStage();
  const rule = usePickedAccount("option");
  const why = stage === null ? STAGE_LOADING : rule === null ? `No ${stage} account trades option` : null;
  const post = async (act: DraftVerb, body: Record<string, unknown>): Promise<string | null> => {
    if (why !== null || rule === null || stage === null) return why;
    const answer = await draft(rule.id, act, { ...body, live: stage === "live" });
    return answer.status === 200 ? null : draftRefusal(answer.status, answer.body);
  };
  return { stage, account: rule?.id ?? null, why, post };
}
