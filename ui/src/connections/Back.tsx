// A page's Back: the provider pages', Compare's, the vault's and the recorder's.
import { ArrowLeft } from "lucide-react";

export function Back({ onBack, eid }: { onBack: () => void; eid: string }) {
  return (
    <button type="button" className="pback" data-eid={eid} onClick={onBack}>
      <ArrowLeft size={16} strokeWidth={1.75} />
      Back
    </button>
  );
}
