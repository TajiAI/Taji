// The one row of Connections' cards and the first run's Accounts step: a logo, the name over its sub line, chips, and one
// trailing act or state. With `onOpen` the whole row opens a page: a button spans it under the trailing act, which sits
// above it, so no button holds another.
import type { ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { markOf } from "@taji/kit/book/AccountFace";
import Mark from "@taji/kit/shell/Mark";
import "./page.css";

export type RowProps = {
  eid: string;
  logo: ReactNode;
  name: string;
  sub?: ReactNode;
  chips?: string[] | ReactNode;
  trailing: ReactNode;
  onOpen?: () => void;
};

export default function Row({ eid, logo, name, sub, chips, trailing, onOpen }: RowProps) {
  const drawn = Array.isArray(chips)
    ? chips.map((chip, i) => (
        <span key={i} className={chip === "Live" ? "acc-chip live" : "acc-chip"}>
          {chip}
        </span>
      ))
    : chips;
  return (
    <div className="cx-row" data-eid={eid} data-open={onOpen ? "" : undefined}>
      {onOpen && <button type="button" className="cx-open" data-eid={`${eid}.open`} aria-label={`Open ${name}`} onClick={onOpen} />}
      <span className="cx-logo">{logo}</span>
      <span className="cx-what">
        <span className="cx-line">
          <span className="cx-name">{name}</span>
          {drawn && <span className="cx-chips">{drawn}</span>}
        </span>
        {sub && <span className="cx-sub">{sub}</span>}
      </span>
      <span className="cx-trail">{trailing}</span>
      {onOpen && <ChevronRight className="cx-chev" size={16} strokeWidth={1.75} aria-hidden />}
    </div>
  );
}

/** A provider's mark at the row's 20px, or Taji's where it has none. */
export function ProviderLogo({ provider }: { provider: string }) {
  const logo = markOf(provider);
  return logo ? <img src={logo.src} style={{ height: logo.height }} alt="" /> : <Mark size={20} />;
}
