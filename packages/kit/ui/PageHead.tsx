// A symbol page's head: its logo, name and word, and its acts (ui/page.css).
import type { ReactNode } from "react";
import Logo from "./Logo";
import "./page.css";

export default function PageHead({ symbol, name, word, acts }: { symbol?: string; name: ReactNode; word: ReactNode; acts?: ReactNode }) {
  return (
    <div className="page-head">
      <div className="page-title">
        {symbol && <Logo symbol={symbol} cls="equity" size={18} />}
        <h1 className="page-name">{name}</h1>
        <span className="page-word">• {word}</span>
      </div>
      {acts && <div className="page-acts">{acts}</div>}
    </div>
  );
}
