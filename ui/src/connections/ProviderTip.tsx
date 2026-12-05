// A provider's tip, on the list and over its matrix head: a `PreviewPop` opened by hover (500 ms) or keyboard focus.
import { PreviewCard } from "@base-ui/react/preview-card";
import { type ReactElement } from "react";
import { PreviewPop } from "@taji/kit/ui/Pop";

// `align="start"` sets the tip under a name at the left of its card, so it never hangs past the card's edge.
export default function ProviderTip({ label, lines, side = "right", align, children }: { label: string; lines: string[]; side?: "right" | "bottom"; align?: "start"; children: ReactElement }) {
  return (
    <PreviewCard.Root>
      <PreviewCard.Trigger delay={500} tabIndex={0} render={children} />
      <PreviewPop side={side} align={align} className="prov-tip" data-eid="prov.tip">
        <span className="prov-tip-title">{label}</span>
        {lines.map((line) => (
          <span key={line}>
            {line}
          </span>
        ))}
      </PreviewPop>
    </PreviewCard.Root>
  );
}
