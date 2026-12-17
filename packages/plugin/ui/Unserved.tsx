// What a panel shows where nothing it can draw was served: the product, the kernel's own reason, and the unlinked
// providers that would serve it (`data/coverage/<cls>`'s row for the product: its `extend`). A linked one was asked and
// served none, so it is never listed.
import { named } from "@taji/kit/link/forms";
import { useNode } from "../state/store";
import { Refused } from "../state/wire";
import { said } from "@taji/kit/trade/refusal";

/** `data/coverage/<class>`: a row per product, `extend` the unlinked providers that serve it (`kinds` on fundamentals). */
export type Coverage = { rows: { product: string; extend: { link: string; kinds?: string[] }[] }[] };

/** The empty state's words: its headline, the kernel's reason where it gives one, and the unlinked providers that serve
 *  `product` (of its `kind`, where the product has kinds). */
export function unservedWords(label: string, error: unknown, product: string | null, coverage: Coverage | undefined, kind?: string): { head: string; reason: string | null; by: string | null } {
  const body = error instanceof Refused ? (error.body as { error?: unknown; reason?: unknown } | null) : null;
  const notServed = !error || body?.error === "not_served";
  const reason = error instanceof Refused ? (typeof body?.reason === "string" && body.reason.trim() ? said(body) : null) : error instanceof Error ? error.message : null;
  const serving = product
    ? (coverage?.rows.find((row) => row.product === product)?.extend ?? []).filter((one) => !kind || one.kinds?.includes(kind)).map((one) => named(one.link))
    : [];
  return {
    head: notServed ? `${label} is not served by your linked providers` : `${label} could not be read`,
    reason,
    by: serving.length ? `Served by: ${serving.join(", ")}` : null,
  };
}

/** The words for a read nothing served: which providers serve it, or why it failed. */
export default function Unserved({ label, product = null, cls = "equity", kind, error = null, eid }: { label: string; product?: string | null; cls?: string; kind?: string; error?: unknown; eid?: string }) {
  const coverage = useNode<Coverage>(`data/coverage/${cls}`).data;
  const { head, reason, by } = unservedWords(label, error, product, coverage, kind);
  return (
    <div className="unserved" data-eid={eid}>
      <p className="unserved-head">{head}</p>
      {reason && <p>{reason}</p>}
      {by && <p>{by}</p>}
    </div>
  );
}
