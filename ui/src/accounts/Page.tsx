// The Accounts page in the chart card's place, on Connections' recipe: every linked account of the window's stage, and
// one book across them. Every figure is `trading/book` (the kernel's, `wire/book.rs`); the page holds only how the
// positions are laid out, the matrix's picked cell and the history's filters.
import { useRef, useState } from "react";
import type { DeskRow } from "@taji/kit/shell/layout";
import { useBook, useNode, useStage, type View } from "@taji/plugin";
import "@taji/kit/ui/page.css";
import { AccountCards, Totals } from "./Cards";
import { unreadWords } from "./model";
import Positions from "./Positions";
import Trades from "./Trades";
import "./page.css";

/** `chart` is the focused chart, where Open on chart sends a symbol. */
export default function AccountsPage({ chart, onView }: { chart: string | null; onView: (view: View) => void }) {
  const stage = useStage();
  const book = useBook(stage);
  const desks = useNode<DeskRow[]>("desks").data ?? [];
  const positions = useRef<HTMLElement>(null);
  const [focus, setFocus] = useState<string | null>(null);
  const data = book.data;

  const body = () => {
    if (data === undefined) {
      return book.error ? (
        <div className="ac-said" data-eid="accounts.refused">
          <div className="t-title">Taji could not read your accounts.</div>
          <p className="num ink2">{unreadWords(book.error)}</p>
        </div>
      ) : null;
    }
    if (data.accounts.length === 0) {
      return (
        <p className="ac-none" data-eid="accounts.none">
          No {data.stage} account yet. Link one in{" "}
          <button type="button" className="ac-link" data-eid="accounts.connections" onClick={() => onView("connections")}>
            Connections
          </button>
          , or ask your agent to.
        </p>
      );
    }
    return (
      <>
        <Totals book={data} />
        <AccountCards
          book={data}
          onPick={(id) => {
            setFocus(id);
            positions.current?.scrollIntoView({ block: "start", behavior: "smooth" });
            positions.current?.querySelector("h2")?.focus({ preventScroll: true });
          }}
        />
        <Positions ref={positions} book={data} desks={desks} chart={chart} onView={onView} focus={focus} onFocus={setFocus} />
        <Trades book={data} desks={desks} />
      </>
    );
  };

  return (
    <div className="accounts gpage" data-eid="accounts" data-stage={stage ?? undefined}>
      <div className="ac-main">
        <div className="ac-page">
          <header className="ac-head" data-eid="accounts.head">
            <div className="ac-title">
              <h1 tabIndex={-1} data-eid="page.title">Accounts</h1>
              <p className="purpose" data-eid="page.purpose">
                Every linked account, and one book across them.
              </p>
            </div>
          </header>
          {body()}
        </div>
      </div>
    </div>
  );
}
