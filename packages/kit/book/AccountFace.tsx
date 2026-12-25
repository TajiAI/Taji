// An account as the window names it wherever one is named: its brokerage's mark (the mark its plugin declares, by the
// row's `brokerage` word, scaled to the size by the mark's `optical`), then its name and the number's tail. The sim row has
// no brokerage: it wears Taji's own mark. A brokerage whose plugin declares no mark shows its initial, never another's mark.
import { Route } from "lucide-react";
import type React from "react";
import { provider, useProviders } from "../link/forms";
import Mark from "../shell/Mark";
import "./account.css";

/** The mark a provider or brokerage row wears, by its wire key: its plugin row's declared mark at a 20px row's height
 *  times its `optical`; none where its plugin declares none, or until the `plugins` node arrives. */
function markOf(key: string): { src: string; height: number } | undefined {
  const mark = provider(key)?.mark;
  return mark ? { src: mark.src, height: 20 * (mark.optical ?? 1) } : undefined;
}

/** `markOf`, its component drawn again when the plugin rows arrive. */
export function useMarks(): typeof markOf {
  useProviders();
  return markOf;
}

/** What a face needs of a link row or the book's account row. */
export type Named = { brokerage: string; alias: string; tail: string };

/** The account's name: its alias, else its brokerage word. */
export const accountName = (row: Named) => row.alias || row.brokerage;

/** The name and, where the name does not already carry it (the kernel's default alias does), the number's tail. */
export function nameParts(row: Named): { name: string; tail: string | null } {
  const name = accountName(row);
  return { name, tail: row.tail && !name.includes(row.tail) ? `····${row.tail}` : null };
}

/** The short name where a surface already says the stage (the matrix's heads, the chip, the symbol scope): the name
 *  less the stage word and the tail (`Acme live ····000007` → `Acme`), the tail apart for a second line or a tip. */
export function short(row: Named): { name: string; tail: string | null } {
  const { name } = nameParts(row);
  const bare = name.replace(/\s*····\S+$/, "");
  return { name: bare.replace(/\s+(live|paper|sim)\b/i, "") || bare, tail: row.tail ? `····${row.tail}` : null };
}

/** The full name and its tail on one line: a short face's tip. */
export function fullName(row: Named): string {
  const { name, tail } = nameParts(row);
  return tail ? `${name} ${tail}` : name;
}

/** A row's state in the user's words (ui.md's `Linked`, never `Bound`), a linked row off a mark that is not live saying
 *  how, and the state dot's token where a surface draws one. */
export function stateWords(row: { state: string; liveness: string | null }): { word: string; dot: "ok" | "guard" | "over" | "ink-3" } {
  switch (row.state) {
    case "bound":
      return row.liveness === "delayed" || row.liveness === "stale" ? { word: `Linked · ${row.liveness}`, dot: "guard" } : { word: "Linked", dot: "ok" };
    case "connecting":
      return { word: "Connecting…", dot: "guard" };
    case "locked":
      return { word: "Locked", dot: "ink-3" };
    case "failed":
      return { word: "Failed", dot: "over" };
    default:
      return { word: "Not linked", dot: "ink-3" };
  }
}

/** The stage beside a title that names an account's act (the phone's ticket sheets, an approval card): the alias is the
 *  user's to rename, so a live row is never told from paper by its name. */
export function StageTag({ live, sim = false }: { live: boolean; sim?: boolean }) {
  return <span className={live ? "acct-stage live" : "acct-stage"}>{live ? "Live" : sim ? "Sim" : "Paper"}</span>;
}

/** The brokerage's mark at `size` px (16 in rows, 20 in heads and cards). */
export function AccountMark({ brokerage, size = 16 }: { brokerage: string; size?: 16 | 20 }) {
  const logo = useMarks()(brokerage);
  return (
    <span className="acct-mk" style={{ width: size, height: size }} data-brokerage={brokerage}>
      {brokerage === "sim" ? (
        <Mark size={size} />
      ) : logo ? (
        <img src={logo.src} alt="" style={{ height: (logo.height * size) / 20, maxWidth: size }} />
      ) : (
        <span className="acct-mk-init" aria-hidden="true">
          {brokerage.charAt(0).toUpperCase()}
        </span>
      )}
    </span>
  );
}

/** The mark, the name, and the tail where the name does not already carry it (the kernel's default alias does). */
export function AccountFace({ row, size = 16, eid }: { row: Named; size?: 16 | 20; eid?: string }) {
  const { name, tail } = nameParts(row);
  return (
    <span className="acct" data-eid={eid}>
      <AccountMark brokerage={row.brokerage} size={size} />
      <span className="acct-nm">{name}</span>
      {tail && <span className="acct-tail num">{tail}</span>}
    </span>
  );
}

/** A confirm's account line where the surface spans several: `at`, then the full face, so a destructive act names where
 *  it lands with the mark and tail a short face leaves to its tip. */
export function AccountAt({ row, eid }: { row: Named; eid?: string }) {
  return (
    <div className="acct-at" data-eid={eid}>
      at <AccountFace row={row} />
    </div>
  );
}

/** Where an order goes, said where it is sent (under the ticket's Buy and Sell, the DOM's head, a send's confirm): `→`,
 *  then the account's mark, its short name and tail, and always the stage (`live`) last, since an alias never says it.
 *  `routing`, only for a draft the router placed, leads with the router's icon and name, so the line never names a router
 *  that was not asked; the account it picked follows. The row the surface sends to, never a figure. */
export function OrderTo({ row, live, routing, eid }: { row: Named | null; live: boolean; routing: boolean; eid: string }) {
  if (row === null) return null;
  const { name, tail } = short(row);
  return (
    <div className="acct-to" data-eid={eid} data-to={routing ? "router" : undefined} data-tip={routing ? `Intelligent routing picked ${fullName(row)}` : `Orders go to ${fullName(row)}`}>
      {routing && (
        <>
          <Route className="acct-to-ic" size={16} strokeWidth={1.75} aria-hidden />
          <span className="acct-nm">Intelligent routing</span>
        </>
      )}
      <span aria-hidden="true">→</span>
      <span className="acct">
        <AccountMark brokerage={row.brokerage} />
        <span className="acct-nm">{name}</span>
        {tail && <span className="acct-tail num">{tail}</span>}
      </span>
      <StageTag live={live} />
    </div>
  );
}

/** The short face where room is tight and the stage is said around it: the mark and the short name, the full name and
 *  tail on its tip (`side` the tip's, the toolbar's under it). */
export function AccountShort({ row, size = 16, eid, side }: { row: Named; size?: 16 | 20; eid?: string; side?: "bottom" }) {
  return (
    <span className="acct" data-eid={eid} data-tip={fullName(row)} data-tip-side={side}>
      <AccountMark brokerage={row.brokerage} size={size} />
      <span className="acct-nm">{short(row).name}</span>
    </span>
  );
}

/** The end of "states none" over the rows a total leaves out: one kept in another currency states its own figure, not one in dollars. */
export const inDollars = (left: string[], rows: { id: string; currency?: string | null }[]): string =>
  rows.some((row) => left.includes(row.id) && row.currency != null && row.currency.toUpperCase() !== "USD") ? " in dollars" : "";

/** A total the kernel sums over the rows that state it, `left` the rows it leaves out (`totals.unstated`): a partial one
 *  is underlined dotted and its tip names them, so it never reads as the whole book's. */
export function Partial({ left, rows, what, children }: { left: string[]; rows: (Named & { id: string; currency?: string | null })[]; what: string; children: React.ReactNode }) {
  if (left.length === 0) return <>{children}</>;
  const names = left.map((id) => accountName(rows.find((row) => row.id === id) ?? { alias: id, brokerage: id, tail: "" }));
  return (
    <span className="acct-part" data-partial={left.join(" ")} data-tip={`Excludes ${names.join(", ")}: no ${what} stated${inDollars(left, rows)}`}>
      {children}
    </span>
  );
}
