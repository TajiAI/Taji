// The pane's shared pieces: the underlying's button and its search, the DTE chip, a checkbox's box, a label/value list.
import { Check, Minus } from "lucide-react";
import { useCallback, useState, type ReactNode } from "react";
import { SymbolSearch } from "@taji/plugin/window";
import { textOf } from "@taji/kit/state/item";
import Logo from "@taji/kit/ui/Logo";
import { useScrollRegion } from "@taji/kit/ui/scrollRegion";
import { Updown } from "@taji/kit/ui/Select";

/** The underlying's button and the symbol search behind it. */
export function Underlying({ chart, underlying: item, onUnderlying, eid = "options.underlying" }: { chart: string | null; underlying: string; onUnderlying: (item: string) => void; eid?: string }) {
  const underlying = textOf(item);
  const [searching, setSearching] = useState(false);
  return (
    <>
      <button type="button" className="select ox-filter ox-under" data-eid={eid} data-tip="Underlying symbol" data-tip-side="bottom" onClick={() => setSearching(true)}>
        <Logo symbol={underlying} cls="equity" size={18} />
        <span className="select-v">{underlying}</span>
        <Updown />
      </button>
      <SymbolSearch
        chart={chart ?? ""}
        item={item}
        open={searching ? { key: "", n: 1 } : null}
        onClose={() => setSearching(false)}
        onPick={async (picked) => {
          onUnderlying(picked);
          setSearching(false);
          return { status: 200, body: null };
        }}
      />
    </>
  );
}

/** One side of the chain, its columns scrolled under the table's shared offset (`take` sets it as the side mounts), a
 *  keyboard stop named `label` while they overflow. */
export function Side({ side, label, take, order, children }: { side: "call" | "put"; label: string; take: (node: HTMLDivElement | null) => void; order?: number; children: ReactNode }) {
  const { ref, ...region } = useScrollRegion<HTMLDivElement>(label);
  const both = useCallback((node: HTMLDivElement | null) => (ref(node), take(node)), [ref, take]);
  return (
    <div className={`ox-sx ${side}`} ref={both} style={order === undefined ? undefined : { order }} {...region}>
      {children}
    </div>
  );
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
