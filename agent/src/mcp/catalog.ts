// The kernel's route catalog (`GET /read/routes`) as seven tools, so an agent finds any route, reads any `GET`,
// posts any `POST` and waits on any path without a tool per route: `describe`, `read`, `wait`, and one write tool
// per row `effect` (`TOOL_OF`), since clients key their approval rules on tool names.
import type { components } from "@taji/wire";
import { ANSWER_BYTES, type Body, fit, LIMITED } from "./budget";
import { hear } from "./provenance";
import type { Act, Answer, Image, Listed, Tool, Wait, Wire } from "./wire";

/** `GET /read/routes`. */
type Catalog = components["schemas"]["Catalog"];

/** One row of `GET /read/routes`. */
export type Row = components["schemas"]["Route"];

export type Effect = components["schemas"]["Effect"];

export const TOOL_OF = { read: "read", write: "call", asks: "commit", stage: "stage", order: "order" } as const;

/** The scope the caller's token holds: `agent` for `agent-token`, `local` for `wire-token`. */
export type Scope = Extract<components["schemas"]["Scope"], "agent" | "local">;

const READS = { destructiveHint: false, readOnlyHint: true } as const;

/** A read of Taji's own catalog or frames: nothing beyond it. */
const LOCAL_READS = { ...READS, openWorldHint: false } as const;

/** How long `wait` blocks when not told. */
const WAIT_MS = 15_000;

/** How many rows `describe q` answers. */
const MATCHES = 40;

/** Each wire's catalog, read once (it is 700 KB) and again only by `find`. */
const kept = new WeakMap<Wire, Catalog>();

type OpenApi = {
  components: { schemas: Record<string, unknown> };
  paths?: Record<string, Record<string, { tags?: string[] }>>;
  tags?: { name: string; description?: string }[];
};

const specs = new WeakMap<Wire, OpenApi>();

async function openapi(wire: Wire): Promise<OpenApi> {
  const held = specs.get(wire);
  if (held) return held;
  const { status, body } = await wire.read("openapi");
  if (status !== 200) throw new Error(JSON.stringify(body));
  const doc = body as OpenApi;
  specs.set(wire, doc);
  return doc;
}

/** The shared rules from `read/openapi` joined onto a data product's `doc` when `prose: true`: each `####`
 * section of its area's description, but one headed by a word (`` `cursor` ``, `` `hold` ``) only where
 * the route takes that word. */
function withShared(row: Row, doc: OpenApi | undefined): string {
  const names = doc?.paths?.[row.route]?.[row.method.toLowerCase()]?.tags;
  if (!names?.length || !doc?.tags?.length) return row.doc;
  const takes = (row.schema as { properties?: Record<string, unknown> } | undefined)?.properties ?? {};
  const byName = new Map(doc.tags.map((t) => [t.name, t.description ?? ""]));
  const shared = names
    .flatMap((name) => (byName.get(name) ?? "").split(/^#### /m).slice(1))
    .filter((section) => {
      const word = /^`(\w+)`/.exec(section)?.[1];
      return word === undefined || word in takes;
    })
    .map((section) => `#### ${section.trim()}`);
  return shared.length > 0 ? [row.doc, ...shared].join("\n\n") : row.doc;
}

/** `wire`'s catalog, read when none is kept or when `fresh`. */
export async function catalog(wire: Wire, fresh = false): Promise<Catalog> {
  const held = kept.get(wire);
  if (held && !fresh) return held;
  const { status, body } = await wire.read("routes");
  if (status !== 200) throw new Error(JSON.stringify(body));
  kept.set(wire, body as Catalog);
  return body as Catalog;
}

/** A row's route as a matcher of a path: `<x>` one segment, `<path>` and `…` anything. */
function pattern(route: string): RegExp {
  const source = route
    .replace(/[.*+?^$()|[\]{}\\]/g, "\\$&")
    .replace(/<path>/g, ".+")
    .replace(/<[^>]+>/g, "[^/]+")
    .replace(/…/g, ".*");
  return new RegExp(`^${source}$`);
}

/** `route` as a path: a leading `/`, no query. */
const pathOf = (route: string) => `/${route.replace(/^\//, "")}`.split("?")[0] as string;

/** The rows `route` names: the one spelled so, else every row whose route matches it. */
function named(rows: Row[], route: string): Row[] {
  const path = pathOf(route);
  const spelled = rows.filter((row) => row.route === path);
  return spelled.length > 0 ? spelled : rows.filter((row) => pattern(row.route).test(path));
}

/** The rows `route` names, the catalog read again once when the kept one has none: a plugin installs while Taji runs. */
async function find(wire: Wire, route: string): Promise<Row[]> {
  const found = named((await catalog(wire)).rows, route);
  return found.length > 0 ? found : named((await catalog(wire, true)).rows, route);
}

/** A word's stem, so `alert` finds `alerts`, `watch` `watches` and `draw` `drawing`. */
const stem = (word: string): string =>
  word.length <= 3
    ? word
    : word
        .replace(/ies$/, "y")
        .replace(/(ch|sh|x|ss)es$/, "$1")
        .replace(/([^s])s$/, "$1")
        .replace(/(...)ing$/, "$1");

const words = (text: string): Set<string> => new Set((text.toLowerCase().match(/[a-z0-9]+/g) ?? []).map(stem));

/** The tool that calls `row` for `scope`, else `none`. */
const toolOf = (row: Row, scope: Scope): string => (row.effect && row.scopes.includes(scope) ? TOOL_OF[row.effect] : "none");

const line = (row: Row, scope: Scope) =>
  `${row.method} ${row.route} — ${row.summary} → ${toolOf(row, scope)}${row.plugin ? ` [${row.plugin}]` : ""}`;

/** The index: the rows a tool calls for `scope`, grouped by method and parent path, in catalog order. */
function index({ rows, refusals }: Catalog, scope: Scope): string {
  const groups = new Map<string, { method: string; parent: string; routes: string[]; tools: Set<string>; plugin?: string }>();
  for (const row of rows) {
    if (toolOf(row, scope) === "none") continue;
    const cut = row.route.lastIndexOf("/");
    const [parent, last] = [row.route.slice(0, cut), row.route.slice(cut + 1)];
    const key = `${row.method} ${parent} ${row.plugin ?? ""}`;
    const group = groups.get(key) ?? { method: row.method, parent, routes: [], tools: new Set(), plugin: row.plugin };
    group.routes.push(last);
    group.tools.add(toolOf(row, scope));
    groups.set(key, group);
  }
  const lines = [...groups.values()].map(({ method, parent, routes, tools, plugin }) => {
    const path = routes.length === 1 ? `${parent}/${routes[0]}` : `${parent}/{${routes.join(",")}}`;
    return `${method} ${path} → ${[...tools].join(", ")}${plugin ? ` [${plugin}]` : ""}`;
  });
  lines.push(`every route may also refuse: ${refusals.map(({ status, code }) => `${status} ${code}`).join(", ")}`);
  lines.push("describe {under: <a line's path before its braces>} lists them, {route} documents one, {q} searches");
  return lines.join("\n");
}

/** The rows at `under` or below it. */
const below = (rows: Row[], under: string): Row[] => {
  const path = pathOf(under).replace(/\/$/, "");
  return rows.filter((row) => row.route === path || row.route.startsWith(`${path}/`));
};

/** Room kept in a page for its closing line, at four digits of page and of count. */
const TAIL_ROOM = Buffer.byteLength("\n[page 9999 of 9999: describe again with page: 10000]");

/** Page `page` of `text` in pages of at most ANSWER_BYTES, each cut on a character and closed by its place. */
export function paged(text: string, page: number): string {
  const bytes = Buffer.from(text);
  if (bytes.length <= ANSWER_BYTES && page === 1) return text;
  const starts = [0];
  while (true) {
    let end = Math.min(starts.at(-1)! + ANSWER_BYTES - TAIL_ROOM, bytes.length);
    if (end === bytes.length) break;
    while (((bytes[end] as number) & 0xc0) === 0x80) end--;
    starts.push(end);
  }
  const m = starts.length;
  if (page > m) throw new Error(`page ${page} is past the last: the answer has ${m} page${m === 1 ? "" : "s"}`);
  const body = bytes.subarray(starts[page - 1], starts[page] ?? bytes.length).toString();
  return `${body}\n[page ${page} of ${m}${page < m ? `: describe again with page: ${page + 1}` : ""}]`;
}

/** `text` cut to ANSWER_BYTES, `note` closing it, where it is over. */
export function capped(text: string, note: string): string {
  const bytes = Buffer.from(text);
  if (bytes.length <= ANSWER_BYTES) return text;
  const tail = `\n[cut at ${ANSWER_BYTES} bytes of ${bytes.length}: ${note}]`;
  // A cut inside a character drops its broken bytes.
  const kept = new TextDecoder().decode(bytes.subarray(0, ANSWER_BYTES - Buffer.byteLength(tail))).replace(/�$/, "");
  return kept + tail;
}

/**
 * Up to MATCHES rows a tool calls for `scope` sharing a stem with `q`, best first: each stem weighs 3 in the route,
 * 2 in the summary and 1 in the doc, times its rarity across the rows, so `horizontal` outweighs `chart`; on a tie a
 * `POST` comes first, since a request names something to do, then the route of fewer words (`notes/add` before
 * `symbol_notes/add`). A row that is another's with one `/<x>` segment added and the same summary
 * (`chart/<pane>/…`, `layouts/<lid>`) is left out: `describe {route}` reaches it.
 */
function search(rows: Row[], q: string, scope: Scope): Row[] {
  const callable = rows.filter((row) => toolOf(row, scope) !== "none");
  const fielded = callable.map((row) => ({ row, route: words(row.route), summary: words(row.summary), doc: words(row.doc) }));
  const spread = new Map<string, number>();
  for (const { route, summary, doc } of fielded) {
    for (const word of new Set([...route, ...summary, ...doc])) spread.set(word, (spread.get(word) ?? 0) + 1);
  }
  const scored = fielded.map(({ row, route, summary, doc }) => {
    let score = 0;
    for (const word of words(q)) {
      const rarity = Math.log(1 + fielded.length / (spread.get(word) ?? 1));
      score += rarity * ((route.has(word) ? 3 : 0) + (summary.has(word) ? 2 : 0) + (doc.has(word) ? 1 : 0));
    }
    return { row, score, length: route.size };
  });
  const said = new Map(callable.map((row) => [`${row.method} ${row.route}`, row.summary]));
  const twin = (row: Row) =>
    [...row.route.matchAll(/\/<[^>]+>/g)].some(
      ({ index, 0: segment }) =>
        said.get(`${row.method} ${row.route.slice(0, index) + row.route.slice(index + segment.length)}`) === row.summary,
    );
  return scored
    .filter(({ row, score }) => score > 0 && !twin(row))
    .sort(
      (a, b) =>
        b.score - a.score || Number(b.row.method === "POST") - Number(a.row.method === "POST") || a.length - b.length,
    )
    .slice(0, MATCHES)
    .map(({ row }) => row);
}

/**
 * `call`, `commit`, `stage` and `order`: `route` posted with `body` when its first `POST` row's effect is `tool`'s,
 * else a refusal naming what to do instead, nothing posted. The kernel alone refuses by scope.
 */
async function sent(wire: Wire, act: Act, tool: string, args: Record<string, unknown>): Promise<string> {
  const route = String(args.route);
  const path = pathOf(route);
  const found = await find(wire, path);
  if (found.length === 0) throw new Error(`${path}: no route of the catalog; \`describe\` lists them`);
  if (route.includes("?")) throw new Error("a `POST` takes no query: put it in `body`");
  const row = found.find((one) => one.method === "POST");
  if (!row) throw new Error(`${path} is a \`GET\`: use \`read\``);
  const owner = TOOL_OF[row.effect as Effect];
  if (owner !== tool) throw new Error(`${row.route} is \`${row.effect}\`: use \`${owner}\``);
  return capped(await act(path, args.body), "the answer goes on: `read` what it changed");
}

const ROUTED = {
  type: "object",
  required: ["route"],
  additionalProperties: false,
  properties: {
    route: { type: "string", description: "the path, ids filled in" },
    body: { type: "object", description: "the route's JSON body" },
  },
};

function writer(name: string, description: string, annotations: Listed["annotations"], act: Act): Tool {
  return { name, description, inputSchema: ROUTED, annotations, answer: (wire, args) => sent(wire, act, name, args) };
}

/** `wait`: a bounded wait on `/ws/live` for the next change under a path. */
function waiting(wait: Wait): Tool {
  return {
    name: "wait",
    description:
      "Block up to `timeout_ms` for the next change under `path` (`approvals`, `ui/cursor`, `trading/<acct>/orders`), " +
      "then `read` it: a frame is a hint, never a delta. Every answer carries `seq`; pass it as `since` and a change " +
      "between the two calls answers at once. `event` is `changed`, `failed`, `timeout`, `reread` (a change may " +
      "have been missed: read the path) or `stopped` (Taji quit).",
    inputSchema: {
      type: "object",
      required: ["path"],
      additionalProperties: false,
      properties: {
        path: {
          type: "string",
          description: "tree path; a change UNDER it counts, so `desk/<id>/chart` hears `desk/<id>/chart/view`",
        },
        timeout_ms: { type: "integer", minimum: 100, maximum: 60_000, description: `how long to block; absent = ${WAIT_MS}` },
        since: {
          type: "integer",
          minimum: 0,
          description: "an earlier answer's `seq`; absent = the next change from now",
        },
      },
    },
    answer: async (_wire, args) => {
      const at = String(args.path ?? "");
      const timeout_ms = typeof args.timeout_ms === "number" ? args.timeout_ms : WAIT_MS;
      const heard = await wait(at, timeout_ms, typeof args.since === "number" ? args.since : undefined);
      return JSON.stringify(
        heard === undefined || heard.event === "timeout" ? { event: "timeout", path: at, timeout_ms, seq: heard?.seq } : heard,
      );
    },
    annotations: LOCAL_READS,
  };
}

/**
 * The catalog's check for a `read` of `route`, then a function that sends one `GET` of it: the route's own query
 * first (left out when `bare`, for a `cursor` the kernel takes alone), then `words`.
 */
export async function reader(
  wire: Wire,
  route: string,
  scope: Scope,
): Promise<(words: Record<string, unknown>, bare?: boolean) => Promise<Answer>> {
  const path = pathOf(route);
  const found = await find(wire, path);
  const get = found.find((row) => row.method === "GET");
  if (!get) {
    const post = found[0];
    throw new Error(
      post
        ? `${post.route} is a \`POST\`: ${toolOf(post, scope) === "none" ? "no tool calls it" : `use \`${toolOf(post, scope)}\``}`
        : `${path} is no \`GET\` route of the catalog; describe lists them`,
    );
  }
  if (get.effect !== "read") throw new Error(`${get.route} is no \`read\` route: no tool reads a socket or page asset`);
  // A query spelled in `route` is kept, `words` after it.
  const inline = route.includes("?") ? route.slice(route.indexOf("?") + 1) : "";
  return (words, bare) => {
    const query = [
      bare ? "" : inline,
      ...Object.entries(words)
        .filter(([, value]) => value !== undefined)
        .map(([key, value]) => `${key}=${encodeURIComponent(String(value))}`),
    ]
      .filter(Boolean)
      .join("&");
    return wire.get(query ? `${path}?${query}` : path);
  };
}

/**
 * A `read` without the 24 KB budget, for a caller that holds the answer itself (the CLI's file). Not `all`, an image
 * or a body with no `rows`: the one answer. Else every page behind `meta.cursor`, their rows joined under the first
 * page's `meta` less its `cursor`. A status other than 200, on any page, throws.
 */
export async function unbudgeted(
  wire: Wire,
  args: { route: string; query?: Record<string, unknown> },
  all: boolean,
  scope: Scope,
): Promise<Body | Image> {
  const ask = await reader(wire, args.route, scope);
  const page = async (words: Record<string, unknown>, bare?: boolean): Promise<Body | Image> => {
    const { status, body } = await ask(words, bare);
    if (status !== 200) throw new Error(`${status} ${JSON.stringify(body)}`);
    return body as Body | Image;
  };
  const first = await page(args.query ?? {});
  if (!all || (first as Partial<Image>).type === "image" || !Array.isArray((first as Body).rows)) return first;
  const head = first as Body;
  const rows = [...(head.rows as unknown[])];
  let cursor = head.meta?.cursor;
  while (typeof cursor === "string") {
    const next = (await page({ cursor }, true)) as Body;
    rows.push(...((next.rows as unknown[] | undefined) ?? []));
    cursor = next.meta?.cursor;
  }
  const { cursor: _, ...meta } = head.meta ?? {};
  return { ...head, meta, rows };
}

/** Rows `describe` shows from a plugin carry that plugin's text: note each for the running call's provenance. */
function shown<T extends Row[]>(rows: T): T {
  hear(rows.flatMap((row) => (row.plugin ? [`plugin; source=${row.plugin}`] : [])));
  return rows;
}

export function catalogTools(wait: Wait, act: Act, scope: Scope): Tool[] {
  return [
    {
      name: "describe",
      description:
        "Find a wire route. No arg: index (`METHOD parent/{a,b} → tool`). " +
        "`under` (path before braces): its routes. `q`: search, best first. " +
        "`route` (or matching path): `summary`, `scopes`, `effect`, `tool`, `schema` (body or typed words; each `$ref` one `describe {schema}` call), " +
        "`refusals` (the codes its row names; any route may also answer those the index ends with); " +
        "`prose: true` adds `doc`. " +
        "`schema` (`$ref`'s last segment): that `read/openapi` component. " +
        `Past ${ANSWER_BYTES} B, paged: \`page\` n.`,
      inputSchema: {
        type: "object",
        additionalProperties: false,
        properties: {
          q: { type: "string" },
          route: { type: "string" },
          prose: { type: "boolean" },
          schema: { type: "string" },
          under: { type: "string" },
          page: { type: "integer", minimum: 1, description: "which page of a long answer; absent = 1" },
        },
      },
      answer: async (wire, args) => {
        const served = await catalog(wire);
        const { rows } = served;
        const page = typeof args.page === "number" ? args.page : 1;
        if (typeof args.route === "string") {
          const found = await find(wire, args.route);
          if (found.length === 0) throw new Error(`no route matches ${args.route}; describe with \`q\` finds one`);
          const doc =
            args.prose === true && found.some((row) => !row.plugin && row.route.startsWith("/get/"))
              ? await openapi(wire)
              : undefined;
          const described = shown(found).map((row) => ({
            method: row.method,
            route: row.route,
            summary: row.summary,
            schema: row.schema ?? null,
            refusals: row.refusals,
            scopes: row.scopes,
            ...(row.plugin ? { plugin: row.plugin } : {}),
            effect: row.effect ?? null,
            tool: toolOf(row, scope),
            ...(args.prose === true ? { doc: withShared(row, doc) } : {}),
          }));
          return paged(JSON.stringify(described), page);
        }
        if (typeof args.schema === "string") {
          const component = (await openapi(wire)).components.schemas[args.schema];
          if (component === undefined) throw new Error(`no component ${args.schema} in read/openapi`);
          return paged(JSON.stringify(component), page);
        }
        if (typeof args.under === "string") {
          const under = below(rows, args.under);
          const found = under.length > 0 ? under : below((await catalog(wire, true)).rows, args.under);
          if (found.length === 0) throw new Error(`no route under ${args.under}; describe with no argument is the index`);
          return paged(shown(found).map((row) => line(row, scope)).join("\n"), page);
        }
        if (typeof args.q === "string") return paged(shown(search(rows, args.q, scope)).map((row) => line(row, scope)).join("\n"), page);
        return paged(index(served, scope), page);
      },
      annotations: LOCAL_READS,
    },
    {
      name: "read",
      description:
        "Read any `GET` route `describe` lists, its answer verbatim: JSON, an Arrow answer decoded to `{meta, rows}`, or a PNG as an image. " +
        "`route` is the path (`get/bars`, `read/desks`, `read/desk/<id>/watchlist` with the id filled in); `query` its words. " +
        `An answer past ${ANSWER_BYTES} bytes is cut into pages by its \`rows\` (a bare list's too), else its keys (a long list ` +
        "goes on under its key): call again with `cursor` alone, its `meta.cursor`, until it is absent (a page not read " +
        "within 60 s is gone); a row or key too big for a page is `{truncated, bytes, head}`. A refusal is an error: its status and the kernel's `{error, reason}`.",
      inputSchema: {
        type: "object",
        required: ["route"],
        additionalProperties: false,
        properties: {
          route: { type: "string", description: "the path, ids filled in" },
          query: {
            type: "object",
            description: "the route's query words, `{symbols: \"equity:AAPL\", timeframe: \"1m\"}`",
            additionalProperties: { type: ["string", "number", "boolean"] },
          },
          cursor: { type: "string", description: "the answer's `meta.cursor`: the next page" },
        },
      },
      answer: async (wire, args) => {
        const route = String(args.route);
        const ask = await reader(wire, route, scope);
        const path = pathOf(route);
        const isGet = path.startsWith("/get/");
        let image: Image | undefined;
        // `fit` reads and sets the kernel's words (`from`, `limit`, `cursor`) at the top level: the tool's `query` and `cursor` flattened.
        const words = { ...(args.query as Record<string, unknown> | undefined), ...(args.cursor === undefined ? {} : { cursor: args.cursor }) };
        const product = isGet ? path.slice("/get/".length) : path;
        const text = await fit(product, LIMITED.has(product) ? ["limit"] : [], words, async (asked) => {
          const { status, body } = await ask(asked);
          if (status !== 200) throw new Error(`${status} ${JSON.stringify(body)}`);
          if ((body as Partial<Image> | null)?.type === "image") image = body as Image;
          return body as Body;
        });
        return image ?? capped(text, "this route gives no cursor; ask it for less");
      },
      annotations: READS,
    },
    writer(
      "call",
      "Change Taji's own state through a `POST` route whose effect is `write` (`describe` names each route's tool). " +
        "`route` is the path with its ids filled in (`verb/desk/<id>/watches/add`), `body` its JSON. " +
        "A 202 answer has already waited for its outcome: the kernel's answer (`node`, an order's `intent_id`) with " +
        "`outcome`, the node read once it settled (an order verb's, the order's own row), and `frames`; `read` after it, " +
        "never `wait`. An order the venue refuses is an error in the venue's words; one it has not answered yet reads " +
        "`sent; no answer from <account> yet`. " +
        "A refusal is the kernel's `{error, reason}`.",
      { destructiveHint: false, readOnlyHint: false },
      act,
    ),
    writer(
      "commit",
      "As `call`, for a route with effect `asks`, exactly: `/fetch` (buys data) and `data/dump`; deleting " +
        "a desk; removing, closing or changing the kind of a pane; removing a layout, series, watch, watchlist row or " +
        "list, symbol note or sound; clearing a watchlist, its flags or a watch log; `report/send`; `ui/quit`; linking " +
        "or unlinking a venue or data source; `link/data/{reopen,sign_out}`; unlinking a channel or voice; " +
        "`remote/{stop,unlink,forget,sign_out}`; a routing or data preference; locking the vault or its lock hours; " +
        "renaming or approving an account; cancelling or re-detecting a venue sign-in; finding, connecting or " +
        "disconnecting an agent; arming or resuming a strategy; every plugin's verb. `call` removes a chart drawing " +
        "or indicator; removing a drawing disarms its alert. A held act answers `{approval, expires_at, window, " +
        "summary}`: the user approves in Taji's window; `wait` on `approvals`, then `read` `read/approvals/<id>`.",
      { destructiveHint: true, readOnlyHint: false },
      act,
    ),
    writer(
      "stage",
      "As `call`, for a `trading` route no venue hears (effect `stage`): stage, edit or clear the draft, draft a " +
        "plan, route or preview an order. Never held; `order` sends what it staged.",
      { destructiveHint: false, readOnlyHint: false },
      act,
    ),
    writer(
      "order",
      "As `call`, for a `trading` route a venue hears (effect `order`): place, reprice, cancel, plans, positions, " +
        "breaks. `describe {route}` first: `schema` is the body, its `$ref`s one `describe {schema}` call each, `refusals` its codes. While the " +
        "account's `approvals` on `read/link`'s `accounts` row is true (the default on a live account), an order " +
        "that can send answers `{approval, expires_at, window, summary}` and waits for the user; `wait` on " +
        "`approvals`, then `read` `read/approvals/<id>` for its `state` and `result`. So does a cancel, `cancel_all` or " +
        "`plans/disarm` that withdraws an exit over held shares, its `summary` naming " +
        "each and the shares left bare; any other cancel is sent (cancelling a leg on an armed plan may re-seat " +
        "remaining legs as new venue orders). Any act on an order Taji did not place always waits. " +
        "A place's 202 has already waited: its `intent_id` is the `<id>` " +
        "of `orders/<id>/reprice` and `cancel`; `read` the orders after it, never `wait`.",
      { destructiveHint: true, readOnlyHint: false, openWorldHint: true },
      act,
    ),
    waiting(wait),
  ];
}
