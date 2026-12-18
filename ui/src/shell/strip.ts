// The readout beside the orb while the desk's agent works: a line composed from the nodes the newest frame moved. Pure
// over frames and reads, so a test can run it.
import type { components } from "@taji/wire";

type Schemas = components["schemas"];
type Run = Schemas["StudyRun"];

/** What the frame at `path` says, off `read`'s nodes; null for a path the readout does not take or a node not yet read. */
export function said(path: string, read: (path: string) => unknown): string | null {
  if (path === "link" || path === "link/vault") {
    const link = read("link") as Schemas["Link"] | undefined;
    if (!link) return null;
    const held = new Set(link.accounts.map((one) => one.brokerage));
    const sources = Object.entries(link.data).filter(([key]) => !held.has(key));
    const linked = link.accounts.filter((one) => one.state === "bound").length + sources.filter(([, one]) => one !== null).length;
    return `connected ${linked} of ${link.accounts.length + sources.length}`;
  }
  if (path === "data/hub" || path === "data/liveness" || path === "link/data") {
    const liveness = read("data/liveness") as Schemas["Liveness"] | undefined;
    if (!liveness) return null;
    const live = liveness.upstreams.filter((one) => one.state === "live").length;
    return `${live} of ${liveness.upstreams.length} feeds live`;
  }
  if (path === "events") {
    const row = (read("events") as Schemas["EventLog"] | undefined)?.rows.at(-1);
    if (row?.kind === "acted") return row.title ?? "";
    if (row?.kind === "placed") return row.sent_by ? `${row.title ?? ""} · sent by ${row.sent_by}` : (row.title ?? "");
    return null;
  }
  if (/^desk\/[^/]+\/studies\/[^/]+$/.test(path)) {
    const run = read(path) as Run | undefined;
    if (run?.state === "running") return `testing · ${run.done} of ${run.of} symbols`;
    if (run?.state === "done" && run.card) return tested(run, run.card);
    return null;
  }
  if (/^trading\/[^/]+\/draft$/.test(path)) {
    const draft = read(path) as { actor?: Schemas["Actor"] } | null | undefined;
    return draft?.actor && typeof draft.actor === "object" ? "drawn by your agent · placed only by you" : null;
  }
  return null;
}

/** A done run's readout: the card head's n in events, its variant where it has siblings, point-in-time where nothing
 *  wasn't, and its time. */
function tested(run: Run, card: Schemas["Card"]): string {
  const parts = [`${card.rows[0]?.all.n ?? 0} events`];
  if (card.variants > 1) parts.push(`variant ${card.variant} of ${card.variants}`);
  if (!card.not_point_in_time) parts.push("point-in-time");
  if (run.elapsed_ms != null) parts.push(`${(run.elapsed_ms / 1000).toFixed(1)} s`);
  return parts.join(" · ");
}
