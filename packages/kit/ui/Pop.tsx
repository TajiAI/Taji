// The one pop-out look: Base UI's part on `Float` (class `tb-menu`), 4px below its trigger, flipping at the window's edge,
// fading in within `--dur-2` and never growing out of its trigger. Used inside that part's `Root`; inside an open sheet it
// portals into the sheet's dialog, as the page outside it is inert.
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { PreviewCard } from "@base-ui/react/preview-card";
import { Select } from "@base-ui/react/select";
import { Check } from "lucide-react";
import Float from "./Float";
import { useLayer } from "./Sheet";

type Placement = Pick<Menu.Positioner.Props, "side" | "align" | "anchor" | "collisionBoundary" | "collisionAvoidance">;
/** A menu's least distance from the window's edge, 8px unless named. */
type Padded = { collisionPadding?: number };
type Classed<P> = Omit<P, "className"> & { className?: string };
/** A list opens from inside sheets and dialogs too (`chart/sheet.css`). */
const OVER_SHEET = "presets-layer over-sheet";
const classes = (extra?: string) => ["tb-menu", extra].filter(Boolean).join(" ");

export function MenuPop({ side = "bottom", align = "start", anchor, collisionBoundary, collisionAvoidance, collisionPadding = 8, className, ...popup }: Placement & Padded & Classed<Menu.Popup.Props>) {
  return (
    <Menu.Portal container={useLayer()}>
      <Menu.Positioner className={OVER_SHEET} side={side} align={align} anchor={anchor} collisionBoundary={collisionBoundary} collisionAvoidance={collisionAvoidance} sideOffset={4} collisionPadding={collisionPadding}>
        <Menu.Popup {...popup} className={classes(className)} render={(props) => <Float {...props} />} />
      </Menu.Positioner>
    </Menu.Portal>
  );
}

export function PopoverPop({ side = "bottom", align = "start", anchor, collisionBoundary, collisionAvoidance, className, ...popup }: Placement & Classed<Popover.Popup.Props>) {
  return (
    <Popover.Portal container={useLayer()}>
      <Popover.Positioner className="presets-layer" side={side} align={align} anchor={anchor} collisionBoundary={collisionBoundary} collisionAvoidance={collisionAvoidance} sideOffset={4} collisionPadding={8}>
        <Popover.Popup {...popup} className={classes(className)} render={(props) => <Float {...props} />} />
      </Popover.Positioner>
    </Popover.Portal>
  );
}

export function PreviewPop({ side = "bottom", align = "start", anchor, collisionBoundary, collisionAvoidance, className, ...popup }: Placement & Classed<PreviewCard.Popup.Props>) {
  return (
    <PreviewCard.Portal container={useLayer()}>
      <PreviewCard.Positioner className="presets-layer" side={side} align={align} anchor={anchor} collisionBoundary={collisionBoundary} collisionAvoidance={collisionAvoidance} sideOffset={4} collisionPadding={8}>
        <PreviewCard.Popup {...popup} className={classes(className)} render={(props) => <Float {...props} />} />
      </PreviewCard.Positioner>
    </PreviewCard.Portal>
  );
}

export function SelectPop({ side = "bottom", align = "start", anchor, collisionBoundary, collisionAvoidance, className, ...popup }: Placement & Classed<Select.Popup.Props>) {
  return (
    <Select.Portal container={useLayer()}>
      <Select.Positioner className={OVER_SHEET} side={side} align={align} anchor={anchor} collisionBoundary={collisionBoundary} collisionAvoidance={collisionAvoidance} sideOffset={4} collisionPadding={8} alignItemWithTrigger={false}>
        <Select.Popup {...popup} className={classes(className ? `tb-select ${className}` : "tb-select")} render={(props) => <Float {...props} />} />
      </Select.Positioner>
    </Select.Portal>
  );
}

/** A `SelectPop` row: the current value marked `data-checked` with a tick (Base UI's own mark is `data-selected`). */
export function SelectItem({ className, ...item }: Classed<Select.Item.Props>) {
  return (
    <Select.Item
      {...item}
      className={className ? `tb-item tb-item--check ${className}` : "tb-item tb-item--check"}
      render={(props, state) => (
        <div {...props} data-checked={state.selected ? "" : undefined}>
          <span className="tb-check" data-unchecked={state.selected ? undefined : ""}>
            <Check size={14} strokeWidth={1.75} aria-hidden />
          </span>
          {props.children}
        </div>
      )}
    />
  );
}
