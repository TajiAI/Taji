import type { Session } from "electron";

/**
 * The page's persistent session (`<state dir>/electron`) rid of what another Chromium on that profile could have planted to
 * watch the nonce exchange: service workers, Cache Storage, the HTTP and code caches. localStorage and IndexedDB are the
 * page's own state and stay. Awaited before the first load.
 */
export function clean(s: Pick<Session, "clearStorageData" | "clearCache" | "clearCodeCaches">) {
  return Promise.all([s.clearStorageData({ storages: ["serviceworkers", "cachestorage"] }), s.clearCache(), s.clearCodeCaches({})]);
}
