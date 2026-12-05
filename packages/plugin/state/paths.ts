// Which reads a `/ws/live` frame makes stale. Pure, so it is the part of the
// store a test can hold: everything else here is a live socket.

/** `desk/<id>/chart` and whatever hangs off a `desk/<id>/chart/<pane>` path. */
const PANED = /^(desk\/[^/]+\/chart)\/\d+(\/.*)?$/;
/** A chart frame the kernel sent WITHOUT a pane segment (the one-pane desk). */
const PANELESS = /^desk\/[^/]+\/chart\/(?!\d+(?:\/|$))/;
/** A chart frame split into its pane prefix and the node under it. */
const NODE = /^(desk\/[^/]+\/chart(?:\/\d+)?)\/(.+)$/;
/** The draft of one account, which the ticket is composed from (`trading/book` names no account). */
const DRAFT = /^(trading\/(?!book\/)[^/]+)\/draft$/;
/** The fills of one account, which its trades and analytics are computed from on ask. */
const FILLS = /^(trading\/(?!book\/)[^/]+)\/fills$/;
/** A list the book across accounts holds under it (`wire/mod.rs`'s `trading/book` line). */
const BOOK_LIST = /^trading\/book\/(trades|orders|fills)$/;
/** One account's orders or fills, or what hangs off them, that a book list is built from. */
const LISTED = /^trading\/(?!book(?:\/|$))[^/]+\/(orders|fills)(?:\/|$)/;

/** `a` names `b`, one of them a prefix of the other. */
function under(a: string, b: string): boolean {
  return b === a || b.startsWith(`${a}/`) || a.startsWith(`${b}/`);
}

/**
 * The frames that mean the same as `frame`. A view change moves `profile` and
 * `drawings/values`, and a drawing's figures move with its object.
 *
 * The ticket is composed from the draft, and a `draft/clear` frames the draft
 * alone (no verdict lands), so an agent's clear would leave the ticket and its
 * plan lines drawn over a draft that is gone.
 *
 * The kernel frames `…/fills` alone when a fill lands: `trades` and
 * `analytics` are computed from them on ask.
 *
 * A link landing or leaving moves what every class reaches and how fresh it
 * is, and the kernel frames only `link/…`.
 */
function aliases(frame: string): string[] {
  if (under("link", frame)) return ["data/coverage", "data/freshness"];
  const draft = DRAFT.exec(frame);
  if (draft) return [`${draft[1]!}/ticket`];
  const fills = FILLS.exec(frame);
  if (fills) return [`${fills[1]!}/trades`, `${fills[1]!}/analytics`];
  const parts = NODE.exec(frame);
  if (!parts) return [];
  const [, pane, node] = parts as unknown as [string, string, string];
  // A view change moves the profile and the drawings' figures too.
  if (node === "view") return [`${pane}/drawings/values`, `${pane}/profile`];
  // A drawing added, moved or removed moves its figures.
  return node.startsWith("objects") ? [`${pane}/drawings/values`] : [];
}

/**
 * Nodes under `ui` that its read does not hold: `GET /read/ui` is `{display_tz, stage}` (`wire/mod.rs`'s
 * `GET /read/ui` header line), so a frame on one of these never climbs to `ui`.
 */
const LEAVES = ["ui/settings", "ui/cursor", "ui/point"];

/** The leaf `frame` is on, if any. */
const leafOf = (frame: string) => LEAVES.find((leaf) => frame === leaf || frame.startsWith(`${leaf}/`));

/**
 * Whether `frame` moves the book's list `list`. The kernel frames `trading/book` alone after whatever the book reads
 * moved, a held mark's `account` every second among them; a list is built from less (its orders off each row's
 * orders, its trades and fills off each row's fills, every one off the rows `link` lists), so it moves on those
 * frames and never on the book's, which would re-read a day's trades on each tick.
 */
function listMoves(frame: string, list: string): boolean {
  if (under("link", frame)) return true;
  const source = LISTED.exec(frame)?.[1];
  if (source !== undefined) return source === (list === "orders" ? "orders" : "fills");
  return list === "orders" && under("trading/exits", frame);
}

/** Does a `/ws/live` frame at `frame` make the read at `query` stale? */
export function covers(frame: string, query: string): boolean {
  const q = query.split("?")[0] ?? "";
  const list = BOOK_LIST.exec(q)?.[1];
  if (list !== undefined) return listMoves(frame, list);
  const leaf = leafOf(frame);
  if (leaf) return under(frame, q) && q.startsWith(leaf);
  // The kernel frames `desk/<id>/chart/<node>` with one pane and
  // `…/chart/<pane>/<node>` with several; the page always reads the second
  // form, so a pane-less frame is matched against the pane-less read too.
  const reads = [q];
  if (PANELESS.test(frame)) {
    const bare = q.replace(PANED, (_whole, pane: string, rest?: string) => pane + (rest ?? ""));
    if (bare !== q) reads.push(bare);
  }
  for (const sent of [frame, ...aliases(frame)]) {
    for (const read of reads) if (under(sent, read)) return true;
  }
  // The active Desk moving is a new list of Desks.
  return frame === "ui/active" && under("desks", q);
}
