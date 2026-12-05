// A centred confirm: Base UI's AlertDialog on `Float` over a scrim, fading in within `--dur-2` and never growing out of
// its trigger (`Pop.tsx` is the look for what hangs from one). Escape closes it, an outside press does not; give the safe
// button to `Popup`'s `initialFocus`. Plain, it is macOS's alert, `Icon` (Taji's mark) over its lines over a column of pills; a `confirm` popup
// (`trade/confirm.css`) is the inline form, its acts in a row. Every act in either is an `Act` (`Close` wears its class).
import { AlertDialog } from "@base-ui/react/alert-dialog";
import type { ComponentProps } from "react";
import Mark from "../shell/Mark";
import { actClass, type ActVariant } from "./Act";
import Float from "./Float";
import { useLayer } from "./Sheet";
import "./alert.css";

type Classed<P> = Omit<P, "className"> & { className?: string };
const classes = (base: string, extra?: string) => (extra ? `${base} ${extra}` : base);

function Popup({ className, children, ...popup }: Classed<Omit<AlertDialog.Popup.Props, "render">>) {
  return (
    <AlertDialog.Portal container={useLayer()}>
      <AlertDialog.Backdrop className="tb-alert-scrim" />
      <AlertDialog.Viewport className="tb-alert-view">
        <AlertDialog.Popup {...popup} className={classes("tb-alert", className)} render={(props) => <Float {...props} corner="--r-alert" />}>
          {children}
        </AlertDialog.Popup>
      </AlertDialog.Viewport>
    </AlertDialog.Portal>
  );
}

function Icon() {
  return (
    <span className="tb-alert__icon">
      <Mark size={44} />
    </span>
  );
}

function Title({ className, ...title }: Classed<AlertDialog.Title.Props>) {
  return <AlertDialog.Title {...title} className={classes("tb-alert__title", className)} />;
}

function Description({ className, ...description }: Classed<AlertDialog.Description.Props>) {
  return <AlertDialog.Description {...description} className={classes("tb-alert__description", className)} />;
}

function Actions({ className, ...actions }: ComponentProps<"div">) {
  return <div {...actions} className={classes("tb-alert__actions", className)} />;
}

function Close({ variant, className, ...close }: Classed<Omit<AlertDialog.Close.Props, "render">> & { variant?: ActVariant }) {
  return <AlertDialog.Close {...close} className={actClass(variant, className)} render={<button type="button" />} />;
}

export const Alert = { Root: AlertDialog.Root, Popup, Icon, Title, Description, Actions, Close };
