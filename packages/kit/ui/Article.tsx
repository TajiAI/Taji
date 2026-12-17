// The article dialog: one story over the whole window, the list's previous and next at its sides, ✕ or Escape
// back to the list.
import { Dialog } from "@base-ui/react/dialog";
import { ChevronLeft, ChevronRight } from "lucide-react";
import Card from "./Card";
import Logo from "./Logo";
import type { Story } from "../news/rows";
import IconAct, { Close } from "./IconAct";
import "./article.css";

const STAMP = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23", timeZoneName: "short" });

/** `Oct 15, 2026, 11:35 GMT-7 · 1 min read` at 200 words a minute. */
function meta(story: Story): string {
  const words = story.body.join(" ").split(/\s+/).filter(Boolean).length;
  return `${STAMP.format(story.at)} · ${Math.max(1, Math.round(words / 200))} min read`;
}

export default function Article({ rows, at, onAt }: { rows: Story[]; at: number | null; onAt: (at: number | null) => void }) {
  const story = at === null ? null : (rows[at] ?? null);
  return (
    <Dialog.Root open={story !== null} onOpenChange={(open) => !open && onAt(null)}>
      <Dialog.Portal>
        <Dialog.Popup className="nw-article gpage" data-eid="news.article">
          {story && at !== null && (
            <>
              <Close className="nw-x" eid="news.article.close" />
              <IconAct className="nw-step" data-side="prev" label="Previous story" eid="news.article.prev" icon={ChevronLeft} disabled={at === 0} onClick={() => onAt(at - 1)} />
              <IconAct className="nw-step" data-side="next" label="Next story" eid="news.article.next" icon={ChevronRight} disabled={at === rows.length - 1} onClick={() => onAt(at + 1)} />
              <Card className="nw-col">
                <article>
                  <div className="nw-crumb">
                    <span>News</span>
                    <span aria-hidden="true">/</span>
                    <span className="nw-crumb-t">{story.headline}</span>
                  </div>
                  <div className="nw-by-provider">{story.provider}</div>
                  <Dialog.Title className="nw-h">{story.headline}</Dialog.Title>
                  <div className="nw-meta">{meta(story)}</div>
                  <div className="nw-chips">
                    {story.symbols.map((one) => (
                      <span key={one} className="nw-chip">
                        <Logo symbol={one} cls="equity" size={14} />
                        {one}
                      </span>
                    ))}
                  </div>
                  {story.author && <p className="nw-author">By {story.author}</p>}
                  {story.body.map((para, i) => (
                    <p key={i} className="nw-p">
                      {para}
                    </p>
                  ))}
                </article>
              </Card>
            </>
          )}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
