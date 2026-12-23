// A Financials tab with nothing to draw says why nothing serves it, and stays empty while the symbol is still being named:
// a fund has no such tab.
import type { ComponentProps } from "react";
import { symbolsWord } from "@taji/kit/state/item";
import { Unserved, useProduct, type DetailsRow } from "@taji/plugin";

export default function Empty({ item, ...why }: { item: string } & ComponentProps<typeof Unserved>) {
  return useProduct<DetailsRow | null>("details", symbolsWord(item)).pending ? null : <Unserved {...why} />;
}
