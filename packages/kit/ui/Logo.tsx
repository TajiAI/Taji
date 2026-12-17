import { useState } from "react";
import { OCC } from "../chart/instrument";
import "./logo.css";

/**
 * The kernel's logo keys (`GET /app/logo/<category>/<symbol>`) for `symbol` of class `cls`, tried in order. The logo
 * service holds only stocks and ETFs: an ETF is classed equity, so equity tries both, `etfs` first where `get/details`
 * says the `kind` is one. Any other class has no key and draws its letter.
 */
export function logoKey(symbol: string, cls: string, kind?: string | null): string[] {
  const equity = (ticker: string) => (kind === "etf" ? [`etfs/${ticker}`, `stocks/${ticker}`] : [`stocks/${ticker}`, `etfs/${ticker}`]);
  switch (cls) {
    case "equity":
      return equity(symbol);
    case "option": {
      const occ = OCC.exec(symbol);
      return occ ? equity(occ[1]!) : [];
    }
    default:
      return [];
  }
}

/** The keys the kernel answered 404 this page load, so none is asked again on a mount: the logo service's own 404 carries its
 *  `Cache-Control`, but a failed fetch is `no-store`. */
const missed = new Set<string>();

/** Where the kernel serves logos: the page's origin, which a framed pane's opaque one is not (its policy's `img-src` names the page's). */
const APP = typeof self !== "undefined" && self.origin === "null" ? (location.ancestorOrigins?.[0] ?? "") : "";

/** One circle: the letter until a key's image loads, and for good once every key 404s. The letter is drawn (`::before`), not
 *  text: it pictures the symbol, and a text node would join the visible words a control's name must hold (WCAG 2.5.3). */
function Disc({ keys, letter }: { keys: string[]; letter: string }) {
  const [at, setAt] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const key = keys.slice(at).find((one) => !missed.has(one));
  const category = key?.startsWith("etfs/") ? "etfs" : "stocks";
  return (
    <i className="logo-disc" data-letter={loaded ? undefined : letter}>
      {key && (
        <img
          key={key}
          src={`${APP}/app/logo/${category}/${encodeURIComponent(key.slice(category.length + 1))}`}
          alt=""
          loading="lazy"
          decoding="async"
          data-loaded={loaded || undefined}
          onLoad={() => setLoaded(true)}
          onError={() => {
            missed.add(key);
            setAt(keys.indexOf(key) + 1);
          }}
        />
      )}
    </i>
  );
}

/** A round symbol logo, `size` px: 18 in a watchlist row, 36 in symbol search, 24 in Compare. */
export default function Logo({ symbol, cls, size, kind }: { symbol: string; cls: string; size: number; kind?: string | null }) {
  return (
    <span className="logo" style={{ width: size, height: size }} aria-hidden="true">
      <Disc keys={logoKey(symbol, cls, kind)} letter={symbol.replace(/^[$@]/, "").charAt(0)} />
    </span>
  );
}
