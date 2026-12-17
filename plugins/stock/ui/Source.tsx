// An indicator card: a Desk custom's stored script as `desk/<id>/catalog/indicator/<name>@<N>` serves it. A row with
// `indicator` compiled and passed the kernel's check; one without did not compile, its `about` saying why.
import { Unserved, useNode } from "@taji/plugin";

type Row = { title: string; source?: string; indicator?: unknown; about?: string };

/** The source's lines, a trailing newline ending the last rather than opening an empty one. */
export const linesOf = (source: string) => source.replace(/\n$/, "").split("\n");

export default function Source({ deskId, indicator }: { deskId: string; indicator: string }) {
  const row = useNode<Row>(`desk/${deskId}/catalog/indicator/${indicator}`);
  if (row.error || (row.data && typeof row.data.source !== "string"))
    return <Unserved label={`The script ${indicator}`} error={row.error} eid="stock.card.unserved" />;
  if (!row.data)
    return (
      <p className="pending-line" role="status" data-eid="stock.card.pending">
        {`Reading ${indicator}`}
      </p>
    );
  const lines = linesOf(row.data.source!);
  return (
    <div className="stock-source" data-eid="stock.card.source">
      <pre tabIndex={0} role="region" aria-label={`${row.data.title}: its source`}>
        {lines.map((line, i) => (
          <code key={i} className={line.trimStart().startsWith("//") ? "stock-source-note" : undefined}>
            {line}
            {"\n"}
          </code>
        ))}
      </pre>
      <p className="stock-source-foot">
        {row.data.indicator ? `✓ kernel-checked · ${lines.length} lines` : `${row.data.about || "Did not compile."} · ${lines.length} lines`}
      </p>
    </div>
  );
}
