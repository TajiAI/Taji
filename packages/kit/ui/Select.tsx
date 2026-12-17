// Every dropdown's trigger is flat (the value left, its ⇅ right), drawn in CSS (`base.css` `.select`): a glass Button per
// dropdown would stand glass on the frame's glass and a filter per pill. A value picker is `Dropdown`, Base UI's Select
// with its list a `SelectPop`; an action menu or a filter popover keeps its `Float` and wears `.select` with `Updown`.
import { Select } from "@base-ui/react/select";
import { useRef, type ReactNode } from "react";
import { SelectItem, SelectPop } from "./Pop";

/** The dropdowns' ⇅: two chevrons on a 16px grid at whole and half pixels, sharp at 16px (`base.css` `.glass-ui-select__icon`). */
export const ARROWS = (
  <svg viewBox="0 0 16 16" aria-hidden="true">
    <path d="M4.5 6.5 8 3l3.5 3.5M4.5 9.5 8 13l3.5-3.5" />
  </svg>
);

export function Updown() {
  return <span className="glass-ui-select__icon">{ARROWS}</span>;
}

export type Option<V> = { value: V; label: ReactNode; disabled?: boolean; tip?: string; eid?: string };

/**
 * One value from a list: Base UI's Select, its list a `SelectPop` below the trigger marking the current value.
 * `listEid` names the list and `caption` titles it; `face` draws the trigger's value where the picked option's label is
 * not it; `children` the list where options alone are not it (groups), `options` still naming every value's label.
 */
export function Dropdown<V>({
  value,
  options,
  onValueChange,
  eid,
  listEid,
  label,
  tip,
  tipSide,
  disabled,
  className,
  caption,
  face,
  onOpenChange,
  children,
}: {
  value: V;
  options: Option<V>[];
  onValueChange: (value: V) => void;
  eid?: string;
  listEid?: string;
  label?: string;
  tip?: string;
  tipSide?: "top" | "bottom" | "left" | "right";
  disabled?: boolean;
  className?: string;
  caption?: string;
  face?: ReactNode;
  onOpenChange?: (open: boolean) => void;
  children?: ReactNode;
}) {
  const items =
    children ??
    options.map((one) => (
      <SelectItem key={String(one.value)} value={one.value} disabled={one.disabled} data-eid={one.eid} data-tip={one.tip}>
        {one.label}
      </SelectItem>
    ));
  // `options` is a new array each render: Base UI re-commits on a new `items`, so keep the last while values and labels hold.
  const last = useRef<{ value: V; label: ReactNode }[]>([]);
  if (last.current.length !== options.length || options.some((one, i) => !Object.is(one.value, last.current[i].value) || !Object.is(one.label, last.current[i].label))) {
    last.current = options.map((one) => ({ value: one.value, label: one.label }));
  }
  const listed = last.current;
  return (
    <Select.Root<V>
      value={value}
      onValueChange={(next) => next !== null && onValueChange(next as V)}
      items={listed}
      disabled={disabled}
      onOpenChange={onOpenChange}
    >
      <Select.Trigger className={className ? `select ${className}` : "select"} data-eid={eid} aria-label={label} data-tip={tip} data-tip-side={tipSide}>
        <Select.Value className="select-v">{face}</Select.Value>
        <Select.Icon className="glass-ui-select__icon">{ARROWS}</Select.Icon>
      </Select.Trigger>
      <SelectPop data-eid={listEid}>
        {caption ? (
          <Select.Group>
            <Select.GroupLabel className="tb-cap">{caption}</Select.GroupLabel>
            {items}
          </Select.Group>
        ) : (
          items
        )}
      </SelectPop>
    </Select.Root>
  );
}
