// The pane's shared pieces: the underlying's button and its search, the DTE chip, a checkbox's box, a label/value list.
import { pickSymbol, textOf } from "@taji/plugin";
import { Check, Minus } from "@taji/plugin/kit";
import { UnderlyingButton } from "./chain";

/** The underlying's button: it opens the symbol search, and a pick is the new underlying. */
export function Underlying({ underlying: item, onUnderlying, eid = "options.underlying" }: { underlying: string; onUnderlying: (item: string) => void; eid?: string }) {
  return <UnderlyingButton underlying={textOf(item)} eid={eid} onClick={() => searchUnderlying(onUnderlying)} />;
}

/** The symbol search: a pick is the new underlying. */
export function searchUnderlying(onUnderlying: (item: string) => void): void {
  void pickSymbol().then((picked) => picked && onUnderlying(picked));
}

/** A DTE chip: red to 5 days, grey past. */
export function Dte({ dte }: { dte: number }) {
  return <span className={`ox-dte${dte <= 5 ? " near" : " grey"}`}>{dte} DTE</span>;
}

/** A checkbox's drawn box, ticked on, a dash for some. */
export function Box({ state }: { state: "on" | "off" | "some" }) {
  return (
    <i className="ox-box" data-state={state}>
      {state === "on" && <Check size={14} strokeWidth={1.75} />}
      {state === "some" && <Minus size={14} strokeWidth={1.75} />}
    </i>
  );
}

/** A titled list of label and value rows, `ruled` closed by a line. */
export function DetailRows({ heading, items, ruled }: { heading?: string; items: [string, string][]; ruled?: boolean }) {
  return (
    <div className={ruled ? "fx-group" : undefined}>
      {heading && <div className="ox-dtitle">{heading}</div>}
      {items.map(([name, value]) => (
        <div key={name} className="ox-drow">
          <span>{name}</span>
          <b>{value}</b>
        </div>
      ))}
    </div>
  );
}
