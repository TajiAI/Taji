// The window's stage, set by the account picked in the book chip, which the kernel holds at `ui.stage` and
// boots `paper` every launch. It scopes what the page shows and sends; the
// kernel's the live-intent rule is per order and never reads it. Until `ui` answers it is
// unknown (null): no book is picked and no order leaves the window.
import { useQuery } from "@tanstack/react-query";
import { act } from "./act";
import { queryClient, useNode } from "./store";
import { read } from "./wire";

/** A stage: the paper or the live accounts. */
export type Stage = "paper" | "live";

/** Why nothing is sent while the kernel's `ui` has not answered which. */
export const STAGE_LOADING = "Paper or Live is still loading";

// A read is otherwise asked again only on a frame or a reopened socket, and
// `ui` is framed only when it moves: a failed read is asked again, backing off
// to every 2 s, so "still loading" stays true rather than stuck until a reload.
queryClient.setQueryDefaults(["read", "ui"], { retry: true, retryDelay: (n) => Math.min(100 * 2 ** n, 2000) });

/** The stage the window trades in, null until the kernel's `ui` has answered. */
export function useStage(): Stage | null {
  const ui = useNode<{ stage?: string }>("ui").data;
  return ui === undefined ? null : ui.stage === "live" ? "live" : "paper";
}

/** Why `ui` has not answered: its last refusal while it is asked again (retried without end, so never an `error`), null
 *  once it answers or before it fails. */
export function useStageFailure(): Error | null {
  const ui = useQuery({ queryKey: ["read", "ui"], queryFn: ({ signal }) => read("ui", signal) });
  return ui.data === undefined ? ((ui.error ?? ui.failureReason) as Error | null) : null;
}

let switching = 0;

/** Whether a `ui/stage` post is still in flight (not yet accepted or refused by the kernel). */
export const stagePending = () => switching > 0;

/** Sets the stage in the cache before the kernel hears it; a refusal restores it. Returns whether the kernel accepted it. */
export async function setStage(stage: Stage): Promise<boolean> {
  switching += 1;
  try {
    const { status } = await act("ui/stage", { stage }, [
      {
        key: "ui",
        field: ["stage"],
        apply: (prior) => {
          const ui = prior as { stage?: string } | undefined;
          return !ui || ui.stage === stage ? prior : { ...ui, stage };
        },
      },
    ]);
    return status === 200;
  } finally {
    switching -= 1;
  }
}
