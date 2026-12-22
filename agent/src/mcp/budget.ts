// Fits a `get_` answer to the agent's context: Claude Code warns at 10,000 tokens and Codex cuts
// there (bytes / 4), so an answer is at most ANSWER_BYTES. A span is re-read at the `limit` that
// fits, so the kernel's own `meta.cursor` continues it; what is still over is cut into pages the
// bridge holds under `meta.cursor`, with the kernel's cursor rules (read once, gone after 60 s): by
// its `rows`, a bare list's entries as `rows`, or by its top-level keys where it has neither (the root grows with
// every plugin and Desk), a list too long for a page going on under its key.
export const ANSWER_BYTES = 24_000;
const IDLE_MS = 60_000;
/** A re-ask aims under the budget: rows are uneven. */
const HEADROOM = 0.9;

export type Body = { meta?: Record<string, unknown>; rows?: unknown[]; [key: string]: unknown };
type Ask = (args: Record<string, unknown>) => Promise<Body>;
/** A row (`key` absent), a top-level key of a body without rows, or (`entry`) one entry of the list under that key. */
type Item = { key?: string; value: unknown; entry?: true };
type Held = { body: Body; rest: Item[]; touched: number };

const held = new Map<string, Held>();

const size = (text: string): number => Buffer.byteLength(text);

/** The `get/` products whose words include `limit` (`DataProduct::takes`, `get/series`): the kernel refuses it from any other. */
export const LIMITED = new Set([
  "bars", "trades", "quotes", "depth", "imbalance", "statistics", "corporate_actions", "news", "status", "screener",
  "filings", "insider_trades", "holdings", "ownership_stakes", "earnings", "search", "series",
]);

/** Where a top-N `limit` is no page size. */
const TOP_N = new Set(["screener", "search"]);

const count = (list: unknown): number =>
  typeof list === "string" ? Math.max(1, list.split(",").filter((entry) => entry.trim() !== "").length) : 1;

/**
 * The longest prefix (at least one item) of `items` whose page fits, and the rest held under a new cursor. A first
 * item whose value fits no page has it replaced by `{truncated, bytes, head}`, the start of its JSON, so the page parses
 * and keeps its cursor.
 */
function cut(body: Body, items: Item[]): string {
  const id = crypto.randomUUID();
  const page = (shown: Item[], more: boolean): Body => {
    const meta = { ...body.meta };
    if (more) meta.cursor = id;
    const head = more || body.meta ? { meta } : {};
    if (shown[0]!.key === undefined) return { ...body, ...head, rows: shown.map((item) => item.value) };
    const keyed: Record<string, unknown> = {};
    for (const { key, value, entry } of shown) {
      if (entry) ((keyed[key!] ??= []) as unknown[]).push(value);
      else keyed[key!] = value;
    }
    return { ...keyed, ...head };
  };
  const fits = (shown: Item[]) => size(JSON.stringify(page(shown, shown.length < items.length))) <= ANSWER_BYTES;
  const { key, value: list, entry } = items[0]!;
  if (key !== undefined && !entry && Array.isArray(list) && list.length > 0 && !fits(items.slice(0, 1))) {
    items = [...list.map((value): Item => ({ key, value, entry: true })), ...items.slice(1)];
  }
  if (!fits(items.slice(0, 1))) {
    const text = JSON.stringify(items[0]!.value);
    const stand = (head: number) => ({ ...items[0], value: { truncated: true, bytes: size(text), head: text.slice(0, head) } });
    let [low, high] = [0, text.length];
    while (low < high) {
      const mid = Math.ceil((low + high) / 2);
      if (fits([stand(mid)])) low = mid;
      else high = mid - 1;
    }
    items = [stand(low), ...items.slice(1)];
  }
  let low = 1;
  let high = items.length;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (fits(items.slice(0, mid))) low = mid;
    else high = mid - 1;
  }
  if (low < items.length) held.set(id, { body, rest: items.slice(low), touched: Date.now() });
  return JSON.stringify(page(items.slice(0, low), low < items.length));
}

export async function fit(
  product: string,
  takes: string[],
  args: Record<string, unknown>,
  ask: Ask,
): Promise<string> {
  const now = Date.now();
  for (const [id, entry] of held) if (now - entry.touched >= IDLE_MS) held.delete(id);
  const next = typeof args.cursor === "string" ? held.get(args.cursor) : undefined;
  if (next !== undefined) {
    held.delete(args.cursor as string);
    return cut(next.body, next.rest);
  }
  // The kernel's get/series refuses `cursor`: an id not held is answered as its 410 would be.
  if (product === "series" && args.cursor !== undefined) {
    throw new Error(JSON.stringify({ error: "cursor_expired", reason: "cursor expired" }));
  }

  let body = await ask(args);
  const text = JSON.stringify(body);
  if (size(text) <= ANSWER_BYTES) return text;
  if (Array.isArray(body)) return cut({}, body.map((value) => ({ value })));
  if (!Array.isArray(body.rows) || body.rows.length === 0) {
    if (body === null || typeof body !== "object") return text;
    const keys = Object.entries(body).filter(([key]) => key !== "meta");
    return keys.length === 0 ? text : cut(body, keys.map(([key, value]) => ({ key, value })));
  }
  const room = ANSWER_BYTES - size(JSON.stringify({ ...body, rows: [] }));
  if (room < 0) return text;

  const spans = args.from !== undefined || product === "bars" || product === "series";
  if (args.cursor === undefined && args.hold === undefined && takes.includes("limit") && !TOP_N.has(product) && spans) {
    const per = (size(text) - size(JSON.stringify({ ...body, rows: [] }))) / body.rows.length;
    const n = Math.max(1, Math.floor((HEADROOM * room) / per / count(args.symbols ?? args.names)));
    body = await ask({ ...args, limit: n });
    body.meta = { ...body.meta, fit: n };
    const again = JSON.stringify(body);
    if (size(again) <= ANSWER_BYTES || !Array.isArray(body.rows) || body.rows.length === 0) return again;
  }
  return cut(body, (body.rows as unknown[]).map((value) => ({ value })));
}
