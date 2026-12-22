// A Financials tab with nothing to draw: a fund files no statements, which is all it says of one; any other symbol's says why
// nothing serves it. Empty while the symbol is still being named.
import type { ComponentProps } from "react";
import { isFund } from "@taji/kit/advanced/rows";
import { symbolsWord, textOf } from "@taji/kit/state/item";
import { Unserved, useProduct, type DetailsRow } from "@taji/plugin";

export default function Empty({ item, ...why }: { item: string } & ComponentProps<typeof Unserved>) {
  const about = useProduct<DetailsRow | null>("details", symbolsWord(item));
  if (about.pending) return null;
  if (!isFund(about.data?.kind)) return <Unserved {...why} />;
  return (
    <div className="unserved" data-eid={why.eid}>
      <p className="unserved-head">{textOf(item)} is a fund. Funds file no financial statements.</p>
    </div>
  );
}
