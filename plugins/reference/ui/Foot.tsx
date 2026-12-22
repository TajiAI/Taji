// A page's foot: whose its figures are, on a line of its own so no row of the head or the body gives way to it.
import { SourceMark, type RowsBody } from "@taji/plugin";
import { providersOf } from "@taji/kit/filings/rows";
import "./foot.css";

/** `answer` the read the page draws; nothing before it, or where it names no provider. */
export default function Foot({ eid, product, item, answer }: { eid: string; product: string; item?: string; answer: Partial<RowsBody> | undefined }) {
  const by = providersOf(answer);
  if (!by.length) return null;
  return (
    <div className="ref-foot">
      <SourceMark eid={eid} product={product} item={item} by={by} />
    </div>
  );
}
