// The book's totals strip and one card per account: each a figure the kernel states, worded here. Buying power
// is never summed: a total no one account can spend, so the strip says so, and each card keeps its own.
import { AccountMark, accountName, fullName, inDollars, nameParts, stateWords } from "@taji/kit/book/AccountFace";
import { hue, money, qty, signedMoney, TODAY_TIP } from "@taji/kit/book/rows";
import type { BookAccount, BookNode, Stage } from "@taji/plugin";
import { useHalted } from "@taji/plugin/window";
import Card from "@taji/kit/ui/Card";
import ResumeTrading from "../trade/ResumeTrading";
import { kindWords, pnlPct, stopWords } from "./model";

/** The handles a total leaves out, as the accounts are named. */
function leftOut(book: BookNode, ids: string[]): string | null {
  if (ids.length === 0) return null;
  const names = ids.map((id) => {
    const row = book.accounts.find((one) => one.id === id);
    return row ? accountName(row) : id;
  });
  return `Leaves out ${new Intl.ListFormat("en", { type: "conjunction" }).format(names)}, which states none${inDollars(ids, book.accounts)}`;
}

function Cell({ label, value, cls, caption, tip, eid }: { label: string; value: string; cls?: string; caption?: string | null; tip?: string | null; eid: string }) {
  return (
    <div className="ac-total" data-eid={eid} data-tip={tip ?? undefined} tabIndex={tip ? 0 : undefined}>
      <div className="k">{label}</div>
      <div className={`v num ${cls ?? ""}`}>{value}</div>
      {caption ? <div className="c">{caption}</div> : null}
    </div>
  );
}

/** Net liquidation, today, open risk to stops, cash and buying power, across the accounts in scope; one line while none is stated. */
export function Totals({ book }: { book: BookNode }) {
  const { totals } = book;
  const one = book.accounts.length === 1 ? book.accounts[0]! : null;
  const held = book.positions.filter((p) => Number(p.gross) !== 0);
  // The kernel's own cover per position, `400 of 600 AMD stopped`: the first stopped one, the rest in its tip.
  const stopped = held.filter((p) => Number(p.stopped) !== 0).map((p) => `${stopWords(p.stopped, p.gross)} ${p.symbol} stopped`);
  // Every tile would be a dash: one line in their place.
  if ([totals.equity, totals.day_pnl, totals.open_risk, totals.cash, one ? one.buying_power : ""].every((v) => v === null))
    return (
      <p className="ac-none" data-eid="accounts.totals.empty">
        Your {book.stage} book is empty. Place a trade from the chart.
      </p>
    );
  return (
    <div className="ac-totals" data-eid="accounts.totals">
      <Cell eid="accounts.totals.equity" label="Net liquidation" value={money(totals.equity)} tip={leftOut(book, totals.unstated.equity)} />
      <Cell eid="accounts.totals.day" label="Today" value={signedMoney(totals.day_pnl)} cls={hue(totals.day_pnl)} caption={totals.day_pct === null ? null : pnlPct(totals.day_pct)} tip={[TODAY_TIP, leftOut(book, totals.unstated.day_pnl)].filter(Boolean).join("\n")} />
      <Cell
        eid="accounts.totals.risk"
        label="Open risk to stops"
        value={money(totals.open_risk)}
        caption={held.length === 0 ? null : (stopped[0] ?? "No stops held")}
        tip={[held.map((p) => `${p.symbol} ${Number(p.stopped) === 0 ? "no stop" : `${stopWords(p.stopped, p.gross)} stopped`}`).join(" · "), leftOut(book, totals.unstated.open_risk)].filter(Boolean).join("\n") || null}
      />
      <Cell eid="accounts.totals.cash" label="Cash" value={money(totals.cash)} tip={leftOut(book, totals.unstated.cash)} />
      {one ? (
        <Cell eid="accounts.totals.bp" label="Buying power" value={money(one.buying_power, one.currency)} />
      ) : (
        <Cell eid="accounts.totals.bp" label="Buying power" value="Per account" cls="words" caption="Not summed: no one account can spend the total" />
      )}
    </div>
  );
}

/** A card's two figure lines: a futures row's margin used and where it liquidates, else its cash and buying power. */
function figures(row: BookAccount): [string, string][] {
  if (row.margin) return [["Margin used", money(row.margin.used, row.currency)], ["Auto-liquidate at", money(row.margin.auto_liq_level, row.currency)]];
  return [["Cash", money(row.cash, row.currency)], ["Buying power", money(row.buying_power, row.currency)]];
}

function AccountCard({ row, stage, alone, onPick }: { row: BookAccount; stage: Stage; alone: boolean; onPick: () => void }) {
  const { name, tail } = nameParts(row);
  const state = stateWords(row);
  const halted = useHalted(row.id);
  return (
    <Card className="ac-card" data-eid={`accounts.card.${row.id}`} data-state={row.state}>
      <button type="button" className="ac-card-hit" onClick={onPick} aria-label={`${name}: its positions`} data-tip={`${fullName(row)}\nShow its positions`} />
      <div className="ac-card-hd">
        <span className="ac-tile">
          <AccountMark brokerage={row.brokerage} size={20} />
        </span>
        <div className="ac-card-nm">
          <div className="nm">
            {name}
            {tail && <span className="tail"> {tail}</span>}
          </div>
          <span className="ac-state" tabIndex={row.reason ?? row.refresh_failed?.why ? 0 : undefined} data-tip={row.reason ?? row.refresh_failed?.why ?? undefined}>
            <i style={{ background: `var(--${state.dot})` }} />
            {state.word}
          </span>
          <div className="kind">{kindWords(row)}</div>
        </div>
      </div>
      {halted && (
        <div className="ac-halted">
          <p data-eid={`accounts.card.${row.id}.halted`}>{halted.line}</p>
          <ResumeTrading halt={halted} eid={`accounts.card.${row.id}.halted`} />
        </div>
      )}
      <div className="ac-card-fig">
        <span className="eq num">{money(row.equity, row.currency)}</span>
        <span className={`day num ${hue(row.day?.pnl ?? null) ?? ""}`} tabIndex={0} data-tip={TODAY_TIP}>{signedMoney(row.day?.pnl)}</span>
      </div>
      <div className="ac-card-lines">
        {figures(row).map(([k, v]) => (
          <div key={k} className="ln">
            <span className="k">{k}</span>
            <span className="v num">{v}</span>
          </div>
        ))}
        <div className="ln">
          <span className="k">Positions</span>
          <span className="v num">{row.positions === null ? "—" : qty(String(row.positions))}</span>
        </div>
      </div>
      {!alone && row.share_pct !== null && (
        <div className="ac-share" data-eid={`accounts.card.${row.id}.share`}>
          <div className="bar">
            <i style={{ width: `${Math.min(100, Math.max(0, Number(row.share_pct)))}%` }} />
          </div>
          <div className="c">
            {qty(row.share_pct)}% of the {stage} book
          </div>
        </div>
      )}
    </Card>
  );
}

/** One card per account of the stage, in the link's order. */
export function AccountCards({ book, onPick }: { book: BookNode; onPick: (id: string) => void }) {
  return (
    <div className="ac-cards" data-eid="accounts.cards">
      {book.accounts.map((row) => (
        <AccountCard key={row.id} row={row} stage={book.stage} alone={book.accounts.length === 1} onPick={() => onPick(row.id)} />
      ))}
    </div>
  );
}
