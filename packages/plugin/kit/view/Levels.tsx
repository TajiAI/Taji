// Named prices high to low: `Levels` off the products its bindings name, `LevelTable` off figures already read.
import Badge, { type Verdict } from "@taji/kit/ui/Badge";
import { decimalNumber } from "../../index";
import { Figures, Waiting, type Binding } from "./parts";
import "@taji/kit/ui/said.css";
import "./levels.css";

export type Tone = "up" | "down" | "accent" | "blue" | "muted";

const PRICE = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const DISTANCE = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: "exceptZero" });
const distance = (d: number) => DISTANCE.format(d).replace("-", "−");

/** The levels high to low, each with its distance from `last`; one with no price after the priced ones, in its given order.
 *  With no `badge` on any, the price stands in the badge's place. */
export function LevelTable({ last, rows }: { last: number | null; rows: { label: string; tone?: Tone; price: number | null; badge?: Verdict | null }[] }) {
  const tested = rows.some((row) => row.badge !== undefined);
  const sorted = rows.map((row, i) => ({ ...row, i })).sort((a, b) => (b.price ?? -Infinity) - (a.price ?? -Infinity) || a.i - b.i);
  return (
    <table className="lvl-table">
      <thead className="said-unseen">
        <tr>
          <th scope="col">Level</th>
          <th scope="col">Distance from the last {tested ? "close" : "price"}</th>
          <th scope="col">{tested ? "Tested" : "Price"}</th>
        </tr>
      </thead>
      <tbody>
        {sorted.map(({ label, tone = "muted", price, badge, i }) => (
          <tr key={i} data-eid="stock.levels.row">
            <th scope="row">
              <i className="lvl-swatch" data-tone={tone} aria-hidden />
              {label}
            </th>
            <td data-eid="stock.levels.distance">{price !== null && last !== null ? distance(price - last) : "—"}</td>
            <td>{tested ? <Badge badge={badge ?? null} /> : price === null ? "—" : PRICE.format(price)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** Named prices, each a column of a product's latest row, with its distance from `price`. */
export function Levels({ price, levels }: { price: Binding; levels: { label: string; tone?: Tone; value: Binding }[] }) {
  const of = [price, ...levels.map((level) => level.value)];
  return (
    <Figures of={of}>
      {(figures) => {
        const failed = figures.findIndex((figure) => figure.error);
        if (failed >= 0) return <Waiting label="The levels" of={{ product: of[failed]!.product ?? "" }} error={figures[failed]!.error} pending={false} />;
        return <LevelTable last={decimalNumber(figures[0]?.value)} rows={levels.map(({ label, tone }, i) => ({ label, tone, price: decimalNumber(figures[i + 1]?.value) }))} />;
      }}
    </Figures>
  );
}
