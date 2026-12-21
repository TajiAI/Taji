// The one pop-out look: Base UI's part on `Float` (class `tb-menu`), 4px below its trigger, flipping at the window's edge,
// fading in within `--dur-2` and never growing out of its trigger. Used inside that part's `Root`; inside an open sheet it
// portals into the sheet's dialog, as the page outside it is inert. And `PopoverTrigger`, a popover's trigger.
import { Menu } from "@base-ui/react/menu";
import { Popover as Parts } from "@base-ui/react/popover";
import { PreviewCard } from "@base-ui/react/preview-card";
import { Select } from "@base-ui/react/select";
import { Check } from "lucide-react";
import { useRef } from "react";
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

/** Every popover's trigger: it opens (or shuts) on the primary button's press, as Base UI's Menu and Select do, where its
 *  own waits for the click. A press that trades, deletes or confirms keeps `Popover.Trigger`, so it can be dragged off. */
export function PopoverTrigger({ onMouseDown, onClick, ...trigger }: Parts.Trigger.Props) {
  /** A press whose own click is still to come. */
  const pressed = useRef(false);
  /** The click the press sent, not the one that ends it. */
  const sent = useRef(false);
  return (
    <Parts.Trigger
      {...trigger}
      // The mouse event, not the pointer's: a touch sends it once it is a tap, never a scroll.
      onMouseDown={(event) => {
        onMouseDown?.(event);
        if (event.button !== 0 || event.defaultPrevented) return;
        const { currentTarget: button, nativeEvent } = event;
        const click = new MouseEvent("click", nativeEvent);
        pressed.current = true;
        // A frame on, once the press has moved the focus, which would else leave the popup it had just entered.
        requestAnimationFrame(() => {
          sent.current = true;
          button.dispatchEvent(click);
          sent.current = false;
        });
      }}
      onClick={(event) => {
        // `detail` 0 is the keyboard's click, which no press comes before.
        if (pressed.current && !sent.current && event.detail > 0) {
          pressed.current = false;
          event.preventBaseUIHandler();
          event.stopPropagation();
          return;
        }
        onClick?.(event);
      }}
    />
  );
}

/** Base UI's parts, its trigger opening on the press: a plugin's popover (`@taji/plugin/kit`). */
export const Popover = { ...Parts, Trigger: PopoverTrigger };

export function PopoverPop({ side = "bottom", align = "start", anchor, collisionBoundary, collisionAvoidance, className, ...popup }: Placement & Classed<Parts.Popup.Props>) {
  return (
    <Parts.Portal container={useLayer()}>
      <Parts.Positioner className="presets-layer" side={side} align={align} anchor={anchor} collisionBoundary={collisionBoundary} collisionAvoidance={collisionAvoidance} sideOffset={4} collisionPadding={8}>
        <Parts.Popup {...popup} className={classes(className)} render={(props) => <Float {...props} />} />
      </Parts.Positioner>
    </Parts.Portal>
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
