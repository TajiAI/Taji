import { useRef, useState } from "react";

/** The rows shown while a sort is held: `order` (the true sorted order) in the places of `ids` (the order last shown),
 *  null `ids` taking `order` as it is. A row keeps its held place within its block (a `head` row and the rows under it,
 *  as `order` has them); a row that leaves is dropped; a row that joins, or moved to another block, goes after the row
 *  `order` puts before it. `stale` when the rows shown differ from `order`. */
export function held<T>(
  ids: readonly string[] | null,
  order: readonly T[],
  id: (row: T) => string,
  head: (row: T) => boolean = () => false,
): { rows: T[]; stale: boolean } {
  if (!ids) return { rows: [...order], stale: false };
  const heads = new Set(order.filter(head).map(id));
  const was = new Map<string, { under: string | null; at: number }>();
  let under: string | null = null;
  ids.forEach((key, at) => (heads.has(key) ? (under = key) : was.set(key, { under, at })));
  const blocks: { head: T | null; rows: T[] }[] = [{ head: null, rows: [] }];
  for (const row of order) head(row) ? blocks.push({ head: row, rows: [] }) : blocks.at(-1)!.rows.push(row);
  const rows = blocks.flatMap(({ head: top, rows: block }) => {
    const key = top && id(top);
    const placed = block.filter((row) => was.get(id(row))?.under === key).sort((a, b) => was.get(id(a))!.at - was.get(id(b))!.at);
    const kept = new Set(placed);
    for (const [i, row] of block.entries())
      if (!kept.has(row)) placed.splice(i === 0 ? 0 : placed.indexOf(block[i - 1]!) + 1, 0, row);
    return top ? [top, ...placed] : placed;
  });
  return { rows, stale: rows.some((row, i) => row !== order[i]) };
}

/** `order` held as it stood when `sort` last changed (a head click); null `sort` shows `order` as it is. `click` is a
 *  head's: on the sorted head while stale it re-sorts in the same direction, else it runs the caller's own `step`. */
export function useHeld<T>(order: readonly T[], sort: unknown, id: (row: T) => string, head?: (row: T) => boolean) {
  const [clicks, setClicks] = useState(0);
  const last = useRef<{ sort: unknown; clicks: number; ids: string[] } | null>(null);
  const was = last.current;
  const ids = sort !== null && was && Object.is(was.sort, sort) && was.clicks === clicks ? was.ids : null;
  const { rows, stale } = held(ids, order, id, head);
  // Written in render: the same order gives the same ids, so a repeated render holds what the first one did.
  last.current = { sort, clicks, ids: rows.map(id) };
  const click = (sorted: boolean, step: () => void) => (sorted && stale ? setClicks((n) => n + 1) : step());
  return { rows, stale, click };
}
