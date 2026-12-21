// The legend's rate-limit chip: the provider answering the chart now and the usage of its tightest rate limit this
// series spends (`draws` joined to `link/rate_limits`), a pin glyph while the pane is pinned. Pressed, its card: who
// served the chart (its `segments` and `gaps` as a strip), each login it spends with every one of that login's scopes
// (trading included), and the pane's source switch, Auto or one of the hub's candidates. The kernel counts; this draws.
import { Popover } from "@base-ui/react/popover";
import { ArrowLeftRight, Briefcase, ChartCandlestick, ChartPie, ClipboardList, Clock, FileText, Landmark, Layers, ListTree, Lock, Newspaper, Pin, Tag, Wallet, type LucideIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { sentence } from "@taji/kit/book/rows";
import { named } from "@taji/kit/link/forms";
import { useNode, type Candidate, type Draw, type Limit, type LimitsNode, type Login, type Segment } from "@taji/plugin";
import { LIMITS, send } from "@taji/plugin/window";
import Float from "@taji/kit/ui/Float";
import { PopoverTrigger } from "@taji/kit/ui/Pop";
import { Dropdown } from "@taji/kit/ui/Select";
import { setProvider } from "./acts";

const SCOPES: Record<string, string> = { history_10m: "History, 10 min" };
const BASIS: Record<Limit["basis"], string> = {
  venue: "venue's count",
  published: "published",
  learned: "learned",
  unbounded: "no known limit",
  failed_only: "counts refusals",
};
const AUTO = "auto";

/** Used over quota, 0 to 1, a held scope full; null with no quota. */
export function usage(limit: Limit): number | null {
  if (limit.held_until_utc !== null) return 1;
  return limit.quota === null ? null : limit.quota === 0 ? 1 : Math.min(1, limit.used / limit.quota);
}

/** A share as the meter's words: `12%`, `100%` only when full. */
export const percent = (share: number) => `${Math.floor(share * 100 + 1e-9)}%`;

/** Seconds as a countdown: `0:42`, `12:05`, `1:02:05`. */
export function countdown(seconds: number): string {
  const s = Math.max(0, Math.ceil(seconds));
  const [h, m, r] = [Math.floor(s / 3600), Math.floor((s % 3600) / 60), s % 60];
  const two = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${two(m)}:${two(r)}` : `${m}:${two(r)}`;
}

/** When a full scope admits again: past both its venue hold and its window's clearing, as either refuses alone; null for neither. */
export function resetAt(limit: Limit): number | null {
  const times = [limit.held_until_utc, limit.clears_utc].filter((t): t is number => t !== null);
  return times.length === 0 ? null : Math.max(...times);
}

/** A scope with no quota by what it has spent: `42 req/min` for a rate, `3 open` for a cap, `12 symbols` for a stream. */
export function spent(limit: Limit): string {
  if (limit.kind === "symbols") return `${limit.used} ${limit.used === 1 ? "symbol" : "symbols"}`;
  if (limit.kind === "cap" || !limit.window_s) return `${limit.used} open`;
  return `${Math.round((limit.used * 60) / limit.window_s)} req/min`;
}

/** A window in short words: `per sec`, `per min`, `per h`, `per 5 min`. */
const windowWords = (s: number) => (s % 3600 === 0 ? (s === 3600 ? "per h" : `per ${s / 3600} h`) : s % 60 === 0 ? (s === 60 ? "per min" : `per ${s / 60} min`) : s === 1 ? "per sec" : `per ${s} s`);

/** A scope's count with its unit: `4 / 10 per sec`, `1 / 20 open` for a cap, `12 / 30 symbols` for a stream; with no
 *  quota what it has spent. */
export function countWords(limit: Limit): string {
  if (limit.quota === null) return spent(limit);
  const unit = limit.kind === "cap" ? "open" : limit.kind === "symbols" ? "symbols" : limit.window_s ? windowWords(limit.window_s) : null;
  return `${limit.used} / ${limit.quota}${unit ? ` ${unit}` : ""}`;
}

/** The basis as a pill's words, null for `published`: the quota is the vendor's own. */
export const basisWords = (limit: Limit): string | null => (limit.basis === "published" ? null : BASIS[limit.basis]);

/** When a rate scope's window clears, worth counting down: a minute's window or longer with something spent; a cap frees
 *  no time, a second's window inside a second. */
export function clears(limit: Limit): number | null {
  return limit.kind === "rate" && (limit.window_s ?? 0) >= 60 && limit.used > 0 ? limit.clears_utc : null;
}

/** Each login `draws` names, in its order, with its node's row; one the node lacks is skipped. */
export function drawnLogins(draws: Draw[], node: LimitsNode | undefined): Login[] {
  const seen = new Set<string>();
  return draws.flatMap(({ provider, login }) => {
    const key = `${provider}/${login}`;
    if (seen.has(key)) return [];
    seen.add(key);
    return node?.logins.filter((one) => one.provider === provider && one.login === login) ?? [];
  });
}

/** The tightest scope of `provider` this series spends: the fullest with a quota, else the first without. */
export function tightest(provider: string, draws: Draw[], node: LimitsNode | undefined): Limit | null {
  const limits = draws.flatMap((draw) => (draw.provider !== provider ? [] : (node?.logins.find((one) => one.provider === provider && one.login === draw.login)?.limits.filter((one) => one.name === draw.limit) ?? [])));
  return limits.reduce<Limit | null>((best, one) => (best === null || (usage(one) ?? -1) > (usage(best) ?? -1) ? one : best), null);
}

/** The scope the chip shows, the tightest of the provider answering the chart; null, the chip shows the provider alone. */
export const chipLimit = (source: string | null, draws: Draw[], node: LimitsNode | undefined): Limit | null => (source ? tightest(source, draws, node) : null);

/** The chip's words at `now`: `12%`, `100% · 0:42`, `42 req/min`. */
export function chipWords(limit: Limit, now: number): { share: number | null; words: string; basis: string | null } {
  const share = usage(limit);
  if (share === null) return { share, words: spent(limit), basis: BASIS[limit.basis] };
  const at = share >= 1 ? resetAt(limit) : null;
  return { share, words: at === null ? percent(share) : `${percent(share)} · ${countdown(at - now)}`, basis: null };
}

/** The fill's hue by share: neutral under 70%, amber short of full, red full. */
const level = (share: number) => (share >= 1 ? "full" : share >= 0.7 ? "warn" : undefined);

function Meter({ share }: { share: number }) {
  return (
    <span className="rl-meter" data-full={share >= 1 || undefined} data-level={level(share)} aria-hidden>
      <i style={{ translate: `${(share - 1) * 100}%` }} />
    </span>
  );
}

/** A small cap as its slots, one pip each, the open ones filled. */
function Slots({ used, quota }: { used: number; quota: number }) {
  return (
    <span className="rl-slots" data-level={level(used / quota)} aria-hidden>
      {Array.from({ length: quota }, (_, i) => (
        <i key={i} data-on={i < used || undefined} />
      ))}
    </span>
  );
}

/** Epoch seconds, a second at a time while `ticking`. */
function useNow(ticking: boolean): number {
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now() / 1000);
    const timer = setInterval(() => setNow(Date.now() / 1000), 1000);
    return () => clearInterval(timer);
  }, [ticking]);
  return now;
}

/** A compact stamp in `zone`: `Oct 6 11:15`, the year only when it is not `now`'s. */
function stampIn(zone: string, now: number): (t: number) => string {
  const year = new Intl.DateTimeFormat("en-US", { timeZone: zone, year: "numeric" });
  const [day, dated, time] = [
    new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", day: "numeric" }),
    new Intl.DateTimeFormat("en-US", { timeZone: zone, month: "short", day: "numeric", year: "numeric" }),
    new Intl.DateTimeFormat("en-US", { timeZone: zone, hour: "numeric", minute: "2-digit", hourCycle: "h23" }),
  ];
  const current = year.format(now * 1000);
  return (t) => `${(year.format(t * 1000) === current ? day : dated).format(t * 1000)} ${time.format(t * 1000)}`;
}

/** A stretch of the strip: a segment's bars less the gaps inside it (`n` its provider's place in `providers`), or a gap
 *  (`provider` null). */
export type Block = { provider: string | null; from: number; to: number; n: number };

/** Each provider that served `segments`, once, in the order it first did. */
export const providers = (segments: Segment[]): string[] => [...new Set(segments.map((one) => one.provider))];

/** The chart's stretches in time order, the gaps cut out of the segments and clipped to their span. */
export function blocks(segments: Segment[], gaps: [number, number][]): Block[] {
  const [start, end] = [segments[0]?.from_utc ?? 0, segments.at(-1)?.to_utc ?? 0];
  const holes = gaps.map(([from, to]): [number, number] => [Math.max(from, start), Math.min(to, end)]).filter(([from, to]) => to > from);
  const who = providers(segments);
  const bars = segments.flatMap((one) => {
    let pieces: [number, number][] = [[one.from_utc, one.to_utc]];
    for (const [a, b] of holes) pieces = pieces.flatMap(([from, to]): [number, number][] => (b <= from || a >= to ? [[from, to]] : [...(a > from ? [[from, a] as [number, number]] : []), ...(b < to ? [[b, to] as [number, number]] : [])]));
    return pieces.map(([from, to]) => ({ provider: one.provider, from, to, n: who.indexOf(one.provider) }));
  });
  return [...bars, ...holes.map(([from, to]) => ({ provider: null, from, to, n: -1 }))].sort((a, b) => a.from - b.from);
}

/** The strip's segments: the kernel's, else (a D/W/M series, or intraday before its first close) `source` from the
 *  first gap to `now`, so its gaps still draw; none with neither. */
export function shownSegments(source: string, segments: Segment[], gaps: [number, number][], now: number): Segment[] {
  if (segments.length > 0 || gaps.length === 0) return segments;
  return [{ provider: source, from_utc: Math.min(...gaps.map(([from]) => from)), to_utc: Math.max(now, ...gaps.map(([, to]) => to)) }];
}

/** Series hues the strip cycles through by provider. */
const HUES = 5;

/** Who served the chart: one bar from its first bar to now, a block per segment by its time share, gaps hatched; under
 *  it each provider's dot once, in the order it first served, the last segment's pulsing with its feed's word while it
 *  answers now. */
function Provenance({ source, liveness, segments, gaps, zone, now }: { source: string; liveness: string | null; segments: Segment[]; gaps: [number, number][]; zone: string; now: number }) {
  const stamp = stampIn(zone, now);
  const feed = liveness === "live" ? "Live" : liveness === "delayed" ? "Delayed" : null;
  const spans = shownSegments(source, segments, gaps, now);
  const runs = spans.length > 0 ? providers(spans) : [source];
  const last = spans.at(-1)?.provider ?? source;
  const strip = spans.length > 0 ? blocks(spans, gaps) : [{ provider: source, from: 0, to: 1, n: 0 }];
  const end = strip.at(-1)!.to;
  const tip = (one: Block) => (spans.length === 0 ? undefined : `${one.provider === null ? "No bars · " : ""}${stamp(one.from)} – ${one.to === end && feed && one.provider !== null ? "now" : stamp(one.to)}`);
  return (
    <div data-eid="pane.legend.limits.provenance">
      <div className="rl-strip">
        {strip.map((one, i) => (
          <i key={i} data-gap={one.provider === null || undefined} data-n={one.n < 0 ? undefined : one.n % HUES} data-tip={tip(one)} data-tip-side="top" style={{ flexGrow: one.to - one.from, animationDelay: `${i * 40}ms` }} />
        ))}
      </div>
      <div className="rl-who">
        {runs.map((provider, n) => {
          const live = provider === last && provider === source && feed;
          return (
            <span key={n} className="rl-src" data-n={n % HUES} data-live={live ? liveness : undefined}>
              <i className="rl-dot" />
              {named(provider)}
              {live && <span className="rl-feed">{feed}</span>}
            </span>
          );
        })}
      </div>
    </div>
  );
}

/** A rate scope's clearing as a ring draining toward it and its countdown; a venue's hold a lock and its own, first. */
function Clear({ limit, now }: { limit: Limit; now: number }) {
  if (limit.held_until_utc !== null)
    return (
      <span className="rl-clr" data-held data-tip="Held by the venue">
        <Lock size={11} strokeWidth={2} aria-hidden />
        <span className="num">{countdown(limit.held_until_utc - now)}</span>
      </span>
    );
  const at = clears(limit);
  if (at === null) return null;
  const left = Math.min(1, Math.max(0, (at - now) / limit.window_s!));
  return (
    <span className="rl-clr" data-tip="Until the window clears">
      <svg className="rl-ring" viewBox="0 0 16 16" aria-hidden>
        <circle cx="8" cy="8" r="6" />
        <circle cx="8" cy="8" r="6" pathLength={1} strokeDasharray={1} strokeDashoffset={1 - left} />
      </svg>
      <span className="num">{countdown(at - now)}</span>
    </span>
  );
}

const SERVES: Record<string, LucideIcon> = {
  bars: ChartCandlestick,
  quotes: Tag,
  depth: Layers,
  chains: ListTree,
  trades: ArrowLeftRight,
  news: Newspaper,
  orders: ClipboardList,
  account: Wallet,
  clock: Clock,
  economic: Landmark,
  filings: FileText,
  fundamentals: ChartPie,
  holdings: Briefcase,
};

/** One scope: its name, what it serves as icons, its `basis` and debt pills, the clear and the count; under them its
 *  meter (a small cap's slots) and share. */
function Scope({ limit, basis, now }: { limit: Limit; basis: string | null; now: number }) {
  const share = usage(limit);
  const slots = limit.kind === "cap" && limit.quota !== null && limit.quota > 0 && limit.quota <= 10;
  return (
    <div className="rl-row" data-eid="pane.legend.limits.scope" data-name={limit.name} data-level={share === null ? undefined : level(share)}>
      <span className="rl-top">
        <span className="rl-nm">{SCOPES[limit.name] ?? sentence(limit.name)}</span>
        <span className="rl-serves">
          {limit.draws.map((word) => {
            const Icon = SERVES[word];
            return Icon ? (
              <span key={word} role="img" aria-label={sentence(word)} data-tip={sentence(word)}>
                <Icon size={13} strokeWidth={1.75} aria-hidden />
              </span>
            ) : (
              <span key={word} className="rl-pill">
                {sentence(word)}
              </span>
            );
          })}
        </span>
        {basis && <span className="rl-pill">{basis}</span>}
        {limit.debt > 0 && (
          <span className="rl-pill" data-debt data-tip={`${limit.debt} over quota`}>
            +{limit.debt}
          </span>
        )}
      </span>
      <span className="rl-end">
        <Clear limit={limit} now={now} />
        <span className="rl-n num">{countWords(limit)}</span>
      </span>
      {share !== null && (
        <>
          {slots ? <Slots used={limit.used} quota={limit.quota!} /> : <Meter share={share} />}
          <span className="rl-pct num">{percent(share)}</span>
        </>
      )}
    </div>
  );
}

/** The pane's source: Auto clears the pin; a candidate that cannot serve is disabled with the hub's reason. */
function Switch({ chart, pin, providers }: { chart: string; pin: string | null; providers: Candidate[] }) {
  const options = [
    { value: AUTO, label: <span className="rl-opt">Auto</span> },
    ...providers.map((one) => ({
      value: one.provider,
      disabled: !one.serves,
      tip: one.serves ? undefined : sentence(one.reason ?? "not_served"),
      label: (
        <span className="rl-opt">
          {named(one.provider)}
          {!one.serves && <span className="rl-why">{sentence(one.reason ?? "not_served")}</span>}
        </span>
      ),
    })),
  ];
  return (
    <Dropdown
      value={pin ?? AUTO}
      options={options}
      eid="pane.legend.limits.source"
      listEid="pane.legend.limits.sources"
      label="Source"
      className="rl-pick"
      face={pin ? named(pin) : "Auto"}
      onValueChange={(value) => void send(setProvider(chart, value === AUTO ? null : value))}
    />
  );
}

type LimitsProps = {
  chart: string;
  /** The status's `provider`: who answers the chart now. */
  source: string | null;
  liveness: string | null;
  segments: Segment[];
  gaps: [number, number][];
  draws: Draw[];
  providers: Candidate[];
  pin: string | null;
  /** The display zone, for the strip's stamps. */
  zone: string;
};

export default function Limits({ chart, source, liveness, segments, gaps, draws, providers, pin, zone }: LimitsProps) {
  const node = useNode<LimitsNode>(draws.length > 0 ? LIMITS : null).data;
  const logins = drawnLogins(draws, node);
  const ticking = logins.some((login) => login.limits.some((one) => one.held_until_utc !== null || one.clears_utc !== null));
  const now = useNow(ticking);
  const limit = chipLimit(source, draws, node);
  if (!source) return null;
  const chip = limit ? chipWords(limit, now) : null;
  const name = named(source);
  // A source with no rate limit keeps its chip: the card holds the Source switch that unpins the chart.
  const title = chip ? `Rate limit · ${name}${pin ? ", pinned" : ""} · ${chip.words}${chip.basis ? ` · ${chip.basis}` : ""}` : `Source · ${name}${pin ? ", pinned" : ""}`;
  // The name starts with the words the chip shows, in their order.
  const label = `${[name, chip?.words, chip?.basis].filter(Boolean).join(" ")}, ${chip ? "rate limit" : "source"}${pin ? ", pinned" : ""}`;
  return (
    <span className="lg-limits" data-eid="pane.legend.limits">
      <Popover.Root>
        <PopoverTrigger className="rl-chip" data-eid="pane.legend.limits.chip" data-full={(chip?.share ?? 0) >= 1 || undefined} aria-label={label} data-tip={title} data-tip-side="bottom">
          {pin && <Pin className="rl-pin" size={12} strokeWidth={2} aria-hidden />}
          <span className="rl-name">{name}</span>
          {chip && chip.share !== null && <Meter share={chip.share} />}
          {chip && (
            <>
              {" "}
              <span className="rl-words num">{chip.words}</span>
            </>
          )}
          {chip?.basis && (
            <>
              {" "}
              <span>{chip.basis}</span>
            </>
          )}
        </PopoverTrigger>
        <Popover.Portal>
          <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={7}>
            <Popover.Popup className="rl-card" render={(props) => <Float {...props} />} data-eid="pane.legend.limits.card">
              <section className="rl-sec">
                <div className="rl-head">This chart</div>
                <Provenance source={source} liveness={liveness} segments={segments} gaps={gaps} zone={zone} now={now} />
              </section>
              {logins.map((login) => {
                // A basis every scope shares is said once, on the head.
                const shared = login.limits.every((one) => one.basis === login.limits[0]!.basis);
                return (
                  <section className="rl-sec" key={`${login.provider}/${login.login}`} data-eid="pane.legend.limits.login">
                    <div className="rl-head">
                      {named(login.provider)}
                      {login.login !== "process" && <span className="rl-login">{login.login}</span>}
                      {shared && login.limits[0] && basisWords(login.limits[0]) && <span className="rl-pill">{basisWords(login.limits[0])}</span>}
                    </div>
                    {login.limits.map((one) => (
                      <Scope key={one.name} limit={one} basis={shared ? null : basisWords(one)} now={now} />
                    ))}
                  </section>
                );
              })}
              <section className="rl-sec rl-switch">
                <div className="rl-head">Source</div>
                <Switch chart={chart} pin={pin} providers={providers} />
              </section>
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    </span>
  );
}
