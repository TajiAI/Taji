// Trade history: the book's round trips, flat to flat, each in one account, newest first (`trading/book/trades`), over
// the period picked; the account filter is the kernel's narrowing, so its count is that account's own.
import { createColumnHelper } from "@tanstack/react-table";
import { useState } from "react";
import { AccountFace, accountName } from "@taji/kit/book/AccountFace";
import { avgPrice, hue, money, qty, signedMoney } from "@taji/kit/book/rows";
import type { DeskRow } from "@taji/kit/shell/layout";
import { useNode, type BookNode } from "@taji/plugin";
import Table, { features } from "@taji/kit/table/Table";
import { Dropdown } from "@taji/kit/ui/Select";
import { PERIODS, placedWords, pnlPct, tradesPath, unreadWords, whenWords, type BookTrade, type BookTrades, type Period } from "./model";

const col = createColumnHelper<typeof features, BookTrade>();
const ALL = "all";

function columns(book: BookNode, desks: DeskRow[]) {
  const row = (id: string) => book.accounts.find((one) => one.id === id);
  return col.columns([
    col.accessor("account", { header: "Account", meta: { width: "15%" }, cell: (c) => <AccountFace row={row(c.getValue()) ?? { alias: c.getValue(), brokerage: "", tail: "" }} size={16} /> }),
    col.accessor("symbol", { header: "Symbol", meta: { width: "8%", td: "ink" } }),
    col.accessor("side", { header: "Side", meta: { width: "6%" }, cell: (c) => (c.getValue() === "short" ? "Short" : "Long") }),
    col.accessor("qty", { header: "Qty", meta: { width: "5%", n: true }, cell: (c) => <span className="ink">{qty(c.getValue())}</span> }),
    col.accessor("entry_price", { header: "Entry", meta: { width: "8%", n: true }, cell: (c) => avgPrice(c.getValue(), c.row.original.instrument) }),
    col.accessor("exit_price", { header: "Exit", meta: { width: "8%", n: true }, cell: (c) => avgPrice(c.getValue(), c.row.original.instrument) }),
    col.accessor("opened_at", { header: "Opened", meta: { width: "9%" }, cell: (c) => whenWords(c.getValue(), book.since_utc) }),
    col.accessor("closed_at", { header: "Closed", meta: { width: "9%" }, cell: (c) => (c.getValue() === null ? <span className="ink2">Open</span> : whenWords(c.getValue(), book.since_utc)) }),
    col.accessor("pnl", { header: "P&L", meta: { width: "9%", n: true }, cell: (c) => <span className={hue(c.getValue())}>{signedMoney(c.getValue())}</span> }),
    col.accessor("fees", { header: "Fees", meta: { width: "7%", n: true }, cell: (c) => money(c.getValue()) }),
    col.accessor("return_pct", { header: "Return", meta: { width: "6%", n: true }, cell: (c) => <span className={hue(c.getValue())}>{pnlPct(c.getValue())}</span> }),
    col.accessor("placed_by", { header: "Placed by", meta: { width: "10%" }, cell: (c) => placedWords(c.getValue(), desks) }),
  ]);
}

export default function Trades({ book, desks }: { book: BookNode; desks: DeskRow[] }) {
  const [period, setPeriod] = useState<Period>("7");
  const [account, setAccount] = useState<string>(ALL);
  const trades = useNode<BookTrades>(tradesPath(book.stage, period, book.since_utc, account === ALL ? null : account));
  const shown = trades.data?.rows ?? [];
  const more = trades.data && trades.data.rows_total > trades.data.rows.length ? `The newest ${trades.data.rows.length} of ${trades.data.rows_total}` : null;
  const accounts = [{ value: ALL, label: "All accounts" }, ...book.accounts.map((row) => ({ value: row.id, label: accountName(row) }))];
  return (
    <section className="ac-section" data-eid="accounts.trades">
      <div className="ac-sec-head">
        <h2 className="ac-sec-word">Trade history</h2>
        <span className="caption">Round trips, flat to flat, each in one account</span>
        <span className="ac-filters">
          <Dropdown value={period} options={PERIODS.map((one) => ({ value: one.value, label: one.label }))} onValueChange={setPeriod} eid="accounts.trades.period" listEid="accounts.trades.period.list" label="Period" />
          {book.accounts.length > 1 && <Dropdown value={account} options={accounts} onValueChange={setAccount} eid="accounts.trades.account" listEid="accounts.trades.account.list" label="Account" />}
        </span>
      </div>
      <Table
        columns={columns(book, desks)}
        rows={shown}
        rowKey={(trip) => `${trip.account}:${trip.id}`}
        empty={trades.data === undefined ? (trades.error ? <span className="problem">{unreadWords(trades.error)}</span> : null) : "No round trips in these days."}
        rowProps={(trip) => ({ "data-eid": `accounts.trade.${trip.account}.${trip.id}` })}
      />
      {more && <p className="caption ac-more">{more}</p>}
    </section>
  );
}
