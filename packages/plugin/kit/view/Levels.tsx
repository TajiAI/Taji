// Named prices high to low: `Levels` off the products its bindings name, `LevelTable` off figures already read.
import Badge, { type Verdict } from "@taji/kit/ui/Badge";
import { OffChip } from "@taji/kit/ui/DelayedChip";
import { decimalNumber } from "../../index";
import { digitsOf, minus, priceDigits } from "./figures";
import { Figures, Waiting, type Binding } from "./parts";
import "@taji/kit/ui/said.css";
import "./levels.css";

export type Tone = "up" | "down" | "accent" | "blue" | "muted";

/** The levels high to low, each with its distance from `last`; one with no price after the priced ones, in its given order.
 *  With no `badge` on any, the price stands in the badge's place. All print at the decimals of the finest, by the `item` they are prices of. */
export function LevelTable({ last, rows, item }: { last: number | null; item?: string; rows: { label: string; tone?: Tone; price: number | null; badge?: Verdict | null }[] }) {
  const tested = rows.some((row) => row.badge !== undefined);
  const prices = [last, ...rows.map((row) => row.price)].filter((price) => price !== null);
  const digits = Math.max(2, ...prices.map((price) => priceDigits(price, item)));
  const [figure, distance] = [digitsOf(digits), digitsOf(digits, true)];
  const sorted = rows.map((row, i) => ({ ...row, i })).sort((a, b) => (b.price ?? -Infinity) - (a.price ?? -Infinity) || a.i - b.i);
  return (
    <div className="lvl-box">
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
              <td data-eid="stock.levels.distance">{price !== null && last !== null ? minus(distance.format(price - last)) : "—"}</td>
              <td>{tested ? <Badge badge={badge ?? null} /> : price === null ? "—" : minus(figure.format(price))}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/** Named prices, each a column of a product's latest row, with its distance from `price`. */
export function Levels({ price, levels }: { price: Binding; levels: { label: string; tone?: Tone; value: Binding }[] }) {
  const of = [price, ...levels.map((level) => level.value)];
  return (
    <Figures of={of}>
      {(figures) => {
        const failed = figures.findIndex((figure) => figure.error);
        const lapsed = figures.find((figure) => figure.lapsed !== null)?.lapsed ?? null;
        return (
          <div className={figures.some((figure) => figure.held) ? "vw-held" : undefined} style={{ width: "100%" }}>
            {failed >= 0 ? (
              <Waiting label="The levels" of={{ product: of[failed]!.product ?? "" }} error={figures[failed]!.error} pending={false} />
            ) : (
              <LevelTable last={decimalNumber(figures[0]?.value)} item={figures[0]?.item} rows={levels.map(({ label, tone }, i) => ({ label, tone, price: decimalNumber(figures[i + 1]?.value) }))} />
            )}
            {lapsed !== null && <OffChip eid="view.off" lapsed why={lapsed} />}
          </div>
        );
      }}
    </Figures>
  );
}
