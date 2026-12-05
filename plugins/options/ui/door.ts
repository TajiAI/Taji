// The builder's door to the draft and its fixed words: every draft write goes through `useDraftDoor`, which refuses
// while the stage is unknown (STAGE_LOADING) or no account at the stage trades options.
import { STAGE_LOADING, useStage, verb } from "@taji/plugin";
import { useBookAccount } from "@taji/plugin/window";
import { refusalLine } from "@taji/kit/trade/refusal";

/** The descriptions the presets that have one show; the rest show none. */
export const DESCRIPTIONS: Record<string, string> = {
  long_call: "Buy a call: bet on a rise with limited risk.",
  long_put: "Buy a put: bet on a fall with limited risk.",
  short_iron_condor: "Sell two spreads: earn premium if the price stays in a range.",
  // Its first sentence alone: the full text trails off at "Don't forget to s…".
  scratch: "First select the underlying asset and option type — call or put.",
};

/** A draft write's door: the book's option account at the stage, else why not. */
export function useDraftDoor() {
  const stage = useStage();
  const rule = useBookAccount("option");
  const why = stage === null ? STAGE_LOADING : rule === null ? `No ${stage} account trades option` : null;
  const post = async (path: string, body: Record<string, unknown>): Promise<string | null> => {
    if (why !== null || rule === null || stage === null) return why;
    const answer = await verb(`trading/${rule.id}/${path}`, { ...body, live: stage === "live" });
    return answer.status === 200 ? null : refusalLine(answer.status, answer.body);
  };
  return { stage, account: rule?.id ?? null, why, post };
}
