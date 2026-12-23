// A page's foot: whose its figures are, on a line of its own so no row of the head or the body gives way to it.
import { SourceMark } from "@taji/plugin";
import "./foot.css";

/** `by` who served what the page draws (`providersOf`), `product` the read its list picks for; nothing where none is named. */
export default function Foot({ eid, product, item, by }: { eid: string; product: string; item?: string; by: string[] }) {
  if (!by.length) return null;
  return (
    <div className="ref-foot">
      <SourceMark eid={eid} product={product} item={item} by={by} />
    </div>
  );
}
