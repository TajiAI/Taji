// The chip row's Indicators on the phone: the sheet at half lists the chart's indicators,
// each with its settings (the legend's dialog, the sheet shut for it) and Remove, over Add indicator, which takes the sheet
// to full on a search of the Desk's catalog grouped as the Indicators dialog groups a search. A pick adds as the dialog's
// does (`addRow`) and the list is back; one picked on the chart first (`confirm` inputs) shuts the sheet.
import { Plus, Search } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { setView, useNode } from "@taji/plugin";
import { send } from "@taji/plugin/window";
import { acted } from "@taji/kit/chart/perf";
import * as G from "@taji/kit/ui/glyphs";
import PhoneSheet, { type Height } from "@taji/kit/ui/Sheet";
import { removeIndicator } from "./acts";
import { addRow, catalogOf, matched, PROFILE, type CatalogRow } from "./Catalog";
import { editIndicator } from "./IndicatorSettings";
import type { Binding } from "./looks";

export default function IndicatorSheet({ chart, open, onClose }: { chart: string; open: boolean; onClose: () => void }) {
  const [adding, setAdding] = useState(false);
  const [height, setHeight] = useState<Height>("half");
  const [query, setQuery] = useState("");
  const bound = useNode<Binding[]>(open ? `${chart}/indicators` : null).data ?? [];
  const profiled = useNode<{ profile?: boolean }>(open ? `${chart}/view` : null).data?.profile ?? false;
  const rows = useNode<CatalogRow[]>(open && adding ? catalogOf(chart) : null).data ?? [];
  const groups = matched(rows, query);
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (adding) search.current?.focus({ preventScroll: true });
  }, [adding]);
  const list = () => {
    setAdding(false);
    setQuery("");
    setHeight("half");
  };
  const shut = () => {
    list();
    onClose();
  };
  const pick = (row: CatalogRow) => {
    if (addRow(chart, row) === null) return shut();
    list();
  };
  const remove = (name: string, act: () => void) => (
    <button type="button" className="ind-x" data-eid="ph.ind.remove" aria-label={`Remove ${name}`} onClick={act}>
      <G.Trash size={20} strokeWidth={1.6} />
    </button>
  );

  return (
    <PhoneSheet open={open} height={height} onHeight={setHeight} onClose={shut} title={adding ? "Add indicator" : "Indicators"}>
      {adding ? (
        <div className="ind-sheet" data-eid="ph.ind.add.list">
          <label className="ind-well">
            <Search size={18} strokeWidth={1.75} aria-hidden="true" />
            <input
              ref={search}
              type="search"
              data-eid="ph.ind.search"
              aria-label="Search indicators"
              placeholder="Search indicators"
              autoComplete="off"
              spellCheck={false}
              enterKeyHint="go"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          {groups.map((group) => (
            <div key={group.name} role="group" aria-label={group.name}>
              <h3 className="ind-head">{group.name}</h3>
              {group.rows.map((row) => (
                <button type="button" key={row.name} className="ind-pick" data-eid="ph.ind.pick" data-name={row.name} disabled={row === PROFILE && profiled} onClick={() => pick(row)}>
                  {row.title}
                </button>
              ))}
            </div>
          ))}
          {rows.length > 0 && groups.length === 0 && <p className="ind-none">No indicator matches “{query.trim()}”</p>}
        </div>
      ) : (
        <div className="ind-sheet" data-eid="ph.ind">
          {bound.length === 0 && !profiled && <p className="ind-none">No indicators on this chart</p>}
          {bound.map(({ id, definition: { source } }) => (
            <div key={id} className="ind-row" data-eid="ph.ind.row" data-id={id}>
              <span className="ind-name">{source}</span>
              <button
                type="button"
                className="ind-x"
                data-eid="ph.ind.settings"
                aria-label={`Settings for ${source}`}
                onClick={() => {
                  shut();
                  editIndicator(id);
                }}
              >
                <G.Gear size={20} strokeWidth={1.5} />
              </button>
              {remove(source, () => {
                acted("indicator_remove");
                void send(removeIndicator(chart, id));
              })}
            </div>
          ))}
          {profiled && (
            <div className="ind-row" data-eid="ph.ind.row">
              <span className="ind-name">{PROFILE.title}</span>
              {remove(PROFILE.title, () => void send(setView(chart, { profile: false })))}
            </div>
          )}
          <button
            type="button"
            className="ind-add"
            data-eid="ph.ind.add"
            onClick={() => {
              setAdding(true);
              setHeight("full");
            }}
          >
            <Plus size={18} strokeWidth={1.75} aria-hidden="true" />
            Add indicator
          </button>
        </div>
      )}
    </PhoneSheet>
  );
}
