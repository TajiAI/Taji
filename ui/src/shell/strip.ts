// The kernel strip beside the orb: which of data · keys · figures · tests · orders the newest frame lit, and a readout
// composed from the nodes it moved. Pure over frames and reads, so a test can run it.
import type { components } from "@taji/wire";

type Schemas = components["schemas"];
type Run = Schemas["StudyRun"];

export type Segment = "data" | "keys" | "figures" | "tests" | "orders";
export const HOLD_MS = 1600;

/** What one frame says: its segment and readout. */
export type Said = { lit: Segment; readout: string };
/** The newest frame's word and when it was heard. */
export type Held = { said: Said | null; at: number };
export type Strip = { lit: Segment | null; readout: string; busy: boolean };
export const QUIET: Held = { said: null, at: -Infinity };

/** What the frame at `path` says, off `read`'s nodes; null for a path no segment takes or a node not yet read. */
export function said(path: string, read: (path: string) => unknown): Said | null {
  if (path === "link" || path === "link/vault") {
    const link = read("link") as Schemas["Link"] | undefined;
    if (!link) return null;
    const sources = Object.values(link.data);
    const linked = link.accounts.filter((one) => one.state === "bound").length + sources.filter((one) => one !== null).length;
    return { lit: "keys", readout: `connected ${linked} of ${link.accounts.length + sources.length}` };
  }
  if (path === "data/hub" || path === "data/liveness" || path === "link/data") {
    const liveness = read("data/liveness") as Schemas["Liveness"] | undefined;
    if (!liveness) return null;
    const live = liveness.upstreams.filter((one) => one.state === "live").length;
    return { lit: "data", readout: `${live} of ${liveness.upstreams.length} feeds live` };
  }
  if (path === "events") {
    const row = (read("events") as Schemas["EventLog"] | undefined)?.rows.at(-1);
    if (row?.kind === "acted") return { lit: "figures", readout: row.title ?? "" };
    if (row?.kind === "placed") return { lit: "orders", readout: row.sent_by ? `${row.title ?? ""} · sent by ${row.sent_by}` : (row.title ?? "") };
    return null;
  }
  if (/^desk\/[^/]+\/studies\/[^/]+$/.test(path)) {
    const run = read(path) as Run | undefined;
    if (run?.state === "running") return { lit: "tests", readout: `testing · ${run.done} of ${run.of} symbols` };
    if (run?.state === "done" && run.card) return { lit: "tests", readout: tested(run, run.card) };
    return null;
  }
  if (/^trading\/[^/]+\/draft$/.test(path)) {
    const draft = read(path) as { actor?: Schemas["Actor"] } | null | undefined;
    return draft?.actor && typeof draft.actor === "object" ? { lit: "orders", readout: "drawn by your agent · placed only by you" } : null;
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

/** `held` after a frame heard at `at`: the frame's word where it says one, else unchanged. */
export const heard = (held: Held, word: Said | null, at: number): Held => (word ? { said: word, at } : held);

/** The strip at `now`: the newest word's segment lit for `HOLD_MS` after it, its readout until replaced. */
export const strip = (held: Held, now: number, busy: boolean): Strip => ({
  lit: held.said && now - held.at < HOLD_MS ? held.said.lit : null,
  readout: held.said?.readout ?? "",
  busy,
});
