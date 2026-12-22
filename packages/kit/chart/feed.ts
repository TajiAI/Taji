// A feed's refusal in the user's words: the hub's reason, `"<provider>: <why>; …"`, each provider by its name; where no
// linked source serves the symbol (`not_served`), the providers that passed and where to link one instead.
import { named } from "../link/forms";

/** A reason's parts. A why may itself hold `; ` (`serves adjustment raw, split; pass one as …`): a part starts only
 *  where a provider's word and a colon follow. */
export function reasonParts(reason: string): { provider: string | null; why: string }[] {
  return reason
    .split(/; (?=[a-z][a-z0-9-]*: )/)
    .map((part) => {
      const [, provider, why] = /^([a-z][a-z0-9-]*): (.*)$/s.exec(part) ?? [];
      return provider && why !== undefined ? { provider, why } : { provider: null, why: part };
    });
}

/** `A`, `A and B`, `A, B and C`. */
const listed = (names: string[]) => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`);

export const CONNECT = "Link a data source in Connections.";

/** The intervals a why says its provider serves (`serves 1m and 5m and 1h`), it having no other fault with the ask; else null. */
const intervals = (why: string) => /^serves (\d*[A-Za-z]+(?: and \d*[A-Za-z]+)*)$/.exec(why)?.[1]!.split(" and ") ?? null;

/** The refusal's lines, each provider by its name; for `not_served` the providers it names serving no `what` (bars'
 *  `prices`, a quote stream's `live prices`) for `symbol`, then where to link one; where one serves the symbol at
 *  other intervals, that the asked one is not served, and which are. */
export function feedLines(reason: string, code: string | null | undefined, symbol: string, what = "prices"): string[] {
  const parts = reasonParts(reason);
  if (code === "not_served") {
    const others = parts.flatMap(({ provider, why }) => {
      const has = provider && intervals(why);
      return has ? [`${named(provider)} serves ${listed(has)}.`] : [];
    });
    if (others.length) return [`No linked source serves this interval for ${symbol}.`, ...others];
    const names = [...new Set(parts.flatMap((part) => (part.provider ? [named(part.provider)] : [])))];
    const head = names.length === 0 ? `No linked source serves ${what} for ${symbol}.` : `${listed(names)} ${names.length === 1 ? "serves" : "serve"} no ${what} for ${symbol}.`;
    return [head, CONNECT];
  }
  return [parts.map((part) => (part.provider ? `${named(part.provider)}: ${part.why}` : part.why)).join("; ")];
}
