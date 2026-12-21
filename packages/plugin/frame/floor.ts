// The floor the host's channel server holds a framed half to, deny by default. Verbs (`floor`): its own
// pane's chart's symbol, its own `plugin.<id>.*` settings, its manifest's own verbs, and under `[ui] trades` an account's
// four draft verbs (`draftVerb`), which the host passes only while the frame has focus and the kernel holds to the pane's
// rule: a place always waits for the person's approval. No other order verb passes. Reads (`floorRead`): any root but
// `DENIED_ROOTS`, and the trading reads under `[ui] trades`. Either passes only as a path the
// browser's URL parser keeps as written under `/verb/` or `/read/`. The change feed (`floorLive`): a path a frame may
// not read crosses as the frame's own reads it makes stale, so it hears no word its floor or its own reads do not hold.
import { covers } from "../state/paths";
import { offRead, Refused } from "../state/wire";
import type { Grant } from "./host";

/** Where a frame stands; the floor holds a written plugin as any other, so `framed` (`@taji/plugin/test`) takes a grant without `written`. */
export type At = { plugin: string; chart: string | null; grant: Omit<Grant, "written"> };

// WHATWG URL's single- and double-dot segments, `%2e` either case.
const DOT_RE = /^(\.|%2e){1,2}$/i;
/** Roots no manifest verb binds under, whatever the manifest says. */
const HOST_ROOTS = ["trading", "link", "agent", "ui", "plugins"];

/** Whether `route` holds a `\`, `#`, a space or control character, an empty or a dot segment: each the parser drops or turns. */
const stray = (route: string) => /[\\#\x00-\x20\x7f]/.test(route) || route.split("/").some((segment) => segment === "" || DOT_RE.test(segment));

/** Whether `path` binds `route`: as many segments, each equal, or a `{word}` binding one. */
const binds = (path: string[], route: string[]) => path.length === route.length && route.every((segment, i) => /^\{.+\}$/.test(segment) || segment === path[i]);

/** Whether `segments` begin with `claim`'s. */
const under = (segments: string[], claim: string) => claim.split("/").every((segment, i) => segments[i] === segment);

/** Whether `path` is `trading/<acct>/draft/{stage,edit,clear,place}`, the verbs a pane with `[ui] trades` may call. */
export const draftVerb = (path: string): boolean => /^trading\/[^/?]+\/draft\/(stage|edit|clear|place)$/.test(path) && !stray(path);

export function floor(path: string, body: unknown, at: At): Refused | null {
  if (at.chart !== null && path === `${at.chart}/set_symbol`) return null;
  if (at.grant.trades && draftVerb(path)) return null;
  if (
    path === "ui/settings/set" &&
    typeof body === "object" &&
    body !== null &&
    typeof (body as { key?: unknown }).key === "string" &&
    (body as { key: string }).key.startsWith(`plugin.${at.plugin}.`)
  ) {
    return null;
  }
  if (path === "ui/settings/set") {
    return new Refused(path, 403, { error: "scope", reason: `A framed pane may keep only settings named plugin.${at.plugin}.<name>, as keep("plugin.${at.plugin}.<name>", value)` });
  }
  const segments = path.split("/");
  const own = !path.includes("?") &&!stray(path) && !HOST_ROOTS.includes(segments[0]!) && at.grant.verbs.some((route) => binds(segments, route.split("/")));
  return own ? null : new Refused(path, 403, { error: "scope", reason: `A framed pane may not call ${path}` });
}

/** The `taji.*` settings the kit reads inside a frame: the ticket's track (`trackTerms`). */
const FRAME_SETTINGS = ["taji.ticket.track"];

/** The settings map as a frame is answered its `ui/settings` read: its own `plugin.<id>.*` keys and `FRAME_SETTINGS`,
 *  never another plugin's or the window's. */
export function settingsFor(map: unknown, plugin: string): Record<string, unknown> {
  const own = `plugin.${plugin}.`;
  const entries = typeof map === "object" && map !== null ? Object.entries(map) : [];
  return Object.fromEntries(entries.filter(([key]) => key.startsWith(own) || FRAME_SETTINGS.includes(key)));
}

/** Roots a frame may not read: orders and accounts, keys and links, the agent and its chats, plugin admin, the person's
 *  desks, devices, the run's logs, and `recorder` (it lists the person's watchlists). Every other root is what Taji
 *  computes from market data, which the agent reads on the wire already. */
export const DENIED_ROOTS: readonly string[] = [
  "agent", "approvals", "strategies", "busy", "channels", "desk", "desks", "events", "flows", "link", "plugins", "recorder",
  "remote", "reports", "trading", "ui", "voice",
];

/** Under `[ui] trades`, the reads `trading/<acct>/<read>` a frame may make, for any account; `trading/book/{trades,orders,fills}` among them. */
export const TRADING_READS: readonly string[] = ["draft", "ticket", "account", "capability", "orders", "fills", "trades", "groups", "analytics", "awaiting"];

/** A frame's read path, refused `scope` unless `wire.ts`'s `read` fetches it as written (`/read/<path>`, its query free
 *  of `#`) and its root is not denied, or it is `ui`, its chart or under it, or under one of its claims directly or after
 *  `desk/<word>/`. A `trading/` read passes only under `[ui] trades`, as `trading/book` or a `TRADING_READS` one segment
 *  below an account, whatever it claims. `ui/settings` is the host's to answer, by `settingsFor`. */
export function floorRead(path: string, at: At): Refused | null {
  const cut = path.indexOf("?");
  const [route, query] = cut < 0 ? [path, ""] : [path.slice(0, cut), path.slice(cut)];
  const segments = route.split("/");
  const tail = segments[0] === "desk" ? segments.slice(2) : segments;
  const admitted =
    !offRead(path) &&
    !stray(route) &&
    !query.includes("#") &&
    (segments[0] === "trading"
      ? at.grant.trades === true && (segments.length === 2 ? segments[1] === "book" : segments.length === 3 && TRADING_READS.includes(segments[2]!))
      : !DENIED_ROOTS.includes(segments[0]!) ||
        route === "ui" ||
        (at.chart !== null && (route === at.chart || route.startsWith(`${at.chart}/`))) ||
        at.grant.claims.some((claim) => under(segments, claim) || under(tail, claim)));
  return admitted ? null : new Refused(path, 403, { error: "scope", reason: `A framed pane may not read ${path}` });
}

/** One `/ws/live` header as a frame hears it, or null when it does not cross. `held`: the read routes the frame has made. */
export function floorLive(header: Record<string, unknown>, held: ReadonlySet<string>, at: At): Record<string, unknown> | null {
  const named = (path: string, node?: string) => floorRead(node ?? path, at) === null;
  const own = (path: string) => [...held].filter((route) => covers(path, route));
  const { type, seq } = header;
  if (type === "hello") {
    const out: Record<string, unknown> = { type, seq, client: header.client };
    if ("resync" in header) out.resync = header.resync;
    if (Array.isArray(header.paths)) out.paths = [...new Set(header.paths.flatMap((path) => (typeof path !== "string" ? [] : named(path) ? [path] : own(path))))];
    return out;
  }
  if (type === "changed" && Array.isArray(header.paths)) {
    const renamed = new Set<string>();
    const paths = (header.paths as { path: string; node?: string; value?: unknown }[]).flatMap((entry) => {
      if (named(entry.path, entry.node)) return [{ path: entry.path, ...("node" in entry && { node: entry.node }), ...("value" in entry && { value: entry.value }) }];
      const fresh = own(entry.path).filter((route) => !renamed.has(route));
      for (const route of fresh) renamed.add(route);
      return fresh.map((route) => ({ path: route }));
    });
    return { type, seq, paths };
  }
  if ((type === "changed" || type === "failed") && typeof header.path === "string") {
    if (!named(header.path)) return { type: "changed", seq, paths: own(header.path).map((route) => ({ path: route })) };
    return "err" in header ? { type, seq, path: header.path, err: header.err } : { type, seq, path: header.path };
  }
  if (type === "lagged") return { type, seq };
  if (type === "rate_limits") return null;
  return { type: "changed", seq, paths: [] };
}
