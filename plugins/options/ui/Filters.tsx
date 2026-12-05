// The pane's filter buttons and their popovers' parts, shared by the Strategy finder, Volatility and Volume: each a
// 34px button opening its popover.
import { Popover } from "@base-ui/react/popover";
import { ChevronLeft, CircleHelp, SlidersHorizontal } from "lucide-react";
import type { ReactNode } from "react";
import Float from "@taji/kit/ui/Float";
import { Updown } from "@taji/kit/ui/Select";

/** A filter's button and popover: `label` grey, `value` the pick's words (absent, the label alone stays grey). */
export function Filter({ eid, label, value, tip, icon, wide, children, open, onOpen }: { eid: string; label: string | null; value: string | null; tip?: string; icon?: ReactNode; wide?: boolean; children: ReactNode; open: boolean; onOpen: (open: boolean) => void }) {
  return (
    <Popover.Root open={open} onOpenChange={onOpen}>
      <Popover.Trigger className="select ox-filter" data-eid={`options.${eid}`} data-set={value !== null || undefined} data-tip={open ? undefined : tip} data-tip-side="bottom">
        {icon}
        {label && <span className="ox-l">{label}</span>}
        {value !== null && <span className="select-v">{value}</span>}
        <Updown />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
          <Popover.Popup className={wide ? "ox-pop fx-pop" : "ox-pop"} data-eid={`options.pop.${eid}`} render={(props) => <Float {...props} />}>
            {children}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** A popover's title: ‹ Back on a sub-page, `help` a `?` after the words. */
export function Title({ children, help, onBack }: { children: ReactNode; help?: string; onBack?: () => void }) {
  return (
    <div className="ox-pop-title">
      {onBack && (
        <button type="button" className="ox-icon" aria-label="Back" data-tip="Back" onClick={onBack}>
          <ChevronLeft size={16} strokeWidth={1.75} />
        </button>
      )}
      <span>{children}</span>
      {help && (
        <button type="button" className="fx-help" aria-label={help} data-tip={help} data-tip-side="top">
          <CircleHelp size={16} strokeWidth={1.75} />
        </button>
      )}
    </div>
  );
}

/** A one-of-N row, `sub` its caption under the words. */
export const Item = ({ on, children, sub, onClick, eid }: { on: boolean; children: ReactNode; sub?: string; onClick: () => void; eid?: string }) => (
  <button type="button" aria-current={on || undefined} className={sub ? "ox-item fx-two" : "ox-item"} data-eid={eid} onClick={onClick}>
    {sub ? <span>{children}</span> : children}
    {sub && <span className="fx-sub">{sub}</span>}
  </button>
);

export const Manual = ({ children = "Manual setup…", onClick }: { children?: ReactNode; onClick: () => void }) => (
  <>
    <hr className="ox-rule" />
    <button type="button" className="ox-item ox-manual" onClick={onClick}>
      <SlidersHorizontal size={16} strokeWidth={1.75} />
      {children}
    </button>
  </>
);

export const Check =({ on, children, onChange }: { on: boolean; children: ReactNode; onChange: () => void }) => (
  <label className="ox-check">
    <input type="checkbox" checked={on} onChange={onChange} />
    {children}
  </label>
);
