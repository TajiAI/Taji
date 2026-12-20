// The one row of Connections' cards and the first run's Accounts step: a logo, the name over its sub line, chips, and one
// trailing act or state. With `onOpen` the whole row opens a page: a button spans it under the chips and the trailing
// act, which sit above it, so no button holds another; the button is described by the chips, the sub line and the trailing,
// and wears `tip` (the row's words whole), shown only while Connections' one-line row cuts them.
// `RowList` holds a card's rows as one tab stop that ↑/↓, Home and End rove.
import { useId, useLayoutEffect, useRef, type ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { useMarks } from "@taji/kit/book/AccountFace";
import Mark from "@taji/kit/shell/Mark";
import { rove } from "@taji/kit/shell/keys";
import "./page.css";

export type RowProps = {
  eid: string;
  logo: ReactNode;
  name: string;
  sub?: ReactNode;
  chips?: string[] | ReactNode;
  trailing: ReactNode;
  onOpen?: () => void;
  tip?: string;
};

export default function Row({ eid, logo, name, sub, chips, trailing, onOpen, tip }: RowProps) {
  const id = useId();
  const drawn = Array.isArray(chips)
    ? chips.map((chip, i) => (
        <span key={i} className={chip === "Live" ? "acc-chip live" : "acc-chip"}>
          {chip}
        </span>
      ))
    : chips;
  return (
    <div className="cx-row" data-eid={eid} data-open={onOpen ? "" : undefined}>
      {onOpen && (
        <button
          type="button"
          className="cx-open"
          data-eid={`${eid}.open`}
          aria-label={`Open ${name}`}
          data-tip={tip}
          data-tip-cut={tip && `${id}w`}
          aria-describedby={[drawn && `${id}c`, sub && `${id}s`, `${id}t`].filter(Boolean).join(" ")}
          onClick={onOpen}
        />
      )}
      <span className="cx-logo">{logo}</span>
      <span className="cx-what" id={`${id}w`}>
        <span className="cx-line">
          <span className="cx-name">{name}</span>
          {drawn && (
            <span className="cx-chips" id={`${id}c`}>
              {drawn}
            </span>
          )}
        </span>
        {sub && (
          <span className="cx-sub" id={`${id}s`}>
            {sub}
          </span>
        )}
      </span>
      <span className="cx-trail" id={`${id}t`}>
        {trailing}
      </span>
      {onOpen && <ChevronRight className="cx-chev" size={16} strokeWidth={1.75} aria-hidden />}
    </div>
  );
}

/** A provider's mark at the row's 20px, or Taji's where it has none. */
export function ProviderLogo({ provider }: { provider: string }) {
  const logo = useMarks()(provider);
  return logo ? <img src={logo.src} style={{ height: logo.height }} alt="" /> : <Mark size={20} />;
}

const CONTROLS = "button, a[href], input, select, textarea, [tabindex]";

/** A card's rows as one tab stop: the current row's open (its one act where it opens no page, a channel's) and, a Tab on,
 *  its acts; every other row's controls are -1. ↑/↓ step the stop a row, Home and End to the ends; focus landing in a row
 *  makes it the current one. Tab order is set on the DOM: rows' controls come and go with their state, so a mutation
 *  sets them again. */
export function RowList({ eid, children }: { eid?: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const list = ref.current!;
    /** Each control's own tab index, read before this list first sets it. */
    const own = new WeakMap<HTMLElement, number>();
    let at: HTMLElement | null = null;
    const rows = () => [...list.children].filter((one): one is HTMLElement => one instanceof HTMLElement && one.classList.contains("cx-row"));
    const controls = (row: HTMLElement) => [...row.querySelectorAll<HTMLElement>(CONTROLS)];
    const ownIndex = (el: HTMLElement) => {
      if (!own.has(el)) own.set(el, el.tabIndex);
      return own.get(el)!;
    };
    const stopOf = (row: HTMLElement) => row.querySelector<HTMLElement>(":scope > .cx-open") ?? controls(row).find((el) => ownIndex(el) >= 0) ?? null;
    const set = () => {
      const all = rows();
      if (!at || !all.includes(at)) at = all.find((row) => stopOf(row)) ?? null;
      for (const row of all)
        for (const el of controls(row)) {
          const tab = Math.min(ownIndex(el), row === at ? 0 : -1);
          if (el.tabIndex !== tab) el.tabIndex = tab;
        }
    };
    const rowOf = (target: EventTarget | null) => {
      const row = target instanceof Element ? target.closest(".cx-row") : null;
      return row instanceof HTMLElement && row.parentElement === list ? row : null;
    };
    const focused = (event: FocusEvent) => {
      const row = rowOf(event.target);
      if (row && row !== at) {
        at = row;
        set();
      }
    };
    const keyed = (event: KeyboardEvent) => {
      const row = rowOf(event.target);
      if (!row || event.defaultPrevented || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
      const all = rows().filter((one) => stopOf(one));
      const next = rove(event.key, all.indexOf(row), all.length);
      if (next === null) return;
      event.preventDefault();
      at = all[next]!;
      set();
      stopOf(at)?.focus();
    };
    set();
    const seen = new MutationObserver(set);
    seen.observe(list, { childList: true, subtree: true });
    list.addEventListener("focusin", focused);
    list.addEventListener("keydown", keyed);
    return () => {
      seen.disconnect();
      list.removeEventListener("focusin", focused);
      list.removeEventListener("keydown", keyed);
    };
  }, []);
  return (
    <div className="cx-rows" data-eid={eid} ref={ref}>
      {children}
    </div>
  );
}
