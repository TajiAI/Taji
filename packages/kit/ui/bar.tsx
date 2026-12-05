// What the frame's bars and their menus share: a bar's items, arrow-key focus along a tab row, a menu row's own
// control, the dividers.
import { Menu } from "@base-ui/react/menu";
import { Toolbar } from "@base-ui/react/toolbar";
import type { KeyboardEvent, ReactNode, Ref, SyntheticEvent } from "react";

/**
 * A control on a bar (a `Toolbar.Root`, one Tab stop whose arrow keys move along its items); a popup's trigger goes in
 * `render`. Disabled stays native `disabled`, out of the arrows' reach.
 */
export const Item = (props: Toolbar.Button.Props & { ref?: Ref<HTMLButtonElement> }) => <Toolbar.Button focusableWhenDisabled={false} {...props} />;

/** Arrow keys move focus among `selector`'s matches inside the bar, wrapping: ←/→ on a row, ↑/↓ on a column. */
export function walk(event: KeyboardEvent<HTMLElement>, selector: string, axis: "x" | "y") {
  const [back, next] = axis === "x" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
  if (event.key !== back && event.key !== next) return;
  const items = [...event.currentTarget.querySelectorAll<HTMLElement>(selector)];
  const at = items.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  event.preventDefault();
  items[(at + (event.key === next ? 1 : -1) + items.length) % items.length]!.focus();
}

/** A control inside a menu row: its press is its own, never the row's pick. */
export const own = (event: SyntheticEvent) => {
  event.stopPropagation();
  event.preventDefault();
};

/** A menu row of a pick and its acts (`Menu.Item`s). They are siblings, since a menu item holds no other control; the acts
 *  lie over the pick's end (`.tb-acts`, 54px reserved there). */
export const ActRow = ({ pick, children }: { pick: ReactNode; children: ReactNode }) => (
  <div className="tb-row">
    {pick}
    <span className="tb-acts">{children}</span>
  </div>
);

/** A menu's divider: a 1px line in a 13px slot. */
export const Gap = () => (
  <div className="tb-gap">
    <Menu.Separator className="tb-sep" />
  </div>
);

/** A menu row's on/off (`.lo-sw`: `lo-track`, `lo-thumb`); the row is the control. */
export const RowSwitch = ({ on, end }: { on: boolean; end?: boolean }) => (
  <span className={end ? "pm-end lo-sw" : "lo-sw"} data-on={on} aria-hidden="true">
    <span className="lo-track">
      <span className="lo-thumb" />
    </span>
  </span>
);

/** A bar's group separator: a 9px spacer between groups. */
export const Div = () => <span className="tb-divw" aria-hidden="true" />;
