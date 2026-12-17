// An icon-only act: liquikit's `clear` `icon` `small` Button, its 16px icon at stroke
// 1.75, its word the `aria-label` and the window's tooltip (`data-tip`, `shell/Tip.tsx`). `Close` is a dialog's.
import { Dialog } from "@base-ui/react/dialog";
import { X, type LucideIcon } from "lucide-react";
import { Button, type ButtonProps } from "../liquikit/button";

type Props = Omit<ButtonProps, "children" | "variant" | "icon" | "size" | "aria-label"> & { label: string; eid: string; icon: LucideIcon; tip?: string };

/** `tip` is the words on hover where they differ from the name: a disabled act's reason. */
export default function IconAct({ label, eid, icon: Icon, tip, ...rest }: Props) {
  return (
    <Button variant="clear" icon size="small" aria-label={label} data-tip={tip ?? label} data-eid={eid} {...rest}>
      <Icon size={16} strokeWidth={1.75} aria-hidden="true" />
    </Button>
  );
}

export const Close = ({ eid, label = "Close", className }: { eid: string; label?: string; className?: string }) => (
  <Dialog.Close render={<Button variant="clear" icon size="small" className={className} />} aria-label={label} data-tip={label} data-eid={eid}>
    <X size={16} strokeWidth={1.75} aria-hidden="true" />
  </Dialog.Close>
);
