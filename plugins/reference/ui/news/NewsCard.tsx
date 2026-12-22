// The news card in the symbol details: the latest headline, its age (its data provider the card's tip), More events; a click opens the
// symbol's news page.
import { ChevronRight } from "lucide-react";
import "./news.css";
import { showNews, useNews } from "./NewsPage";
import { named } from "@taji/kit/link/forms";
import { ago } from "@taji/kit/news/rows";

export default function NewsCard({ symbol }: { symbol: string }) {
  const { rows, now } = useNews(symbol);
  const top = rows[0];
  if (!top) return null;
  return (
    <button type="button" className="nw-card" data-eid="details.news" data-tip={top.by ? `From ${named(top.by)}` : undefined} onClick={() => showNews(symbol)}>
      <span className="nw-card-head">
        <span className="nw-card-word">News</span>
        <span className="dt-dot" aria-hidden />
        <span>{ago(top.at, now)}</span>
      </span>
      <span className="nw-card-line">{top.headline}</span>
      <span className="nw-card-more">
        More events
        <ChevronRight size={12} strokeWidth={1.75} />
      </span>
    </button>
  );
}
