// A script's tables (`drawings.tables`) and cards (`drawings.cards`), each fixed in one of nine places in its binding's region of
// the plot: an overlay's the price region, a subplot's its strip. Tables sit under the canvas and follow `show.tables`; cards sit
// over it and follow the binding's eye and the interval alone. Text sizes are fixed words, never scaled with the pane; one larger
// than its region overflows it, clipped by the plot. A card's figures are numbers the window formats from their unit.
import type { CSSProperties } from "react";
import { unitText } from "@taji/plugin/layer";
import { byBinding, cssOf, type Indicator, type ScriptCard, type ScriptTable } from "./marks";
import type { Strip } from "./draw";
import "./tables.css";

type Props = {
  indicators: Indicator[];
  /** Each indicator's strip, -1 over the price; `bands` are the strips' places in the plot. */
  strips: number[];
  bands: Strip[];
  /** The bindings the legend's eye hides. */
  hidden: ReadonlySet<string>;
  /** A price as the chart prints it. */
  price: (v: number) => string;
};

type Placed<T> = { id: string; name: string; region: CSSProperties | undefined; items: T[] };

export default function ScriptTables({ indicators, strips, bands, hidden, price }: Props) {
  const tables: Placed<ScriptTable>[] = [];
  const cards: Placed<ScriptCard>[] = [];
  for (const { id, outputs } of byBinding(indicators)) {
    const { indicator, n } = outputs[0]!;
    const meta = indicator.meta;
    if (!meta || !meta.show.interval || hidden.has(id)) continue;
    const k = strips[n]!;
    const band = k < 0 ? null : bands[k];
    if (band === undefined || (band && band.h <= 0)) continue;
    // The price region is the pane's `View.priceTop`/`priceH`, which `.chart` carries as `--main-top`/`--main-below` (tables.css).
    const region: CSSProperties | undefined = band ? { top: band.top, height: band.h } : undefined;
    const [shownTables, shownCards] = [meta.drawings?.tables ?? [], meta.drawings?.cards ?? []];
    if (shownTables.length > 0 && meta.show.tables) tables.push({ id, name: meta.name, region, items: shownTables });
    if (shownCards.length > 0) cards.push({ id, name: meta.name, region, items: shownCards });
  }
  return (
    <>
      {tables.length > 0 && (
        <div className="script-tables" data-eid="pane.tables">
          {tables.map(({ id, region, items }) => (
            <div className="st-region" key={id} style={region} data-price={region ? undefined : true} data-binding={id}>
              {items.map((table) => (
                <Table key={table.position} table={table} />
              ))}
            </div>
          ))}
        </div>
      )}
      {cards.length > 0 && (
        <div className="script-cards">
          {cards.map(({ id, name, region, items }) => (
            <div className="st-region" key={id} style={region} data-price={region ? undefined : true} data-binding={id}>
              {items.map((card) => (
                <Card key={card.position} card={card} name={name} price={price} />
              ))}
            </div>
          ))}
        </div>
      )}
    </>
  );
}

function Table({ table }: { table: ScriptTable }) {
  const at = new Map(table.cells.map((cell) => [`${cell.row}:${cell.column}`, cell]));
  const line = cssOf(table.border);
  return (
    <div
      className="st-table"
      data-pos={table.position}
      style={{ gridTemplateColumns: `repeat(${table.columns}, auto)`, background: cssOf(table.bg), outline: table.frame && table.frame_width > 0 ? `${table.frame_width}px solid ${cssOf(table.frame)}` : undefined }}
    >
      {Array.from({ length: table.rows * table.columns }, (_, i) => {
        const [row, column] = [Math.floor(i / table.columns), i % table.columns];
        const cell = at.get(`${row}:${column}`);
        return (
          <span
            key={i}
            className="st-cell"
            data-size={cell?.size ?? "normal"}
            style={{
              color: cssOf(cell?.color),
              background: cssOf(cell?.bg),
              textAlign: cell?.halign,
              borderLeft: line && column > 0 ? `1px solid ${line}` : undefined,
              borderTop: line && row > 0 ? `1px solid ${line}` : undefined,
            }}
          >
            {cell?.text}
          </span>
        );
      })}
    </div>
  );
}

function Card({ card, name, price }: { card: ScriptCard; name: string; price: (v: number) => string }) {
  const head = [card.caption, card.estimate && "estimate"].filter(Boolean).join(" · ");
  const glyph = card.pill?.tone === "positive" ? "+" : card.pill?.tone === "negative" ? "−" : null;
  return (
    <section className="st-card" data-pos={card.position} data-eid="pane.card" aria-label={`${name} card`} style={{ "--few": Math.min(4, card.values.length), "--all": card.values.length } as CSSProperties}>
      {(card.pill || head) && (
        <header>
          {card.pill && (
            <span className="st-pill" data-tone={card.pill.tone}>
              {glyph && <i>{glyph}</i>}
              {card.pill.text}
            </span>
          )}
          {head && <span>{head}</span>}
        </header>
      )}
      <dl>
        {card.values.map((one, i) => {
          const { text, suffix } = unitText(one.value, one.unit, one.signed, price);
          return (
            <div key={i}>
              <dt>{one.label}</dt>
              <dd>
                {text}
                {suffix && <small>{suffix}</small>}
              </dd>
            </div>
          );
        })}
      </dl>
    </section>
  );
}
