// The toolbar's book chip: the window's stage, set by the account picked in the book chip, followed on Paper by the
// count of working live orders, and the stage's book at a glance (how many accounts, the equity across them, today's
// P&L, the open risk to stops, every figure the kernel's `trading/book` totals). Its popover lists both stages, Paper
// then Live, each under its own heading with its rows, its own Total from `trading/book?stage=`, and Intelligent
// routing when it has more than one bound row; picking a row in the other stage switches the window's stage too. The
// face stays a pure read of the book: where an order goes is said where it is sent (`OrderTo`, AccountFace.tsx). With
// one account the face is its short name, the full name on its tip. On a narrow top bar the glance gives way, a whole
// figure at a time under an ellipsis, and on the narrowest hides so the stage tag stays visible (chip.css). Until the stage
// and the accounts are known the chip says nothing; with no bound row it still opens its menu and says what waits.
import { Menu } from "@base-ui/react/menu";
import { Check } from "lucide-react";
import { Fragment, useEffect, useId, useRef, useState } from "react";
import { type LinkNode, useBook, useNodes, useStage, type BookAccount, type Stage, type View } from "@taji/plugin";
import { chooseBook, setStage, useHalted, useBookAccount, useBookPick, unlockAgain, bookRows, stageState } from "@taji/plugin/window";
import { useCompact } from "@taji/kit/shell/compact";
import { MenuPop } from "@taji/kit/ui/Pop";
import { Item } from "@taji/kit/ui/bar";
import { Updown } from "@taji/kit/ui/Select";
import { AccountFace, AccountShort, accountName, inDollars, Partial, stateWords } from "@taji/kit/book/AccountFace";
import { dollars, hue, money, orderRow, signedMoney, TODAY_TIP } from "@taji/kit/book/rows";
import { orderList } from "@taji/kit/book/trades";
import "./chip.css";

/** What the chip says while the stage has no bound row and one is on its way. */
export const WAITING: Partial<Record<BookAccount["state"], string>> = { connecting: "Connecting…", locked: "Vault locked · unlock" };

const STAGES: readonly Stage[] = ["paper", "live"];

/** What a row can still spend: its buying power, or on a futures row the share of its equity its margin holds. */
export function spendWords(row: Pick<BookAccount, "buying_power" | "currency" | "margin_used_pct">): string {
  return row.margin_used_pct !== null ? `margin ${row.margin_used_pct}%` : money(row.buying_power, row.currency);
}

/** A row's state, or that its trading is halted, why on its tip. */
function State({ row }: { row: BookAccount }) {
  const halted = useHalted(row.id);
  return halted ? <span className="down" data-eid="toolbar.book.halted" tabIndex={0} data-tip={halted.line}>Trading halted</span> : <span className="ink2">{stateWords(row).word}</span>;
}

export default function BookChip({ link, refused, onView }: { link: LinkNode | undefined; refused: Error | null; onView: (view: View) => void }) {
  const stage = useStage();
  const compact = useCompact() === "compact";
  const named = useId();
  const pick = useBookPick();
  const routed = useBookAccount();
  const accounts = link?.accounts ?? [];
  const boundLive = accounts.filter((row) => row.bound && row.live);
  const liveOrders = useNodes<unknown>(stage === "paper" ? boundLive.map((row) => `trading/${row.id}/orders?working=1`) : []);
  const liveWorking = liveOrders.reduce((sum, node) => sum + orderList(node.data).filter((row) => orderRow(row).cancelable).length, 0);
  // Each rise mounts a new count, so its rim replays with no wait on animationend (which never fires under reduced motion).
  const [rises, setRises] = useState(0);
  const was = useRef(liveWorking);
  useEffect(() => {
    if (stage !== "paper") {
      was.current = 0;
      return;
    }
    if (liveWorking > was.current) setRises((n) => n + 1);
    was.current = liveWorking;
  }, [liveWorking, stage]);

  const ready = stage !== null && link !== undefined;
  const paperBook = useBook(ready ? "paper" : null).data;
  const liveBook = useBook(ready ? "live" : null).data;

  if (link === undefined && refused !== null)
    return (
      <span className="select bk-chip ink2" data-eid="toolbar.book.refused" data-tip={refused.message} data-tip-side="bottom">
        Could not read accounts
      </span>
    );
  // No face until the stage and the accounts are known: neither stage's words, nor its empty one, flash first.
  if (!ready) return <span className="select bk-chip" data-eid="toolbar.book" />;

  const rows = bookRows(accounts, stage);
  const waiting = stageState(accounts, stage);
  const book = stage === "live" ? liveBook : paperBook;
  const totals = book?.totals;
  const shown = book?.accounts ?? [];
  const emptyWords = WAITING[waiting ?? "unbound"] ?? (stage === "live" ? "No live account · link one" : "No paper account");

  // A space between the glance's figures, so the chip's name says them as words, not "todayrisk".
  const gap = <span className="bk-gap"> </span>;

  const pickIn = (id: string | "all", to: Stage) => {
    if (to === stage) chooseBook(id, stage);
    else void setStage(to).then((ok) => ok && chooseBook(id, to));
  };

  const stageTag = (
    <span className="bk-stage" data-eid="toolbar.book.stage" data-stage={stage}>
      {stage === "live" && <span className="bk-lamp" aria-hidden="true" />}
      {stage === "live" ? "Live" : "Paper"}
    </span>
  );
  const liveTag = stage === "paper" && liveWorking > 0 && (
    <>
      {" "}
      <span key={rises} className={`bk-live${rises ? " flash" : ""}`} data-eid="toolbar.book.live">
        {liveWorking} live
      </span>
    </>
  );
  const who = rows.length === 0 ? <span className="bk-words ink2">{emptyWords}</span> : rows.length === 1 ? <AccountShort row={rows[0]!} eid="toolbar.book.account" side="bottom" /> : <span className="bk-n">{rows.length} accounts</span>;
  const figures = !totals
    ? []
    : [
        <Partial key="equity" left={totals.unstated.equity} rows={shown} what="balance">
          <span className="num" data-eid="toolbar.book.equity">
            {dollars(totals.equity)}
          </span>
        </Partial>,
        totals.day_pnl !== null && (
          <Partial key="day" left={totals.unstated.day_pnl} rows={shown} what="day's P&L">
            <span className={`num ${hue(totals.day_pnl) ?? ""}`} tabIndex={0} data-tip={TODAY_TIP}>{dollars(totals.day_pnl, true)} today</span>
          </Partial>
        ),
        totals.open_risk !== null && (
          <Partial key="risk" left={totals.unstated.open_risk} rows={shown} what="open risk">
            <span className="num ink2">risk {dollars(totals.open_risk)}</span>
          </Partial>
        ),
      ].filter((figure) => figure !== false);

  return (
    <Menu.Root>
      <Item render={<Menu.Trigger />} className="select bk-chip" data-eid="toolbar.book" data-account={routed?.id} data-pick={pick ?? undefined} aria-labelledby={`${named}-word ${named}-face`}>
        {/* Named "Paper book" then the face's words, which a name must hold (WCAG 2.5.3). */}
        <span id={`${named}-word`} hidden>
          {stage === "live" ? "Live" : "Paper"} book
        </span>
        {compact ? (
          // The phone's Positions: the stage and the account over the glance.
          <span className="select-v bk-face" id={`${named}-face`}>
            <span className="bk-l1">
              {stageTag}
              {liveTag} {who}
              <Updown />
            </span>
            {figures.length > 0 && (
              <span className="bk-l2">
                {figures.map((figure, i) => (
                  <Fragment key={figure.key}>
                    {i > 0 && gap}
                    {figure}
                  </Fragment>
                ))}
              </span>
            )}
          </span>
        ) : (
          <>
            <span className="select-v bk-face" id={`${named}-face`}>
              {stageTag}
              {liveTag}{" "}
              {rows.length === 0 ? (
                who
              ) : (
                <span className="bk-words">
                  {/* The glance's words give way at their end, under an ellipsis. */}
                  {who}
                  {figures.map((figure) => (
                    <Fragment key={figure.key}>
                      {gap}
                      {figure}
                    </Fragment>
                  ))}
                </span>
              )}
            </span>
            <Updown />
          </>
        )}
      </Item>
      <MenuPop align="end" className="bk-pop" data-eid="toolbar.book.popup">
        <div className="bk-head">
          <span className="bk-title">Accounts</span>
          <Menu.Item className="bk-link" data-eid="toolbar.book.accounts" onClick={() => onView("accounts")}>
            Open Accounts ›
          </Menu.Item>
        </div>
        <div className="bk-grid bk-cols" aria-hidden="true">
          <span />
          <span>Account</span>
          <span className="n">Equity</span>
          <span className="n">Today</span>
          <span className="n">Buying power</span>
          <span>State</span>
        </div>
        {STAGES.map((to, index) => {
          const stageAccounts = accounts.filter((row) => row.live === (to === "live"));
          const stageBound = bookRows(accounts, to);
          const stageWait = stageState(accounts, to);
          const stageBook = to === "live" ? liveBook : paperBook;
          const stageShown = stageBook?.accounts ?? [];
          const stageTotals = stageBook?.totals;
          const groupValue = to === stage ? (pick === "all" && stageBound.length > 1 ? "all" : (routed?.id ?? null)) : null;
          return (
            <Menu.Group key={to} className="bk-group" data-eid={`toolbar.book.group.${to}`} data-stage={to}>
              {index > 0 && <Menu.Separator className="tb-sep" />}
              <Menu.GroupLabel className="bk-group-head" data-stage={to}>
                {to === "live" && <span className="bk-lamp" aria-hidden="true" />}
                {to === "live" ? "Live" : "Paper"}
              </Menu.GroupLabel>
              {to === "live" && stageAccounts.length === 0 ? (
                <Menu.Item className="tb-item bk-item bk-link-item" data-eid="toolbar.book.link" onClick={() => onView("connections")}>
                  <span className="bk-check" />
                  Link a live account ›
                </Menu.Item>
              ) : (
                <>
                  <Menu.RadioGroup value={groupValue}>
                    {stageShown.map((row) => (
                      <Menu.RadioItem
                        key={row.id}
                        className="tb-item bk-grid bk-row"
                        value={row.id}
                        disabled={!row.bound}
                        closeOnClick
                        data-account={row.id}
                        data-tip={row.bound ? `Send orders to ${accountName(row)}` : (row.reason ?? undefined)}
                        onClick={() => pickIn(row.id, to)}
                      >
                        <Menu.RadioItemIndicator className="bk-check" keepMounted>
                          <Check size={14} strokeWidth={1.75} aria-hidden />
                        </Menu.RadioItemIndicator>
                        <AccountFace row={row} />
                        <span className="n num">{money(row.equity, row.currency)}</span>
                        <span className={`n num ${hue(row.day?.pnl ?? null) ?? ""}`} tabIndex={0} data-tip={TODAY_TIP}>{signedMoney(row.day?.pnl)}</span>
                        <span className="n num">{spendWords(row)}</span>
                        <State row={row} />
                      </Menu.RadioItem>
                    ))}
                    {stageTotals && (
                      <Menu.Item disabled className="bk-grid bk-total" data-eid="toolbar.book.total" data-stage={to}>
                        <span />
                        <span>Total</span>
                        <span className="n num">{money(stageTotals.equity)}</span>
                        <span className={`n num ${hue(stageTotals.day_pnl) ?? ""}`} tabIndex={0} data-tip={TODAY_TIP}>
                          <Partial left={stageTotals.unstated.day_pnl} rows={stageShown} what="day's P&L">
                            {signedMoney(stageTotals.day_pnl)}
                          </Partial>
                        </span>
                        <span className="n ink2" data-tip="Not summed: no one account can spend the total">
                          per account
                        </span>
                        <span />
                      </Menu.Item>
                    )}
                    {stageTotals && stageTotals.unstated.equity.length > 0 && (
                      <div className="bk-note" data-eid="toolbar.book.unstated" data-stage={to}>
                        Total excludes {stageTotals.unstated.equity.map((id) => accountName(stageShown.find((row) => row.id === id) ?? { alias: id, brokerage: id, tail: "" })).join(", ")}: no balance stated{inDollars(stageTotals.unstated.equity, stageShown)}
                      </div>
                    )}
                    {stageBound.length > 1 && (
                      <Menu.RadioItem className="tb-item bk-item" value="all" closeOnClick data-eid="toolbar.book.routing" data-stage={to} onClick={() => pickIn("all", to)}>
                        <Menu.RadioItemIndicator className="bk-check" keepMounted>
                          <Check size={14} strokeWidth={1.75} aria-hidden />
                        </Menu.RadioItemIndicator>
                        Intelligent routing
                        <span className="ink2 bk-cap">each order to the account the router picks</span>
                      </Menu.RadioItem>
                    )}
                  </Menu.RadioGroup>
                  {stageWait === "locked" && (
                    <Menu.Item className="tb-item bk-item" data-eid={`toolbar.book.unlock.${to}`} onClick={() => unlockAgain()}>
                      <span className="bk-check" />
                      Unlock the vault
                    </Menu.Item>
                  )}
                </>
              )}
            </Menu.Group>
          );
        })}
        <Menu.Separator className="tb-sep" />
        <Menu.Item className="tb-item bk-item" data-eid="toolbar.connections" onClick={() => onView("connections")}>
          <span className="bk-check" />
          Connections…
        </Menu.Item>
      </MenuPop>
    </Menu.Root>
  );
}
