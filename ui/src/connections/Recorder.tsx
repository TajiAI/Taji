// Settings' Recorder: its section's row and its page, off `GET /read/recorder`. The switch keeps
// `recorder_off` (`ui/settings/set`), shown at once and replaced by the kernel's `changed recorder`; the page lists what
// it holds, off or on, and the store's size on disk. Its Tape block keeps `recorder_tape` as written and `recorder_tape_days`;
// the kernel judges each entry (`not an item`) and frames `changed recorder` as it reads one.
import { useState, useSyncExternalStore } from "react";
import { X } from "lucide-react";
import { createColumnHelper } from "@tanstack/react-table";
import { act, keep, onSettings, setting, useNode } from "@taji/plugin";
import { named } from "@taji/kit/link/forms";
import { enter } from "@taji/kit/shell/keys";
import IconAct from "@taji/kit/ui/IconAct";
import Switch from "@taji/kit/ui/Switch";
import Table, { features } from "@taji/kit/table/Table";
import { RowName } from "./Channels";
import { bytesOf, recorderLine, type RecordingsNode } from "./model";
import { Back } from "./Back";

type Item = RecordingsNode["rows"][number];

/** Keeps `recorder_off` as `!on`, the node painted off or on, its rows kept, until the kernel answers. */
export function switchRecorder(on: boolean) {
  return act("ui/settings/set", { key: "recorder_off", value: !on }, [
    {
      key: "recorder",
      field: [],
      apply: (prior) => {
        const node = prior as RecordingsNode | undefined;
        return node && { ...node, off: !on };
      },
    },
  ]);
}

function RecorderSwitch({ node }: { node: RecordingsNode }) {
  // A click on the switch is not a pick of the row.
  const keep = { onClick: (event: { stopPropagation: () => void }) => event.stopPropagation() };
  return (
    <span className="prov-sw" {...keep}>
      <Switch eid="recorder.switch" label={node.off ? "Turn on the recorder" : "Turn off the recorder"} on={!node.off} onValueChange={(next) => void switchRecorder(next)} />
    </span>
  );
}

const rowCol = createColumnHelper<typeof features, RecordingsNode>();
const rowColumns = rowCol.columns([
  rowCol.display({ id: "name", header: "", cell: (c) => <RowName name="Recorder" eid="recorder" caption={recorderLine(c.row.original)} heading="settings.recorder.title" /> }),
  rowCol.display({ id: "switch", header: "", cell: (c) => <RecorderSwitch node={c.row.original} /> }),
]);

/** The Recorder's row, marked current while its page is open; nothing until `read/recorder` answers or refuses. A pick opens its page. */
export function RecorderRow({ onPick, selected }: { onPick: () => void; selected: boolean }) {
  const read = useNode<RecordingsNode>("recorder");
  if (!read.data && !read.error) return null;
  return (
    <div data-eid="recorder.list">
      <Table
        columns={rowColumns}
        still
        rows={read.data ? [read.data] : []}
        rowKey={() => "recorder"}
        selected={selected ? "recorder" : null}
        empty={read.error ? `Taji could not read the recorder: ${read.error.message}` : ""}
        onRow={onPick}
        rowProps={() => ({ "data-eid": "recorder.row" })}
      />
    </div>
  );
}

/** An item is its product, symbol, provider and words. */
export const itemKey = (row: Item): string => JSON.stringify([row.product, row.symbol, row.provider, row.words]);

/** `dte 45, side call`, in key order. */
const wordsOf = (row: Item): string =>
  Object.keys(row.words)
    .sort()
    .map((key) => `${key} ${row.words[key]}`)
    .join(", ");

const itemCol = createColumnHelper<typeof features, Item>();
const itemColumns = itemCol.columns([
  itemCol.accessor((row) => `${row.label} ${wordsOf(row)}`, {
    id: "product",
    header: "Product",
    meta: { td: "wrap" },
    cell: (c) => {
      const words = wordsOf(c.row.original);
      return (
        <>
          {c.row.original.label}
          {words && <span className="ppage-cap"> {words}</span>}
        </>
      );
    },
  }),
  // `equity:AAPL` reads as its symbol.
  itemCol.accessor((row) => row.symbol.slice(row.symbol.indexOf(":") + 1), { id: "symbol", header: "Symbol", cell: (c) => c.getValue() }),
  itemCol.accessor((row) => (row.provider === null ? null : named(row.provider)), {
    id: "provider",
    header: "Provider",
    meta: { td: "wrap" },
    cell: (c) => {
      const { provider, refused } = c.row.original;
      if (provider !== null) return named(provider);
      // A refusal's reason is a tab stop, so a keyboard user reaches it.
      return (
        <span className="rec-none" tabIndex={refused === null ? undefined : 0}>
          {refused ?? "None"}
        </span>
      );
    },
  }),
  itemCol.accessor((row) => row.since, { id: "since", header: "Since", cell: (c) => c.getValue() ?? "—" }),
  itemCol.accessor((row) => row.rows, { id: "rows", header: "Rows", meta: { n: true }, cell: (c) => c.getValue().toLocaleString("en-US") }),
]);

const TAPED = new Set(["quotes", "depth", "trades"]);
/** `recorder_tape` unset: one array, so the settings snapshot holds still. */
const NONE: unknown[] = [];

/** An entry as the kernel lists it: a string as written, anything else as JSON. */
const entryText = (entry: unknown): string => (typeof entry === "string" ? entry : JSON.stringify(entry));

/** An entry's state off its tape rows: `not an item`, held (its providers and rows), waiting while any stream is open and unrefused, else refused (each reason). */
function tapeState(rows: Item[], entry: string): { word: string; held: boolean } {
  const own = rows.filter((row) => row.symbol === entry && TAPED.has(row.product));
  const bad = own.find((row) => row.refused === "not an item");
  if (bad) return { word: bad.refused!, held: false };
  const held = own.filter((row) => row.provider !== null && row.rows > 0);
  if (held.length) {
    const providers = [...new Set(held.map((row) => named(row.provider!)))].join(", ");
    const count = held.reduce((sum, row) => sum + row.rows, 0);
    return { word: `${providers} · ${count.toLocaleString("en-US")} rows`, held: true };
  }
  const refused = [...new Set(own.flatMap((row) => (row.refused === null ? [] : [row.refused])))];
  const open = own.some((row) => row.provider !== null && row.refused === null);
  return { word: refused.length && !open ? refused.join(" ") : "Waiting", held: false };
}

/** The symbols the tape records, each with its state and a remove, one field adding an entry, and the days kept. */
function Tape({ node }: { node: RecordingsNode | undefined }) {
  const read = () => setting<unknown[]>("recorder_tape", NONE);
  const list = useSyncExternalStore(onSettings, read, read);
  const [text, setText] = useState("");
  const [days, setDays] = useState<string | null>(null);
  const commitDays = () => {
    if (days === null) return;
    const n = days.trim() === "" ? NaN : Math.floor(Number(days));
    setDays(null);
    if (Number.isFinite(n)) keep("recorder_tape_days", Math.max(1, n));
  };
  return (
    <div className="psec" data-eid="recorder.tape">
      <h3 className="psec-label">Tape</h3>
      <ul className="rec-tape">
        {list.map((entry, at) => {
          const shown = entryText(entry);
          const state = tapeState(node?.rows ?? [], shown);
          return (
            <li key={`${at}:${shown}`} className="rec-chip" data-eid="recorder.tape.chip">
              <span className="rec-chip-name">{shown}</span>
              <span className={state.held ? "ppage-cap" : "ppage-cap rec-none"} data-eid="recorder.tape.state">
                {state.word}
              </span>
              <IconAct icon={X} eid="recorder.tape.remove" label={`Remove ${shown}`} onClick={() => keep("recorder_tape", list.filter((_, i) => i !== at))} />
            </li>
          );
        })}
      </ul>
      <input
        className="cell-field rec-add"
        data-eid="recorder.tape.add"
        aria-label="Add a symbol to the tape"
        placeholder="Add a symbol"
        value={text}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (enter(event) && text.trim()) {
            keep("recorder_tape", [...list, text.trim()]);
            setText("");
          }
          if (event.key === "Escape") {
            event.stopPropagation();
            setText("");
          }
        }}
      />
      <label className="ppage-cap rec-days">
        Days kept
        <input
          className="cell-field"
          data-eid="recorder.tape.days"
          type="number"
          min={1}
          step={1}
          value={days ?? node?.tape_days ?? ""}
          disabled={!node}
          onChange={(event) => setDays(event.target.value)}
          onBlur={commitDays}
          onKeyDown={(event) => {
            if (enter(event)) commitDays();
          }}
        />
      </label>
    </div>
  );
}

/** The Recorder's page: the store's size on disk, the switch and its word, the tape, and each item it holds. */
export function RecorderPage({ onBack }: { onBack: () => void }) {
  const read = useNode<RecordingsNode>("recorder");
  const node = read.data;
  const empty = read.error ? `Taji could not read the recorder: ${read.error.message}` : "Nothing recorded yet.";
  return (
    <div className="ppage" data-eid="recorder.page">
      <div className="ppage-head">
        <Back onBack={onBack} eid="recorder.page.back" />
        <div className="ppage-title">
          <h2>Recorder</h2>
          {node && <RecorderSwitch node={node} />}
          {node && (
            <span className="ppage-cap" data-eid="recorder.page.state">
              {node.off ? "Off" : "Recording"}
            </span>
          )}
        </div>
        <span className="ppage-cap" data-eid="recorder.page.bytes">
          {node && `Store: ${bytesOf(node.bytes)} on disk`}
        </span>
      </div>
      <p className="ppage-about">
        What Taji keeps with no window open: at each close, the chain of every symbol on a watchlist or in a position; each product a layout's layer shows; and the tape. Each symbol on the tape holds three live streams, the quote, the best
        ten levels and the prints, tens of MB a day.
      </p>
      {node?.off && <p className="ppage-about">Off. What is held is kept.</p>}
      <Tape node={node} />
      <div data-eid="recorder.items">
        <Table columns={itemColumns} rows={node?.rows ?? []} rowKey={itemKey} empty={node || read.error ? empty : ""} label="Recorded items" />
      </div>
    </div>
  );
}
