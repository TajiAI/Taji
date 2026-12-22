// `data/coverage/equity`'s `extend` as the kernel derives it (`wire/coverage.rs` `class_read`): per product, the unlinked
// providers whose reads serve it, in the data rows' order, `kinds` on fundamentals. The scene's own `data/coverage` rows
// say who is linked, so the lanes and the list agree whatever a scene links; bars rows keep the scene's hand lanes.
import type { Coverage, CoverageRow } from "../../src/data/model";

type DataRow = { provider: string; class: string; linked: boolean; cost: string; kinds?: string[]; reads: { history: string[] } | null };

export function equityLanes(lanes: Coverage, flat: { data: DataRow[] }): Coverage {
  const unlinked = flat.data.filter((row) => row.class === "equity" && !row.linked);
  const extend = (product: string) =>
    unlinked
      .filter((row) => row.reads?.history.includes(product))
      .map((row) => ({ link: row.provider, from: null, cost: row.cost as "free" | "plan" | "metered", history: "range" as const, ...(product === "fundamentals" ? { kinds: row.kinds ?? [] } : {}) }));
  const products = [...new Set([...lanes.rows.map((row) => row.product), ...unlinked.flatMap((row) => row.reads?.history ?? [])])].filter((product) => product !== "bars");
  const held = lanes.rows.filter((row) => row.product === "bars");
  const rows = products.map((product): CoverageRow => {
    const row = lanes.rows.find((one) => one.product === product);
    return { ...(row ?? { product, granularity: null, from: null, sources: [] }), extend: extend(product) };
  });
  return { ...lanes, rows: [...held, ...rows] };
}
