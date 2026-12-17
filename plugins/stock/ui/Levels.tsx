// The `taji.levels` pane (`engine/crates/taji/src/stock_panes.rs` `LevelsProps`): a chart's named levels, high to low, each
// with its distance from the chart's last close and whether a study on the Desk tested it (`desk/<id>/badge`).
// An indicator level draws "—": a binding's values stream inside the chart plugin, not through `@taji/plugin`.
import { useBarsPick, useNode, useNodes, useProductEach, type PaneProps, type Product, type RowsBody } from "@taji/plugin";
import Badge, { type Verdict } from "@taji/kit/ui/Badge";
import "@taji/kit/ui/said.css";
import "./levels.css";

export type Tone = "up" | "down" | "accent" | "blue" | "muted";
type ColumnLevel = { label: string; tone: Tone; product: string; words?: Record<string, string>; column: string };
type IndicatorLevel = { label: string; tone: Tone; indicator: string; output: string };
export type Level = ColumnLevel | IndicatorLevel;
export type LevelsProps = { chart: number; levels: Level[]; title?: string | null };

const propsOf = (raw: unknown): LevelsProps | null => (raw !== null && typeof raw === "object" && "levels" in raw ? (raw as LevelsProps) : null);
const isColumn = (level: Level): level is ColumnLevel => "column" in level;

/** `badge?…` for the level's own subject: a column with its words (never `symbols`, the route's 400), an indicator by name. */
const badgeQuery = (level: Level) => new URLSearchParams(isColumn(level) ? { product: level.product, column: level.column, ...level.words } : { indicator: level.indicator }).toString();

const DISTANCE = new Intl.NumberFormat("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: "exceptZero" });
const distance = (d: number) => DISTANCE.format(d).replace("-", "−");

const lastClose = (node: { rows?: { c: number }[] } | undefined) => node?.rows?.at(-1)?.c ?? null;

export default function Levels({ deskId, props: raw }: PaneProps) {
  const props = propsOf(raw);
  const chart = props && deskId ? `desk/${deskId}/chart/${props.chart}` : null;
  const symbol = useNode<{ symbol: string | null }>(chart ? `${chart}/view` : null).data?.symbol ?? null;
  const last = useBarsPick(chart, lastClose);
  const levels = props?.levels ?? [];
  // One read per product and words: the walls of one product share its latest row.
  const asks = levels.map((level) => (isColumn(level) && symbol !== null ? `${level.product}?${new URLSearchParams({ ...level.words, symbols: symbol })}` : null));
  const paths = [...new Set(asks.filter((ask) => ask !== null))];
  const reads = useProductEach<RowsBody>(paths.map((path) => ({ product: path.split("?")[0] as Product, query: path.split("?")[1]! })));
  const badges = useNodes<Verdict>(deskId ? levels.map((level) => `desk/${deskId}/badge?${badgeQuery(level)}`) : []);

  const rows = levels
    .map((level, i) => {
      const read = asks[i] ? reads[paths.indexOf(asks[i])]?.data : undefined;
      const value = isColumn(level) ? read?.rows.at(-1)?.[level.column as never] : undefined;
      const price = value === null || value === undefined ? NaN : Number(value);
      return { level, price: Number.isFinite(price) ? price : null, badge: badges[i]?.data ?? null, i };
    })
    // High to low; a level with no price after the priced ones, in the props' order.
    .sort((a, b) => (b.price ?? -Infinity) - (a.price ?? -Infinity) || a.i - b.i);

  if (!props) {
    return (
      <section className="lvl" data-eid="stock.levels">
        <p className="lvl-empty" data-eid="stock.levels.empty">
          No levels yet: ask your agent for some
        </p>
      </section>
    );
  }
  return (
    <section className="lvl" data-eid="stock.levels">
      <table className="lvl-table">
        <thead className="said-unseen">
          <tr>
            <th scope="col">Level</th>
            <th scope="col">Distance from the last close</th>
            <th scope="col">Tested</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(({ level, price, badge, i }) => (
            <tr key={i} data-eid="stock.levels.row">
              <th scope="row">
                <i className="lvl-swatch" data-tone={level.tone} aria-hidden />
                {level.label}
              </th>
              <td data-eid="stock.levels.distance">{price !== null && last !== null ? distance(price - last) : "—"}</td>
              <td>
                <Badge badge={badge} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
