// The Symbol notes, in the Details pane's place: one symbol's notes (or the notes on none) over a
// composer, or All notes grouped by symbol. The details' pencil, the chart's ⌥N, the legend's ⋯ and a watchlist row's
// menu open it (`openNotes`). The kernel holds them (`desk/<id>/symbol_notes`), so the agent reads them too.
import { Camera, ChevronLeft, ListCollapse, Pencil, Trash2 } from "lucide-react";
import { useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { textOf } from "@taji/kit/state/item";
import { act as actOn, useNode, verb } from "@taji/plugin";
import { openPane } from "@taji/plugin/window";
import { refusalLine } from "@taji/kit/trade/refusal";
import Logo from "@taji/kit/ui/Logo";
import { isSection, useWatchlist } from "./Watchlist";
import type { WatchRow } from "@taji/kit/desk/rows";
import IconAct from "@taji/kit/ui/IconAct";
import Said, { useSaid } from "@taji/kit/ui/Said";
import Act from "@taji/kit/ui/Act";

/** `symbol` is the note's item (`equity:AAPL`). */
export type SymbolNote = { id: string; symbol: string | null; text: string; created_utc: number; edited_utc: number };

/** The note `id` of the list `node` made `change(note)`, null dropping it; the list itself where unread, without it or unchanged. */
const notePatch = (node: string, id: string, change: (note: SymbolNote) => SymbolNote | null) => ({
  key: node,
  field: [],
  apply: (prior: unknown) => {
    if (!Array.isArray(prior)) return prior;
    const notes = prior as SymbolNote[];
    const at = notes.findIndex((note) => note.id === id);
    if (at < 0) return prior;
    const now = change(notes[at]!);
    if (now === notes[at]) return prior;
    return now === null ? notes.filter((_, i) => i !== at) : notes.map((note, i) => (i === at ? now : note));
  },
});

/** Removes the note before the kernel answers; a refusal puts it back. */
export const removeNote = (node: string, id: string) => actOn(`${node}/remove`, { id }, [notePatch(node, id, () => null)]);

/** Sets the note's text before the kernel answers; its edit time is the kernel's. */
export const editNote = (node: string, id: string, text: string) =>
  actOn(`${node}/edit`, { id, text }, [notePatch(node, id, (note) => (note.text === text ? note : { ...note, text }))]);

/** What shows in the details' place: one symbol's notes (`null` the notes on none), or All notes. */
type Shown = { symbol: string | null; all: boolean };

let shown: Shown | null = null;
const listeners = new Set<() => void>();
const show = (next: Shown | null) => {
  shown = next;
  listeners.forEach((one) => one());
};
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));

export function openNotes(item: string | null): void {
  show({ symbol: item, all: false });
  openPane("details");
}

export function useNotesShown(): Shown | null {
  return useSyncExternalStore(subscribe, () => shown, () => shown);
}

const NONE = "Non-symbol related notes";
const SNAPSHOTS = "Chart snapshots aren't built yet";

/** The notes by symbol, each group in the notes' order (newest edit first) and placed by its newest, the notes on no symbol last. */
export function grouped(notes: SymbolNote[]): [string | null, SymbolNote[]][] {
  return [...Map.groupBy(notes, (note) => note.symbol)].sort(([a], [b]) => Number(a === null) - Number(b === null));
}

const DATE = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric", year: "numeric" });
const TIME = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });

/** The "Last edited" word for UTC second `at`: Today, Yesterday, else the date, by the viewer's own days. */
export function editedWord(at: number, now = Date.now()): string {
  const day = (ms: number) => {
    const d = new Date(ms);
    return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  };
  const days = Math.round((day(now) - day(at * 1000)) / 86_400_000);
  return days === 0 ? "Today" : days === 1 ? "Yesterday" : DATE.format(at * 1000);
}

/** A card's meta line, "Today, 21:52"; "Last edited" (a string of its code) once the note was edited. */
export function metaLine(note: SymbolNote, now = Date.now()): string {
  const when = `${editedWord(note.edited_utc, now)}, ${TIME.format(note.edited_utc * 1000)}`;
  return note.edited_utc > note.created_utc ? `Last edited ${when}` : when;
}

/** Whether the composer is its one-line prompt: once the symbol has held a note or Cancel shut it, until a click or focus opens it. */
export const composerShut = (held: boolean, open: boolean, cancelled: boolean) => (held || cancelled) && !open;

export default function SymbolNotes({ deskId }: { deskId: string | null }) {
  const at = useNotesShown();
  const node = deskId ? `desk/${deskId}/symbol_notes` : null;
  const notes = useNode<SymbolNote[]>(node).data ?? [];
  const rows = useWatchlist(deskId).list?.rows ?? [];
  const cls = (symbol: string) => (rows.find((row): row is WatchRow => !isSection(row) && row.symbol === symbol)?.class ?? "equity");
  if (!at || !node) return <div className="sn" data-eid="symbol-notes" />;
  const back = (
    <IconAct label="Back" eid="symbol-notes.back" icon={ChevronLeft} onClick={() => show(at.all ? { ...at, all: false } : null)} />
  );

  if (at.all) {
    const groups = grouped(notes);
    return (
      <div className="sn" data-eid="all-notes">
        <div className="sn-head">
          {back}
          <span className="sn-title">All notes</span>
        </div>
        {groups.length === 0 ? (
          <div className="sn-empty">No notes yet</div>
        ) : (
          <div className="sn-list">
            {groups.map(([symbol, held]) => (
              <button key={symbol ?? ""} type="button" className="sn-group" data-eid="all-notes.group" onClick={() => show({ symbol, all: false })}>
                <span className="sn-group-head">
                  {symbol && <Logo symbol={textOf(symbol)} cls={cls(symbol)} size={18} />}
                  <span className="sn-group-name">{symbol ? `${textOf(symbol)} notes` : NONE}</span>
                  <span className="sn-count">{held.length}</span>
                </span>
                <span className="sn-peek">{held[0]!.text}</span>
              </button>
            ))}
          </div>
        )}
      </div>
    );
  }
  // Keyed by symbol: a draft or an edit never carries over to another symbol's pane.
  return <Pane key={at.symbol ?? "\u0000"} node={node} symbol={at.symbol} cls={at.symbol ? cls(at.symbol) : null} notes={notes.filter((note) => note.symbol === at.symbol)} back={back} onAll={() => show({ ...at, all: true })} />;
}

function Pane({
  node,
  symbol,
  cls,
  notes,
  back,
  onAll,
}: {
  node: string;
  symbol: string | null;
  cls: string | null;
  notes: SymbolNote[];
  back: ReactNode;
  onAll: () => void;
}) {
  const [text, setText] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const [said, setSaid] = useSaid();
  // The composer is one line once the symbol has held a note, its last removed too; a click or focus opens
  // it, Cancel or Add shuts it, with or without notes.
  const [open, setOpen] = useState(false);
  const [held, setHeld] = useState(notes.length > 0);
  if (notes.length > 0 && !held) setHeld(true);
  const [cancelled, setCancelled] = useState(false);
  const shut = composerShut(held, open, cancelled);
  const field = useRef<HTMLTextAreaElement>(null);
  const told = (answer: { status: number; body: unknown }) => {
    setSaid(answer.status === 200 ? null : refusalLine(answer.status, answer.body));
    return answer.status === 200;
  };
  /** Shuts the composer, its draft and its last refusal with it. */
  const cancel = () => {
    setText("");
    setEditing(null);
    setOpen(false);
    setCancelled(true);
    setSaid(null);
  };
  const post = async () => {
    if (editing) {
      const edit = editNote(node, editing, text);
      cancel();
      return void edit.then(told);
    }
    if (told(await verb(`${node}/add`, symbol ? { symbol, text } : { text }))) cancel();
  };

  return (
    <div className="sn" data-eid="symbol-notes">
      <div className="sn-head">
        {back}
        {symbol && cls && <Logo symbol={textOf(symbol)} cls={cls} size={18} />}
        <span className="sn-title">{symbol ? `${textOf(symbol)} notes` : NONE}</span>
        <IconAct label="All notes" eid="symbol-notes.all" icon={ListCollapse} onClick={onAll} />
      </div>
      {notes.length === 0 ? (
        <div className="sn-empty" data-eid="symbol-notes.empty">
          Write your first note
        </div>
      ) : (
        <div className="sn-list">
          {notes.map((note) => (
            <div key={note.id} className="sn-card" data-eid="symbol-notes.note" data-editing={note.id === editing || undefined}>
              <p className="sn-text">{note.text}</p>
              <div className="sn-foot">
                <span className="sn-when">{metaLine(note)}</span>
                <IconAct
                  className="sn-act"
                  label="Edit"
                  eid="symbol-notes.edit"
                  icon={Pencil}
                  data-tip-side="top"
                  onClick={() => {
                    setEditing(note.id);
                    setText(note.text);
                    setOpen(true);
                    field.current?.focus();
                  }}
                />
                <IconAct
                  className="sn-act"
                  label="Remove"
                  eid="symbol-notes.remove"
                  icon={Trash2}
                  data-tip-side="top"
                  onClick={() => {
                    if (note.id === editing) cancel();
                    void removeNote(node, note.id).then(told);
                  }}
                />
              </div>
            </div>
          ))}
        </div>
      )}
      <div className="sn-compose" data-shut={shut || undefined}>
        <div className="sn-well">
          <textarea ref={field} className="sn-field" data-eid="symbol-notes.field" aria-label="Note" placeholder="Type something" value={text} onChange={(event) => setText(event.target.value)} onFocus={() => setOpen(true)} />
          <span className="sn-snap" data-tip={SNAPSHOTS}>
            <IconAct label="Attach chart snapshot" eid="symbol-notes.snapshot" icon={Camera} tip={SNAPSHOTS} disabled />
          </span>
        </div>
        <Said as="p" className="refusal sn-said" said={said} />
        {!shut && (
          <div className="sn-btns">
            <Act eid="symbol-notes.cancel" onClick={cancel}>
              Cancel
            </Act>
            <Act variant="safe" eid="symbol-notes.add" disabled={!text.trim()} onClick={() => void post()}>
              {editing ? "Save" : "Add"}
            </Act>
          </div>
        )}
      </div>
    </div>
  );
}
