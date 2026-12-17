// A position's mark that is not live, wherever a price or P&L is shown off it (the Trading panel, the DOM, the chart's
// position pill): the legend status pill's chip, `D` delayed or `!` stale, its words as its tip.
import "./mark.css";

type Note = { chip: string; letter: string; words: string };

export function MarkChip({ note }: { note: Note | null }) {
  if (!note) return null;
  return (
    <span className="mk-chip" data-chip={note.chip} data-eid="mark.liveness" data-tip={note.words} role="img" aria-label={note.words}>
      {note.letter}
    </span>
  );
}
