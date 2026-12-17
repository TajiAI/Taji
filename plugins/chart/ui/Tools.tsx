// The drawing strip's parts: 44×38 buttons, the active one boxed, and a button's menu opening to the strip's right on
// Taji glass, its sections titled and each row's hotkey at its end. A tool is a mode that drops back after one use, not
// a value that stays picked, so this is a toolbar of pressed buttons, not a Seg.
import type { KeyboardEvent, ReactNode, Ref } from "react";
import { Menu } from "@base-ui/react/menu";
import { Toolbar } from "@base-ui/react/toolbar";
import type { BaseUIEvent } from "@base-ui/react/types";
import { keyLabel, tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import type { ShortcutId } from "@taji/kit/shell/shortcuts";
import { Star, StarOn } from "@taji/kit/shell/tbglyphs";
import type { Glyph } from "@taji/kit/ui/glyphs";
import { MenuPop } from "@taji/kit/ui/Pop";
import "./tools.css";
import { Item, own, RowSwitch } from "@taji/kit/ui/bar";

/**
 * One menu row: a tool or an act; `checked` marks the one in use; a `toggle` row is a setting with its switch at the
 * end; `onStar` puts the favourite star at a tool row's end, `starred` filling it; `why` disables the row, its reason
 * the row's tooltip.
 */
export type FlyRow = { id: string; name: string; icon?: Glyph; keys?: ShortcutId; checked?: boolean; toggle?: boolean; starred?: boolean; why?: string; onStar?: () => void; onPick: () => void };
export type FlySection = { title?: string; rows: FlyRow[] };
/** A strip button, its hotkey in its tooltip. */
export type Main = { name: string; icon: Glyph; pressed: boolean; onClick: () => void; keys?: ShortcutId };

export function StripButton({ eid, main }: { eid: string; main: Main }) {
  useKeymap();
  const Icon = main.icon;
  return (
    <Item className="tl-main" data-eid={eid} aria-label={main.name} data-tip={main.name} data-tip-side="right" {...(main.keys && tipKeys(main.keys))} aria-pressed={main.pressed} onClick={main.onClick}>
      <Icon />
    </Item>
  );
}

/** ↑/↓ on a menu's button walk the strip, as on its other buttons, rather than open the menu (Enter, Space, a press). */
const alongStrip = (event: BaseUIEvent<KeyboardEvent<HTMLButtonElement>>) => {
  if (event.key === "ArrowDown" || event.key === "ArrowUp") event.preventBaseUIHandler();
};

/** A strip button and the menu it opens to the strip's right, scrolling past the window's height. */
export function StripMenu({ ref, eid, name, icon: Icon, sections }: { ref?: Ref<HTMLButtonElement>; eid: string; name: string; icon: Glyph; sections: FlySection[] }) {
  return (
    <Menu.Root>
      <Item ref={ref} render={<Menu.Trigger />} className="tl-main" data-eid={eid} aria-label={name} data-tip={name} data-tip-side="right" onKeyDown={alongStrip}>
        <Icon />
      </Item>
      <MenuPop side="right" align="start" className="tb-list tl-menu" data-eid={`${eid}.menu`}>
        <div className="tb-scroll">
          {sections.map((section, at) => (
            <Section key={section.title ?? at} section={section} rule={at > 0} />
          ))}
        </div>
      </MenuPop>
    </Menu.Root>
  );
}

/** A row with a star is named apart from the star's own label, its hotkey included as it shows. */
function Section({ section, rule }: { section: FlySection; rule: boolean }) {
  useKeymap();
  const rows = section.rows.map(({ id, name, icon: Icon, keys, checked, toggle, starred, why, onStar, onPick }) =>
    toggle ? (
      <Menu.Item key={id} className="tl-item tl-toggle" role="menuitemcheckbox" aria-checked={checked === true} aria-keyshortcuts={keys && tipKeys(keys)["aria-keyshortcuts"]} closeOnClick={false} onClick={onPick}>
        <span className="tl-name">{name}</span>
        {keys && <span className="tl-key">{keyLabel(keys)}</span>}
        <RowSwitch on={checked === true} />
      </Menu.Item>
    ) : (
      <Menu.Item key={id} className="tl-item" data-id={id} aria-label={onStar ? (keys ? `${name} ${keyLabel(keys)}` : name) : undefined} data-checked={checked || undefined} disabled={why !== undefined} data-tip={why} onClick={onPick}>
        {Icon && <Icon />}
        <span className="tl-name">{name}</span>
        {keys && <span className="tl-key">{keyLabel(keys)}</span>}
        {onStar && (
          <button
            type="button"
            className="tl-star"
            aria-label={starred ? "Remove from favorites" : "Add to favorites"}
            data-tip={starred ? "Remove from favorites" : "Add to favorites"}
            aria-pressed={starred === true}
            onPointerDown={own}
            onPointerUp={own}
            onClick={(event) => (own(event), onStar())}
          >
            {starred ? <StarOn size={24} /> : <Star size={24} />}
          </button>
        )}
      </Menu.Item>
    ),
  );
  return (
    <>
      {rule && <Menu.Separator className="tl-rule" />}
      {section.title ? (
        <Menu.Group>
          <Menu.GroupLabel className="tl-head">{section.title}</Menu.GroupLabel>
          {rows}
        </Menu.Group>
      ) : (
        rows
      )}
    </>
  );
}

/** The strip: a dock as tall as its buttons, ↑/↓ walking them; a `row` as wide as them, ←/→ walking them. */
export function Strip({ label, row = false, children }: { label: string; row?: boolean; children: ReactNode }) {
  return (
    <Toolbar.Root className="tl-dock" data-eid="strip" aria-label={label} orientation={row ? "horizontal" : "vertical"}>
      {children}
    </Toolbar.Root>
  );
}
