// Every login's rate limits: `GET /read/link/rate_limits`, then `/ws/live`'s `rate_limits` frames, each carrying the
// logins whose rows changed since the last (`store.ts` lands them on the read).
import type { components } from "@taji/wire";

/** One scope of a login: a sliding window of requests (`rate`), a count of open streams (`cap`), or the distinct
 *  symbols one multiplexed stream carries (`symbols`). */
export type Limit = components["schemas"]["RateLimit"];
/** A provider login and the rate limits it spends. */
export type Login = components["schemas"]["LoginRateLimits"];
/** The logins and their limits, as `link/rate_limits` serves them. */
export type LimitsNode = components["schemas"]["RateLimits"];

export const LIMITS = "link/rate_limits";

/** `held` with each of `logins` in place of its provider's and login's row, a new one appended. */
export function withLogins(held: LimitsNode, logins: Login[]): LimitsNode {
  const key = (one: Login) => `${one.provider}/${one.login}`;
  const fresh = new Map(logins.map((one) => [key(one), one]));
  const kept = held.logins.map((one) => fresh.get(key(one)) ?? one);
  const known = new Set(held.logins.map(key));
  return { logins: [...kept, ...logins.filter((one) => !known.has(key(one)))] };
}
