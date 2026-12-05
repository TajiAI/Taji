// The desk's feed: every note anyone wrote on it — the user, the agent, a
// strategy — newest day first, the text verbatim.
import { useMemo } from "react";
import { etClock, etDay } from "@taji/kit/book/rows";
import { conditionWords, phrase, plotsOf, type Watch } from "@taji/kit/chart/alerts";
import { type DockProps, Refused, useNode } from "@taji/plugin";
import { textOf } from "@taji/kit/state/item";
import { refusalLine } from "@taji/kit/trade/refusal";
import "./desk.css";
import { authorGlyph } from "@taji/kit/desk/format";

type Note = { at_utc: number; author: string; text: string };

/**
 * What the author chip says. A watch names itself `watch:<uuid>`, which is a
 * chip wider than the panel: the kind is the whole of what the chip carries, and
 * the id stays on the row's `title` and `data-author`.
 */
const authorLabel = (author: string) =>
  author.split(":", 1)[0] === "watch" ? "watch" : author;

/** The wire's oldest-first list as days, newest first, newest note on top. */
function byDay(notes: Note[]): [string, Note[]][] {
  return [...Map.groupBy(notes.toReversed(), (note) => etDay(note.at_utc))];
}

export default function Notes({ deskId }: DockProps) {
  const notes = useNode<Note[]>(deskId ? `desk/${deskId}/notes` : null);
  const watches = useNode<Watch[]>(deskId ? `desk/${deskId}/watches` : null);
  const days = useMemo(() => byDay(notes.data ?? []), [notes.data]);
  const watching = watches.data ?? [];

  if (deskId === null) {
    return (
      <div className="center" data-eid="notes">
        No desk
      </div>
    );
  }
  // A failed reread over held notes keeps them; with no notes, a refused watches read is not "nothing watched".
  const failed = notes.data === undefined ? notes.error : notes.data.length === 0 && watches.data === undefined ? watches.error : null;
  if (failed) {
    return (
      <div className="center" data-eid="notes">
        <span className="t-state">{failed instanceof Refused ? refusalLine(failed.status, failed.body) : failed.message}</span>
      </div>
    );
  }
  // While the notes are read, or answered none beside watches still read, the panel is its frame: its whole box, no days,
  // the watches over it once they answer.
  if (notes.data === undefined || (notes.data.length === 0 && watches.data === undefined)) {
    return (
      <div className="notes-frame" data-eid="notes" data-pending>
        <Watches rows={watching} />
      </div>
    );
  }
  // Empty only once both reads answered.
  if (notes.data.length === 0 && watching.length === 0) {
    return (
      <div className="center" data-eid="notes">
        <span className="t-state">No notes yet</span>
        <span className="code ink2">notes/add</span>
      </div>
    );
  }

  return (
    <div data-eid="notes">
      <Watches rows={watching} />
      {days.map(([day, written]) => (
        <div key={day}>
          <div className="t-label notes-day">{day}</div>
          {written.map((note) => (
            <div className="note" key={`${note.at_utc}-${note.author}-${note.text}`}>
              <span className="tm">{etClock(note.at_utc)}</span>
              <span className="au" data-author={note.author} data-tip={note.author}>
                {authorGlyph(note.author)} {authorLabel(note.author)}
              </span>
              <span className="tx">{note.text}</span>
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}

/**
 * What the desk is watching, above the days, in a block. What is still waiting leads; a spent watch
 * sinks under it. State is a dot — filled amber waiting, hollow once it has
 * tripped — so the fact is never the ink alone.
 */
function Watches({ rows }: { rows: Watch[] }) {
  // An instant watch (`symbol` null) shows as its note once it fires.
  const levels = rows.filter((watch) => watch.symbol !== null);
  if (levels.length === 0) return null;
  const ordered = levels.sort(
    (a, b) => Number(a.fired !== null) - Number(b.fired !== null) || textOf(a.symbol).localeCompare(textOf(b.symbol)),
  );
  return (
    <div className="sblock watches" data-eid="notes.watches">
      <div className="t-label">Watching</div>
      {ordered.map((watch) => (
        <div
          className="watch"
          key={watch.id}
          data-eid="notes.watch"
          data-state={watch.fired ? "fired" : watch.refused ? "refused" : "live"}
        >
          <i className="d" />
          <b>{textOf(watch.symbol)}</b>
          <span>{typeof watch.price !== "number" || plotsOf(watch) ? conditionWords(watch) : `${phrase(watch.when)} ${watch.price.toFixed(2)}`}</span>
          {watch.fired ? (
            <span className="at">{`fired ${etClock(watch.fired.at_utc)} · ${watch.fired.price.toFixed(2)}`}</span>
          ) : watch.refused || watch.waiting ? (
            <span className="at">{watch.refused ?? watch.waiting}</span>
          ) : (
            watch.spot !== null && <span className="at">{watch.spot.toFixed(2)}</span>
          )}
        </div>
      ))}
    </div>
  );
}
