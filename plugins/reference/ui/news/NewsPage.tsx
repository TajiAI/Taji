// The symbol news pane (opened from the dock, gallery, details' news card, or chart events): headlines for the named
// symbol, or the pane's chart's symbol; a row opens the article.
import { useState } from "react";
import { classOf, itemOf, symbolsWord, textOf } from "@taji/kit/state/item";
import { Unserved, useProduct, useRows, type DetailsRow, type PaneProps, type RowsBody } from "@taji/plugin";
import { openPane } from "@taji/plugin/window";
import Card from "@taji/kit/ui/Card";
import PageHead from "@taji/kit/ui/PageHead";
import Article from "@taji/kit/ui/Article";
import "./news.css";
import { providersOf } from "@taji/kit/filings/rows";
import { ago, latestNews, storiesOf, type Story } from "@taji/kit/news/rows";
import { Logos } from "@taji/kit/ui/Logos";
import Foot from "../Foot";
import { subjectStore, usePaneSubject } from "../subject";

const newsSubject = subjectStore<string>(() => openPane("news"));

/** The news pane on `symbol`, keeping the subject until claimed or the chart switches symbol. */
export function showNews(symbol: string | null): void {
  newsSubject.show(symbol);
}

/** `symbol`'s news off `get/news`, empty while the read is pending or refused (`error`), beside its `answer`; the client's clock stamps the read. */
export function useNews(symbol: string): { rows: Story[]; pending: boolean; error: Error | null; now: number; answer: RowsBody | undefined } {
  const answer = useRows("news", symbol ? latestNews(symbol, 200) : null);
  return { rows: storiesOf(answer.data), pending: answer.pending, error: answer.error, now: answer.at, answer: answer.data };
}

/** The page's `get/details` ask for its name: none on no symbol, which the route refuses. */
export const detailsQuery = (symbol: string) => (symbol ? symbolsWord(itemOf("equity", symbol)) : null);

export function NewsPane({ chart }: PaneProps) {
  const { picked, symbol: chartItem, pending } = usePaneSubject(newsSubject, chart);
  if (!picked && chart && pending) return <div className="nw-page gpage" data-eid="news.page" />;
  if (!picked && chartItem && classOf(chartItem) !== "equity")
    return (
      <div className="nw-page gpage" data-eid="news.page" role="region" aria-label="News">
        <PageHead name={textOf(chartItem)} word="News" />
        <Unserved label="News" product="news" cls={classOf(chartItem)} eid="news.unserved" />
      </div>
    );
  const symbol = picked ?? (chartItem ? textOf(chartItem) : "");
  return <NewsPage symbol={symbol} />;
}

export default function NewsPage({ symbol }: { symbol: string }) {
  const { rows, pending, error, now, answer } = useNews(symbol);
  const name = useProduct<DetailsRow | null>("details", detailsQuery(symbol)).data?.name ?? symbol;
  const [open, setOpen] = useState<number | null>(null);
  return (
    <div className="nw-page gpage" data-eid="news.page" role="region" aria-label={symbol ? `${symbol} news` : "News"}>
      <PageHead symbol={symbol || undefined} name={symbol ? name : "News"} word={symbol ? "News" : "No symbol"} />
      <div className="nw-list">
        {!pending && !rows.length && <Unserved label="News" product="news" error={error} eid="news.unserved" />}
        {rows.length > 0 && (
          <Card className="nw-card-list">
            {rows.map((story, i) => (
              <button type="button" key={story.id} className="nw-row" data-eid="news.row" onClick={() => setOpen(i)}>
                <span className="nw-time">{ago(story.at, now)}</span>
                <Logos symbols={story.symbols} />
                <span className="nw-headline">{story.headline}</span>
                <span className="nw-provider">{story.provider}</span>
              </button>
            ))}
          </Card>
        )}
      </div>
      <Foot eid="news.source" product="news" item={symbol ? itemOf("equity", symbol) : undefined} by={providersOf(answer)} />
      <Article rows={rows} at={open} onAt={setOpen} />
    </div>
  );
}
