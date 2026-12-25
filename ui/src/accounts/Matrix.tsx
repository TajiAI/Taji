// The matrix: symbols down, accounts across, each cell an account's holding over its unrealized to the dollar, the last
// column the book's net; under them each account's equity and today. Spending power and capital stay on the cards:
// the grid is a glance. A cell picked opens its detail (to the cent) under the grid, in the grid's own well; under
// both, "Who placed it".
import { createColumnHelper } from "@tanstack/react-table";
import { useState, type ReactNode } from "react";
import { setSymbol, bookPath, useNode, type BookAccount, type BookFill, type BookNode, type BookPosition, type View } from "@taji/plugin";
import { closePosition, refuse, send } from "@taji/plugin/window";
import { AccountMark, accountName, nameParts, Partial, short } from "@taji/kit/book/AccountFace";
import { dollars, etClock, hue, price, qty, signedMoney, TODAY_TIP, withdrawnLines } from "@taji/kit/book/rows";
import { order, orderList } from "@taji/kit/book/trades";
import { Button } from "@taji/kit/liquikit/button";
import type { DeskRow } from "@taji/kit/shell/layout";
import Table, { features } from "@taji/kit/table/Table";
import OrderConfirm from "@taji/kit/trade/Confirm";
import { said, words } from "@taji/kit/trade/refusal";
import Card from "@taji/kit/ui/Card";
import { avgOf, legAt, placedHoldings, placedWords, stopsWords } from "./model";

type Cell = { item: string; account: string };
/** A matrix row: a merged position, or one of the accounts' foot lines. */
type Row = { kind: "position"; p: BookPosition } | { kind: "foot"; id: string; label: string; tip?: string; of: (row: BookAccount) => ReactNode; total: ReactNode };

const col = createColumnHelper<typeof features, Row>();
const Pnl = ({ text }: { text: string | null }) => <span className={hue(text)}>{signedMoney(text)}</span>;
/** The grid's glance: a P&L to the whole dollar (`+$324`). */
const Glance = ({ text }: { text: string | null }) => <span className={hue(text)}>{dollars(text, true)}</span>;

function Head({ row }: { row: BookAccount }) {
  const { name } = nameParts(row);
  const { name: label, tail } = short(row);
  const delayed = row.liveness === "delayed" || row.liveness === "stale" ? row.liveness : null;
  return (
    <span className="ac-mhead" tabIndex={0} data-tip={[name, delayed && `quotes ${delayed}`].filter(Boolean).join(" · ")}>
      <AccountMark brokerage={row.brokerage} size={20} />
      <span className="words">
        <span className="nm">
          {label}
          {delayed && <i className="ac-dot" role="img" aria-label={`Quotes ${delayed}`} />}
        </span>
        {tail && <span className="c">{tail}</span>}
      </span>
    </span>
  );
}

export default function Matrix({ book, desks, chart, onView }: { book: BookNode; desks: DeskRow[]; chart: string | null; onView: (view: View) => void }) {
  const [picked, setPicked] = useState<Cell | null>(null);
  // The viewer's pick while the book still holds it, else the first holding: the card is never empty beside a held book.
  const first = book.positions[0];
  const held = picked && book.positions.find((p) => p.item === picked.item && legAt(p, picked.account)) ? picked : first ? { item: first.item, account: first.legs[0]!.account } : null;
  const position = held ? book.positions.find((p) => p.item === held.item) : undefined;
  const leg = position && held ? legAt(position, held.account) : undefined;
  const cell = leg && position ? held : null;
  const many = book.accounts.length > 1;

  const rows: Row[] = [
    ...book.positions.map((p) => ({ kind: "position" as const, p })),
    {
      kind: "foot",
      id: "equity",
      label: "Equity",
      of: (row) => dollars(row.equity, false, row.currency),
      total: (
        <Partial left={book.totals.unstated.equity} rows={book.accounts} what="balance">
          {dollars(book.totals.equity)}
        </Partial>
      ),
    },
    {
      kind: "foot",
      id: "day",
      label: "Today",
      tip: TODAY_TIP,
      of: (row) => <Glance text={row.day?.pnl ?? null} />,
      total: (
        <Partial left={book.totals.unstated.day_pnl} rows={book.accounts} what="day's P&L">
          <Glance text={book.totals.day_pnl} />
        </Partial>
      ),
    },
  ];
  const columns = col.columns([
    col.display({
      id: "symbol",
      header: "Symbol",
      meta: { width: "12%" },
      cell: (c) => (c.row.original.kind === "position" ? c.row.original.p.symbol : <span className="ac-foot-k" tabIndex={c.row.original.tip ? 0 : undefined} data-tip={c.row.original.tip}>{c.row.original.label}</span>),
    }),
    ...book.accounts.map((acct) =>
      col.display({
        id: acct.id,
        header: () => <Head row={acct} />,
        meta: { n: true },
        cell: (c) => {
          const row = c.row.original;
          if (row.kind === "foot") return row.of(acct);
          const at = legAt(row.p, acct.id);
          if (!at) return <span className="ink2">—</span>;
          const on = cell?.item === row.p.item && cell.account === acct.id;
          return (
            <button
              type="button"
              className="ac-mcell"
              aria-pressed={on}
              aria-label={`${qty(at.net)} ${dollars(at.unrealized, true)} ${row.p.symbol} at ${accountName(acct)}`}
              data-eid={`accounts.matrix.${row.p.symbol}.${acct.id}`}
              onClick={() => setPicked({ item: row.p.item, account: acct.id })}
            >
              <span className="q num">{qty(at.net)}</span>
              <span className="s num">
                <Glance text={at.unrealized} />
              </span>
            </button>
          );
        },
      }),
    ),
    ...(many
      ? [
          col.display({
            id: "total",
            header: () => (
              <span className="ac-mhead">
                <span className="nm">Net</span>
              </span>
            ),
            meta: { n: true, td: "ac-tot", width: "16%" },
            cell: (c) => {
              const row = c.row.original;
              if (row.kind === "foot") return row.total;
              return (
                <span className="ac-mcell still">
                  <span className="q num">{qty(row.p.net)}</span>
                  <span className="s num">
                    <Glance text={row.p.unrealized} />
                  </span>
                </span>
              );
            },
          }),
        ]
      : []),
  ]);

  return (
    <>
      <div className="ac-matrix-row">
        <div className="ac-matrix" data-eid="accounts.matrix">
          <Table
            columns={columns}
            rows={rows}
            rowKey={(row) => (row.kind === "position" ? row.p.item : `foot:${row.id}`)}
            empty={`Nothing held in the ${book.stage} book.`}
            rowProps={(row) => (row.kind === "position" ? { "data-eid": `accounts.matrix.${row.p.symbol}` } : { className: `foot foot-${row.id}`, "data-eid": `accounts.matrix.foot.${row.id}` })}
          />
        </div>
        {cell && position && leg && <Detail book={book} position={position} account={cell.account} desks={desks} chart={chart} onView={onView} />}
      </div>
      <Placers book={book} desks={desks} />
    </>
  );
}

/** The picked cell, the foot of the grid's own well (one flat surface: no glass under its figures): its name and two acts across the head, then the holding, its
 *  stop and who placed it in a strip beside the account's fills in it today. */
function Detail({ book, position, account, desks, chart, onView }: { book: BookNode; position: BookPosition; account: string; desks: DeskRow[]; chart: string | null; onView: (view: View) => void }) {
  const row = book.accounts.find((one) => one.id === account)!;
  const leg = legAt(position, account)!;
  const fills = useNode<BookFill[]>(bookPath(book.stage, "fills", { account, item: position.item })).data ?? [];
  // The read is narrowed by the kernel; a list it answered whole is narrowed here to what the card shows.
  const shown = fills.filter((fill) => fill.account === account && fill.item === position.item);
  const [asking, setAsking] = useState(false);
  const orders = orderList(useNode<unknown>(asking ? bookPath(book.stage, "orders", { account, item: position.item }) : null).data).map(order);
  const { name } = nameParts(row);
  const held = qty(leg.net.replace(/^-/, ""));
  const facts: [string, ReactNode][] = [
    ["Held", `${qty(leg.net)} @ ${avgOf(leg.basis, position.item, position.symbol)}`],
    ["Unrealized", <Pnl key="u" text={leg.unrealized} />],
    ["Realized today", <Pnl key="r" text={leg.realized_today} />],
    ["Desk", placedWords(leg.placed_by, desks)],
    ["Stop", stopsWords(leg.stops)],
  ];
  return (
    <section className="ac-detail" aria-label="Selected holding" data-eid="accounts.detail" data-account={account} data-item={position.item}>
      <div className="ac-detail-head">
        <div>
          <div className="c">Selected</div>
          <div className="ac-detail-title">
            <AccountMark brokerage={row.brokerage} size={20} />
            <span>
              {position.symbol} at {name}
            </span>
          </div>
        </div>
        <div className="ac-acts">
          <Button
            size="small"
            data-eid="accounts.detail.chart"
            disabled={chart === null}
            data-tip={chart === null ? "Open a desk first" : undefined}
            onClick={() => {
              void send(setSymbol(chart!, position.item));
              onView("desk");
            }}
          >
            Open on chart
          </Button>
          <Button size="small" className="confirm-go" data-eid="accounts.detail.close" onClick={() => setAsking(true)}>
            Close {held}…
          </Button>
        </div>
      </div>
      <div className="ac-detail-body">
        <div className="ac-facts">
          {facts.map(([k, v]) => (
            <div key={k} className="ln">
              <span className="k">{k}</span>
              <span className="v num">{v}</span>
            </div>
          ))}
        </div>
        <div className="ac-fills" data-eid="accounts.detail.fills">
          <div className="c">Fills today</div>
          {shown.length === 0 ? (
            <div className="ink2">None today</div>
          ) : (
            shown.map((fill) => (
              <div key={fill.id ?? `${fill.at}:${fill.qty}`} className="ln num">
                <span>
                  {etClock(fill.at)} {fill.side} {qty(fill.qty)}
                </span>
                <span>{price(fill.price)}</span>
              </div>
            ))
          )}
        </div>
      </div>
      {asking && (
        <OrderConfirm
          open
          onClose={() => setAsking(false)}
          onConfirm={async () => {
            const answer = await send(closePosition(account, position.symbol, row.live, leg.net));
            if (answer.status === 0 || answer.status >= 300) refuse({ account, line: `Close ${position.symbol}`, words: answer.status === 0 ? said(answer.body) : words(answer.body) });
            setAsking(false);
          }}
          title="Close position"
          eid="accounts.confirm"
          keep="Cancel"
          act="Close position"
          tone="danger"
        >
          <div className="num">
            {position.symbol} · {Number(leg.net) < 0 ? "Short" : "Long"} {held} @ {avgOf(leg.basis, position.item, position.symbol)}
          </div>
          {withdrawnLines(orders).map((line, n) => (
            <div key={n} className="num">
              {line}
            </div>
          ))}
          <div className="num ink2">At {name}, at market</div>
        </OrderConfirm>
      )}
    </section>
  );
}

/** "Who placed it": each seat, the user and their agent, and what Taji found at a venue. */
function Placers({ book, desks }: { book: BookNode; desks: DeskRow[] }) {
  if (book.placed.length === 0) return null;
  const brokerage = (id: string) => book.accounts.find((row) => row.id === id)?.brokerage ?? "";
  return (
    <div className="ac-placed" data-eid="accounts.owners">
      <div className="heading">Who placed it</div>
      <div className="ac-placed-row">
        {book.placed.map((group) => (
          <Card key={group.by} className="ac-placer" data-eid={`accounts.owners.${group.by === "manual" || group.by === "venue" ? group.by : "seat"}`}>
            <div className="nm">{placedWords(group.by, desks)}</div>
            <div className="legs">
              {placedHoldings(book, group).map((leg) => (
                <span key={`${leg.account}:${leg.item}`} className="ac-leg">
                  <AccountMark brokerage={brokerage(leg.account)} size={16} />
                  {leg.symbol} <span className="num">{qty(leg.net)}</span>
                </span>
              ))}
            </div>
            <div className="figs num">
              <span className={hue(group.unrealized)}>{signedMoney(group.unrealized)} open</span>
              {group.realized_today !== null && Number(group.realized_today) !== 0 && (
                <span className={hue(group.realized_today)}> · {signedMoney(group.realized_today)} today</span>
              )}
            </div>
            {group.by === "venue" && <div className="c">Found at the venue: Taji placed none of it</div>}
          </Card>
        ))}
      </div>
    </div>
  );
}
