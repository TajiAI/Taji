// A row a takeaway fact can point at: `{pane, row}` rings the pane's `[data-row]` (`ui/src/agent/takeaway/anchor.ts`). It takes no
// other attribute: a price level is the kernel's to anchor, on a chart's axis.
import type { ReactNode } from "react";
import "./view.css";

export type TakeawayRowProps = {
  /** The name a fact's `row` gives, one to a pane; a fact takes at most 40 characters. */
  row: string;
  className?: string;
  children?: ReactNode;
};

export default function TakeawayRow({ row, className, children }: TakeawayRowProps) {
  return (
    <div className={["vw-row", className].filter(Boolean).join(" ")} data-row={row}>
      {children}
    </div>
  );
}
