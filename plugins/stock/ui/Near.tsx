// The counted days most like today, as the kernel ranked them, and today's line drawn against theirs. Each line is a
// session's closes less the kernel's anchor (`levelWord`), minute 0 its first bar.
import { useDisplayTz } from "@taji/plugin";
import { wordsOf } from "@taji/plugin/layer";
import type { Near, Spec } from "@taji/kit/state/study";
import { clockIn } from "@taji/kit/state/time";
import { signed } from "./Distribution";
import { axisTicks } from "@taji/plugin/kit";

/** What a near line is the distance to, as `run.rs` `line()` anchors it: a touch's figure, a trigger's level column in the kernel's words, else the open. */
export function levelWord(spec: Spec): string {
  const hit = spec.hit;
  if (typeof hit === "object" && hit !== null && "touches" in hit) {
    const { level } = hit.touches;
    if (typeof level === "number") return level.toLocaleString("en-US");
    if ("trigger" in spec.events) return wordsOf(level.column);
  }
  return "the session's open";
}

/** A line's `[minute, distance]` points, or none under two: one point draws no line. */
const drawable = (line: number[][]) => (line.length < 2 ? [] : line);

/** `[lo, hi]` over `values` and 0, padded by one where flat. */
function domain(values: number[]): [number, number] {
  const lo = Math.min(0, ...values);
  const hi = Math.max(0, ...values);
  return lo === hi ? [lo - 1, hi + 1] : [lo, hi];
}

/** An SVG path through `line` on scales `x` and `y`. */
const path = (line: number[][], x: (v: number) => number, y: (v: number) => number) => line.map(([m, v], i) => `${i === 0 ? "M" : "L"}${x(m!).toFixed(1)},${y(v!).toFixed(1)}`).join("");

const SW = 96;
const SH = 22;

/** Each day: its date, how many features matched, its session as a sparkline on one shared scale, its move. */
export function Similar({ near }: { near: Near }) {
  const zone = useDisplayTz();
  if (near.days.length === 0)
    return (
      <div className="near" data-eid="stock.card.near">
        <p className="stock-empty">No counted day to set beside today.</p>
      </div>
    );
  const date = new Intl.DateTimeFormat("en-GB", { timeZone: zone, day: "2-digit", month: "short" });
  const lines = near.days.map((day) => drawable(day.line));
  const [lo, hi] = domain(lines.flatMap((line) => line.map((point) => point[1]!)));
  const end = Math.max(1, ...lines.flatMap((line) => line.map((point) => point[0]!)));
  const x = (m: number) => 1 + (m / end) * (SW - 2);
  const y = (v: number) => 1 + ((hi - v) / (hi - lo)) * (SH - 2);
  const hits = near.days.filter((day) => day.hit).length;
  return (
    <div className="near" data-eid="stock.card.near">
      <p className="near-on">{`matched on: ${near.on.join(" · ")}`}</p>
      <ul className="near-days">
        {near.days.map((day, i) => (
          <li key={day.at} className={day.hit ? "near-hit" : "near-miss"}>
            <span>{date.format(day.open_utc * 1000)}</span>
            <span>{`${day.matched} of ${near.on.length}`}</span>
            <svg className="near-spark" viewBox={`0 0 ${SW} ${SH}`} preserveAspectRatio="none" aria-hidden="true">
              <line className="near-zero" x1={0} x2={SW} y1={y(0)} y2={y(0)} />
              {lines[i]!.length > 0 && <path d={path(lines[i]!, x, y)} />}
            </svg>
            <span className="near-points">{signed(day.points)}</span>
          </li>
        ))}
      </ul>
      <p className="near-foot">{`${hits} of ${near.days.length} hit.`}</p>
    </div>
  );
}

const W = 480;
const H = 200;
const LEFT = 8;
const RIGHT = 8;
const TOP = 10;
const BOTTOM = 22;

/** Today's line so far over its nearest days', distance to `level` at 0, minutes as the display zone's clock. */
export function Like({ near, level }: { near: Near; level: string }) {
  const clock = clockIn(useDisplayTz());
  const { today, days } = near;
  const lines = days.map((day) => drawable(day.line));
  const now = drawable(today.line);
  if (days.length === 0 && now.length === 0)
    return (
      <div className="like" data-eid="stock.card.like">
        <p className="stock-empty">No counted day to set beside today.</p>
      </div>
    );
  const all = [...lines, now].flat();
  const max = Math.max(0, ...all.map((point) => point[0]!));
  const [lo, hi] = domain(all.map((point) => point[1]!));
  const x = (m: number) => LEFT + (m / (max || 1)) * (W - LEFT - RIGHT);
  const y = (v: number) => TOP + ((hi - v) / (hi - lo)) * (H - TOP - BOTTOM);
  const last = now.at(-1)?.[0];
  return (
    <figure className="stock-fig like" data-eid="stock.card.like">
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`Today against its ${days.length} nearest days, distance to ${level}`}>
        <g className="like-level">
          <line x1={LEFT} x2={W - RIGHT} y1={y(0)} y2={y(0)} />
          <text x={W - RIGHT} y={y(0) - 4} textAnchor="end">
            {level}
          </text>
        </g>
        {days.map((day, i) => lines[i]!.length > 0 && <path key={day.at} className={`like-line ${day.hit ? "like-hit" : "like-miss"}`} d={path(lines[i]!, x, y)} />)}
        {last !== undefined && (
          <>
            <path className="like-line like-today" d={path(now, x, y)} />
            <g className="like-now">
              <line x1={x(last)} x2={x(last)} y1={TOP} y2={H - BOTTOM} />
              <text x={x(last) + 4} y={TOP + 8}>
                now
              </text>
            </g>
          </>
        )}
        {axisTicks(0, max || 1, 4)
          .filter((tick) => tick <= max)
          .map((tick) => (
            // The span's own ends anchor inward, so neither clock time is cut at the edge.
            <text key={tick} className="like-tick" x={x(tick)} y={H - 6} textAnchor={tick === 0 ? "start" : tick === max ? "end" : "middle"}>
              {clock((today.open_utc + tick * 60) * 1000)}
            </text>
          ))}
      </svg>
      <p className="like-key">
        <span className="like-key-today">{last === undefined ? "today: no bar yet" : `today, to ${clock(today.through_utc * 1000)}`}</span>
        <span className="like-key-days">{`${days.length} nearest days`}</span>
        {days.some((day) => !day.hit) && <span className="like-key-miss">missed</span>}
      </p>
    </figure>
  );
}
