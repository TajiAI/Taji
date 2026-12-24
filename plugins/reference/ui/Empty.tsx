// A Financials tab with nothing to draw says why nothing serves it, and stays empty while the symbol is still being named:
// a fund has no such tab.
import type { ComponentProps } from "react";
import { Unserved, useDetails } from "@taji/plugin";

export default function Empty({ item, ...why }: { item: string } & ComponentProps<typeof Unserved>) {
  return useDetails(item).pending ? null : <Unserved {...why} />;
}
