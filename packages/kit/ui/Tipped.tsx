// Words that say more of themselves: `tip` on hover, on focus and at a tap (`shell/Tip.tsx`), and to a screen reader at once; with none, the words alone.
import type { ReactNode } from "react";

export default function Tipped({ tip, children }: { tip?: string; children: ReactNode }) {
  if (!tip) return children;
  return (
    <span tabIndex={0} data-tip={tip} data-tip-tap aria-description={tip}>
      {children}
    </span>
  );
}
