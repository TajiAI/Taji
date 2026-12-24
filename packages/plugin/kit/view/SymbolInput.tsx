// A symbol as a field: its ticker, on a button that opens Taji's symbol search, which finds the item where a typed ticker would leave its class to a guess.
import { useId, useLayoutEffect, useRef } from "react";
import { Updown } from "@taji/kit/ui/Select";
import "@taji/kit/ui/view/view.css";
import { pickSymbol, sayRefused, textOf } from "../../index";

/** `value` is an item (`equity:NVDA`). A search dismissed, or the same item picked again, changes nothing. */
export function SymbolInput({ label, value, onValueChange, eid }: { label: string; value: string; onValueChange: (item: string) => void; eid?: string }) {
  const id = useId();
  // The search stays open while the view under it is redrawn: a pick is told to the latest.
  const now = useRef({ value, onValueChange });
  useLayoutEffect(() => {
    now.current = { value, onValueChange };
  });
  const pick = async () => {
    try {
      const item = await pickSymbol();
      if (item !== null && item !== now.current.value) now.current.onValueChange(item);
    } catch (refused) {
      sayRefused(refused instanceof Error ? refused.message : String(refused));
    }
  };
  return (
    <div className="vw-field">
      <div className="vw-label">
        <label id={`${id}-label`} htmlFor={id}>
          {label}
        </label>
      </div>
      <div className="vw-number">
        <button type="button" id={id} className="select" data-eid={eid} aria-haspopup="dialog" aria-labelledby={`${id}-label ${id}-value`} onClick={() => void pick()}>
          <span id={`${id}-value`} className="select-v">
            {textOf(value)}
          </span>
          <Updown />
        </button>
      </div>
    </div>
  );
}
