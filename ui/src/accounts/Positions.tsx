// The book's positions, one table at a time under a title that turns (ui.md: a second view of a section is its title as
// a switch): by symbol, each merged row naming the accounts that hold it; by account, each leg under its account; by
// who placed it; and the matrix, symbols down and accounts across. Every figure is the kernel's.
import { createColumnHelper } from "@tanstack/react-table";
import { X } from "lucide-react";
import { useEffect, useState, type ReactNode, type Ref } from "react";
import { AccountFace, AccountMark, accountName } from "@taji/kit/book/AccountFace";
import { hue, price, qty, signedMoney, TODAY_TIP } from "@taji/kit/book/rows";
import { MarkChip } from "@taji/kit/book/mark";
import { Button } from "@taji/kit/liquikit/button";
import type { DeskRow } from "@taji/kit/shell/layout";
import { keep, markNote, setting, type BookNode, type BookPlaced, type BookPosition, type View } from "@taji/plugin";
import Table, { features } from "@taji/kit/table/Table";
import Flip from "@taji/kit/ui/Flip";
import Matrix from "./Matrix";
import { avgOf, holdings, placedHoldings, placedWords, stopsWords, stopWords, type Holding } from "./model";

export type Layout = "symbol" | "account" | "desk" | "matrix";
const LAYOUTS = [
  { id: "symbol", label: "By symbol" },
  { id: "account", label: "By account" },
  { id: "desk", label: "By desk" },
  { id: "matrix", label: "Matrix" },
] as const;
const LAYOUT_KEY = "taji.accounts.positions";

const Pnl = ({ text }: { text: string | null }) => <span className={hue(text)}>{signedMoney(text)}</span>;
/** A price or P&L off a mark that is not live carries its chip. */
const Marked = ({ row, children }: { row: Pick<BookPosition, "liveness">; children: ReactNode }) => (
  <span data-liveness={markNote(row)?.liveness}>
    {children}
    <MarkChip note={markNote(row)} />
  </span>
);
const NO_BASIS = "No one average: a leg has none, or the accounts hold opposite sides";

/** The merged row's placers, each with its share where more than one placed it: `Momentum · breakout (400) · You (200)`. */
function placers(p: BookPosition, desks: DeskRow[]): string {
  const by = new Map<string, string[]>();
  for (const leg of p.legs) by.set(placedWords(leg.placed_by, desks), [...(by.get(placedWords(leg.placed_by, desks)) ?? []), leg.net]);
  return [...by].map(([words, nets]) => (by.size > 1 ? `${words} (${nets.map(qty).join(", ")})` : words)).join(" · ");
}

const symbolCol = createColumnHelper<typeof features, BookPosition>();
/** A leg in a table, with the placer it is grouped under in By desk. */
type Held = Holding & { group?: BookPlaced };
const holdingCol = createColumnHelper<typeof features, Held>();

function symbolColumns(book: BookNode, desks: DeskRow[]) {
  const many = book.accounts.length > 1;
  const brokerage = (id: string) => book.accounts.find((row) => row.id === id)?.brokerage ?? "";
  return symbolCol.columns([
    symbolCol.accessor("symbol", { header: "Symbol", meta: { width: many ? "10%" : "12%" } }),
    ...(many
      ? [
          symbolCol.display({
            id: "held",
            header: "Held at",
            meta: { width: "16%" },
            cell: (c) => (
              <span className="ac-held">
                {c.row.original.legs.map((leg) => (
                  <span key={leg.account} className="ac-leg" tabIndex={0} data-tip={accountName(book.accounts.find((row) => row.id === leg.account) ?? { alias: leg.account, brokerage: "", tail: "" })}>
                    <AccountMark brokerage={brokerage(leg.account)} size={16} />
                    <span className="num">{qty(leg.net)}</span>
                  </span>
                ))}
              </span>
            ),
          }),
        ]
      : []),
    symbolCol.accessor("net", { header: "Qty", meta: { width: "7%", n: true }, cell: (c) => <span className="ink">{qty(c.getValue())}</span> }),
    symbolCol.accessor("basis", {
      header: "Avg",
      meta: { width: "9%", n: true },
      cell: (c) => <span tabIndex={c.getValue() === null ? 0 : undefined} data-tip={c.getValue() === null ? NO_BASIS : undefined}>{avgOf(c.getValue(), c.row.original.item, c.row.original.symbol)}</span>,
    }),
    symbolCol.accessor("mark", { header: "Last", meta: { width: "9%", n: true }, cell: (c) => <Marked row={c.row.original}>{price(c.getValue())}</Marked> }),
    symbolCol.accessor("unrealized", { header: "Unrealized", meta: { width: "10%", n: true }, cell: (c) => <Marked row={c.row.original}><Pnl text={c.getValue()} /></Marked> }),
    symbolCol.accessor("day_pnl", { header: () => <span tabIndex={0} data-tip={TODAY_TIP}>Today</span>, meta: { width: "9%", n: true }, cell: (c) => <Pnl text={c.getValue()} /> }),
    symbolCol.display({ id: "desk", header: "Desk", meta: { width: many ? "19%" : "24%" }, cell: (c) => placers(c.row.original, desks) }),
    symbolCol.accessor("stopped", { header: "Stop", meta: { width: "11%" }, cell: (c) => stopWords(c.getValue(), c.row.original.gross) }),
  ]);
}

/** A leg's columns: `account` adds the account's face, for a table grouped by anything but the account. */
function holdingColumns(book: BookNode, desks: DeskRow[], account: boolean) {
  const row = (id: string) => book.accounts.find((one) => one.id === id);
  return holdingCol.columns([
    holdingCol.accessor("symbol", { header: "Symbol", meta: { width: "10%" } }),
    ...(account
      ? [holdingCol.display({ id: "account", header: "Account", meta: { width: "20%" }, cell: (c) => <AccountFace row={row(c.row.original.account) ?? { alias: c.row.original.account, brokerage: "", tail: "" }} size={16} /> })]
      : []),
    holdingCol.accessor("net", { header: "Qty", meta: { width: "7%", n: true }, cell: (c) => <span className="ink">{qty(c.getValue())}</span> }),
    holdingCol.accessor("basis", { header: "Avg", meta: { width: "9%", n: true }, cell: (c) => avgOf(c.getValue(), c.row.original.item, c.row.original.symbol) }),
    holdingCol.accessor("mark", { header: "Last", meta: { width: "9%", n: true }, cell: (c) => <Marked row={c.row.original}>{price(c.getValue())}</Marked> }),
    holdingCol.accessor("unrealized", { header: "Unrealized", meta: { width: "10%", n: true }, cell: (c) => <Marked row={c.row.original}><Pnl text={c.getValue()} /></Marked> }),
    holdingCol.accessor("day_pnl", { header: () => <span tabIndex={0} data-tip={TODAY_TIP}>Today</span>, meta: { width: "9%", n: true }, cell: (c) => <Pnl text={c.getValue()} /> }),
    ...(account ? [] : [holdingCol.display({ id: "desk", header: "Desk", meta: { width: "20%" }, cell: (c) => placedWords(c.row.original.placed_by, desks) })]),
    holdingCol.accessor("stopped", {
      header: "Stop",
      meta: { width: "15%" },
      cell: (c) => (
        <span tabIndex={c.row.original.stops.length > 0 ? 0 : undefined} data-tip={c.row.original.stops.length > 0 ? stopsWords(c.row.original.stops) : undefined}>
          {stopWords(c.getValue(), c.row.original.net)}
        </span>
      ),
    }),
  ]);
}

export default function Positions({
  ref,
  book,
  desks,
  chart,
  onView,
  focus,
  onFocus,
}: {
  ref: Ref<HTMLElement>;
  book: BookNode;
  desks: DeskRow[];
  chart: string | null;
  onView: (view: View) => void;
  /** The account a card picked: By account shows it alone until cleared. */
  focus: string | null;
  onFocus: (id: string | null) => void;
}) {
  const [layout, setLayout] = useState<Layout>(() => setting<Layout>(LAYOUT_KEY, "symbol"));
  const pickLayout = (next: Layout) => {
    setLayout(next);
    keep(LAYOUT_KEY, next);
  };
  useEffect(() => {
    if (focus !== null) setLayout("account");
  }, [focus]);
  // A card's pick holds only while the book still lists that account (another stage may not).
  const focused = focus === null ? undefined : book.accounts.find((row) => row.id === focus);
  const only = focused ? focused.id : null;
  const empty = `Nothing held in the ${book.stage} book.`;

  const table = () => {
    switch (layout) {
      case "symbol":
        return <Table columns={symbolColumns(book, desks)} rows={book.positions} rowKey={(p) => p.item} empty={empty} rowProps={(p) => ({ "data-eid": `accounts.position.${p.symbol}` })} />;
      case "account": {
        const rows = holdings(book).filter((leg) => only === null || leg.account === only);
        const named = (id: string) => book.accounts.find((one) => one.id === id);
        return (
          <Table
            columns={holdingColumns(book, desks, false)}
            rows={rows}
            rowKey={(leg) => `${leg.account}:${leg.item}`}
            empty={empty}
            group={(leg) => leg.account}
            groupHead={(leg) => <AccountFace row={named(leg.account) ?? { alias: leg.account, brokerage: "", tail: "" }} size={16} />}
            rowProps={(leg) => ({ "data-eid": `accounts.leg.${leg.account}.${leg.symbol}` })}
          />
        );
      }
      case "desk": {
        const rows: Held[] = book.placed.flatMap((group) => placedHoldings(book, group).map((leg) => ({ ...leg, group })));
        return (
          <Table
            columns={holdingColumns(book, desks, true)}
            rows={rows}
            rowKey={(leg) => `${leg.group!.by}:${leg.account}:${leg.item}`}
            empty={empty}
            group={(leg) => leg.group!.by}
            groupHead={(leg) => (
              <span className="ac-group">
                {placedWords(leg.group!.by, desks)}
                <span className={hue(leg.group!.unrealized)}>{signedMoney(leg.group!.unrealized)} open</span>
                {leg.group!.realized_today !== null && Number(leg.group!.realized_today) !== 0 && <span className={hue(leg.group!.realized_today)}>{signedMoney(leg.group!.realized_today)} today</span>}
              </span>
            )}
            rowProps={(leg) => ({ "data-eid": `accounts.placed.${leg.account}.${leg.symbol}` })}
          />
        );
      }
      case "matrix":
        return <Matrix book={book} desks={desks} chart={chart} onView={onView} />;
    }
  };

  return (
    <section className="ac-section" ref={ref} data-eid="accounts.positions" data-layout={layout}>
      <div className="ac-sec-head">
        <h2 tabIndex={-1} className="flip-title">
          <span className="ac-sec-word">Positions</span>
          <Flip faces={LAYOUTS} value={layout} onValueChange={pickLayout} eid="accounts.positions.flip" />
        </h2>
        {focused && layout === "account" && (
          <Button size="small" aria-pressed onClick={() => onFocus(null)} className="filter-chip" data-eid="accounts.positions.filter">
            <AccountFace row={focused} />
            <X size={16} strokeWidth={1.75} aria-hidden />
          </Button>
        )}
      </div>
      <div data-eid={`accounts.positions.${layout}`}>{table()}</div>
    </section>
  );
}
