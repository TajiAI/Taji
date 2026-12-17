// The context-menu rows, shared by the plot, axis, plus and drawing menus (`gesture.css` `.ctxmenu`).
import { Menu } from "@base-ui/react/menu";
import { Check, ChevronRight, Trash2 } from "lucide-react";
import type { ReactElement, ReactNode } from "react";
import { keysOf, keyText, useKeymap } from "../shell/keymap";
import type { ShortcutId } from "../shell/shortcuts";
import Float from "../ui/Float";

/** A row: an icon cell (a check when `on`, else its 28px glyph), the words, a key hint (`keys` names a shortcut row, `hint` is literal text); `title` is its tip, a disabled row's reason. */
export function Item({
  on = false,
  icon: Icon,
  keys,
  hint,
  eid,
  disabled,
  title,
  onClick,
  children,
}: {
  on?: boolean;
  icon?: (props: { size?: number }) => ReactElement;
  keys?: ShortcutId;
  hint?: string;
  eid?: string;
  disabled?: boolean;
  title?: string;
  onClick: () => void;
  children: ReactNode;
}) {
  useKeymap();
  const chord = keys ? keysOf(keys) : hint;
  return (
    <Menu.Item className="ctx" data-eid={eid} disabled={disabled} data-tip={title} onClick={onClick}>
      <span className="ic">{on ? <Check size={20} strokeWidth={1.5} /> : Icon && <Icon />}</span>
      <span className="lb">{children}</span>
      {chord && <span className="kb">{keyText(chord)}</span>}
    </Menu.Item>
  );
}

/** A saved template's row: a click applies it; its trash, or Delete or Backspace on the row, removes it and the menu stays. */
export function Template({ name, onApply, onRemove }: { name: string; onApply: () => void; onRemove: () => void }) {
  return (
    <Menu.Item
      className="ctx fb-template"
      aria-label={name}
      onKeyDown={(event) => {
        if (event.key !== "Delete" && event.key !== "Backspace") return;
        event.preventDefault();
        onRemove();
      }}
      onClick={onApply}
    >
      <span className="ic" />
      <span className="lb">{name}</span>
      <button type="button" className="fb-drop" tabIndex={-1} aria-label={`Remove template ${name}`} data-tip="Remove" onClick={(event) => (event.stopPropagation(), onRemove())}>
        <Trash2 size={14} strokeWidth={1.75} />
      </button>
    </Menu.Item>
  );
}

/** A submenu row and its box, opening to `side` of the row. */
export function Sub({ name, eid, icon: Icon, side = "left", children }: { name: string; eid: string; icon?: (props: { size?: number }) => ReactElement; side?: "left" | "right"; children: ReactNode }) {
  return (
    <Menu.SubmenuRoot>
      <Menu.SubmenuTrigger className="ctx" data-eid={eid}>
        <span className="ic">{Icon && <Icon />}</span>
        <span className="lb">{name}</span>
        <ChevronRight size={18} strokeWidth={1.5} />
      </Menu.SubmenuTrigger>
      <Menu.Portal>
        <Menu.Positioner className="presets-layer" side={side} align="start">
          <Menu.Popup className="ctxmenu" data-eid={`${eid}.menu`} render={(props) => <Float {...props} />}>
            <div className="ctxbox">{children}</div>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.SubmenuRoot>
  );
}

export const Sep = () => (
  <Menu.Separator className="ctxsep">
    <i />
  </Menu.Separator>
);
