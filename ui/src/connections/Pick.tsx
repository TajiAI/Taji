// A one-of-N pick on a page: its word and a ChevronsUpDown cue as the trigger, a `MenuPop` of radio rows below it (a
// tick on the current one), each option with its caption on a second line. A pick inside a pickable row picks itself,
// not the row (the menu is portalled, but React still bubbles its clicks to the row).
import { Menu } from "@base-ui/react/menu";
import { Check, ChevronsUpDown } from "lucide-react";
import { MenuPop } from "@taji/kit/ui/Pop";

export type Option<T extends string> = { id: T; label: string; caption?: string };

export default function Pick<T extends string>({ options, value, label, eid, onPick }: { options: readonly Option<T>[]; value: T; label: string; eid: string; onPick: (next: T) => void }) {
  const now = options.find((one) => one.id === value) ?? options[0]!;
  return (
    <span className="pick" onClick={(event) => event.stopPropagation()}>
      <Menu.Root>
        <Menu.Trigger className="pick-word" data-eid={eid} aria-label={`${label}: ${now.label}`}>
          {now.label}
          <ChevronsUpDown size={12} strokeWidth={1.75} aria-hidden />
        </Menu.Trigger>
        <MenuPop data-eid={`${eid}.menu`}>
          <Menu.RadioGroup value={value} onValueChange={(next: T) => next !== value && onPick(next)}>
            {options.map((one) => (
              <Menu.RadioItem key={one.id} className="tb-item tb-item--check pick-item" value={one.id} closeOnClick data-eid={`${eid}.${one.id}`}>
                <Menu.RadioItemIndicator className="tb-check" keepMounted>
                  <Check size={16} strokeWidth={1.75} aria-hidden />
                </Menu.RadioItemIndicator>
                <span className="pick-text">
                  <span>{one.label}</span>
                  {one.caption && <span className="pick-cap">{one.caption}</span>}
                </span>
              </Menu.RadioItem>
            ))}
          </Menu.RadioGroup>
        </MenuPop>
      </Menu.Root>
    </span>
  );
}
