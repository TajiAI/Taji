// The `taji.levels` pane (`engine/crates/taji/src/stock_panes.rs` `LevelsProps`): a chart's named levels, high to low, each
// with its distance from the chart's last close and whether a study on the Desk tested it (`desk/<id>/badge`).
// An indicator level draws "—": a binding's values stream inside the chart plugin, not through `@taji/plugin`.
import { latestRow, useBarsPick, useNode, useNodes, useProductEach, type BarsNode, type PaneProps, type Product, type RowsBody } from "@taji/plugin";
import { LevelTable, type Tone } from "@taji/plugin/kit";
import type { Verdict } from "@taji/kit/ui/Badge";
import "./levels.css";

type ColumnLevel = { label: string; tone: Tone; product: string; words?: Record<string, string>; column: string };
type IndicatorLevel = { label: string; tone: Tone; indicator: string; output: string };
export type Level = ColumnLevel | IndicatorLevel;
export type LevelsProps = { chart: number; levels: Level[]; title?: string | null };

const propsOf = (raw: unknown): LevelsProps | null => (raw !== null && typeof raw === "object" && "levels" in raw ? (raw as LevelsProps) : null);
const isColumn = (level: Level): level is ColumnLevel => "column" in level;

/** `badge?…` for the level's own subject: a column with its words (never `symbols`, the route's 400), an indicator by name. */
const badgeQuery = (level: Level) => new URLSearchParams(isColumn(level) ? { product: level.product, column: level.column, ...level.words } : { indicator: level.indicator }).toString();

/** Null too for a left series' rows (`kept`): their close is an old one. */
const lastClose = (node: Pick<BarsNode, "rows" | "kept"> | undefined) => (node?.kept ? null : (node?.rows?.at(-1)?.c ?? null));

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

  const rows = levels.map((level, i) => {
    const read = asks[i] ? reads[paths.indexOf(asks[i])]?.data : undefined;
    const value = isColumn(level) ? latestRow(read?.rows ?? [], level)?.[level.column] : undefined;
    const price = value === null || value === undefined ? NaN : Number(value);
    return { label: level.label, tone: level.tone, price: Number.isFinite(price) ? price : null, badge: badges[i]?.data ?? null };
  });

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
      <LevelTable last={last} item={symbol ?? undefined} rows={rows} />
    </section>
  );
}
