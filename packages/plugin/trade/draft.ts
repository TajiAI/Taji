// An order draft's verb in either realm. A frame's passes its host only under `[ui] trades` and while it has focus; the
// kernel holds it to the pane's rule, so a stage lands in Taji's ticket and a place always waits for the person's approval.
import { verb } from "../state/wire";

export type DraftVerb = "stage" | "edit" | "clear" | "place";

/** `POST /verb/trading/<account>/draft/<act>` with `body`; the status is the answer, as `verb`'s. */
export const draft = (account: string, act: DraftVerb, body: Record<string, unknown>): Promise<{ status: number; body: unknown }> => verb(`trading/${account}/draft/${act}`, body);
