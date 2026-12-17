// The Stock Screener: a pane and its `/screen` composer command.
import { Gauge } from "lucide-react";
import { lazy } from "react";
import { definePlugin, verb, type CommandAt } from "@taji/plugin";
import { SETS } from "@taji/kit/screener/fields";
import { said } from "@taji/kit/trade/refusal";
import { lucide } from "@taji/kit/ui/lucide";

// Loaded when first shown: the window's first load stays without them.
const Preview = lazy(() => import("./Preview"));
const Screener = lazy(() => import("./Screener"));

/** Opens the screener popup on `at.deskId`, optionally switching it to the column set matching `arg` by case-insensitive prefix. */
export async function runScreen(arg: string, at: CommandAt): Promise<void> {
  const raw = arg.trim();
  let picked: string | null = null;
  if (raw !== "") {
    const query = raw.toLowerCase();
    const match = SETS.find(([name]) => name.toLowerCase().startsWith(query));
    if (!match) throw new Error(`No column set "${raw}": ${SETS.map(([name]) => name).join(", ")}`);
    picked = match[0];
  }
  if (!at.deskId) throw new Error("No desk open");
  const answer = await verb(`desk/${at.deskId}/layout/popup`, { kind: "screener" });
  if (answer.status !== 200) throw new Error(said(answer.body));
  const paneId = (answer.body as { pane_ids?: number[] } | null)?.pane_ids?.[0];
  if (picked !== null && paneId !== undefined) (await import("./Screener")).writeScreenerSet(`${at.deskId}/${paneId}`, picked);
}

export default definePlugin({
  id: "screener",
  panes: [{ kind: "screener", label: "Screener", Icon: lucide(Gauge), Preview, link: true, Body: Screener }],
  items: [{ slot: "composer.command@1", id: "screener.screen", order: 0, label: "Screen", hint: "a column set: Overview, Performance, …", run: runScreen }],
});
