// One symbol's bars as candles, with named prices as lines across them.
import { useMemo } from "react";
import { intervalWord } from "@taji/kit/chart/interval";
import { STYLES } from "@taji/kit/chart/styles";
import { itemsIn } from "@taji/kit/state/item";
import { OffChip } from "@taji/kit/ui/DelayedChip";
import Tipped from "@taji/kit/ui/Tipped";
import { Stack } from "@taji/kit/ui/view/index";
import { Chart } from "../../chart/index";
import { decimalNumber, textOf, useDisplayTz } from "../../index";
import { onlyDays, priceText, printed, roundText } from "./figures";
import type { Tone } from "./Levels";
import { Axes, Drawn, Figures, Joined, NOTE, spanOf, timesOf, useSource, Waiting, whoseOf, whyOf, type Binding, type Source, type useFigure } from "./parts";
import "./levels.css";

/** A year of days: more are under a pixel each on a phone. */
const MOST_BARS = 260;
const PLOT = 240;

type Named = { label: string; tone?: Tone; value: Binding };
type Bar = { open: number; high: number; low: number; close: number };
/** What a bar's tip says of it. */
type Said = { Date: string; Open: string; High: string; Low: string; Close: string };

/** `bars` in a plot `w` by `h`, a wick and a body each, those of one pixel column one candle, up and down apart, and over each bar a clear box the pointer
 *  and the arrow keys find it by. */
function shapesOf(bars: Bar[], [lo, hi]: [number, number], { w, h }: { w: number; h: number }, tokens: { up: number; down: number }) {
  const slot = w / bars.length;
  const down = (price: number) => ((hi - price) / (hi - lo)) * h;
  // An odd width about a pixel's middle is sharp at both edges, as the wick is.
  const half = Math.min(15, 2 * Math.floor(slot / 3) + 1) / 2;
  const columns = Map.groupBy(bars.keys(), (i) => Math.floor((i + 0.5) * slot) + 0.5);
  const drawn = [...columns].map(([x, at]) => {
    const all = at.map((i) => bars[i]!);
    const bar = { open: all[0]!.open, close: all.at(-1)!.close, high: Math.max(...all.map((one) => one.high)), low: Math.min(...all.map((one) => one.low)) };
    const top = Math.round(down(Math.max(bar.open, bar.close)));
    // A bar that closed where it opened is a line.
    return { up: bar.close >= bar.open, x, top, foot: Math.max(top + 1, Math.round(down(Math.min(bar.open, bar.close)))), high: down(bar.high), low: down(bar.low) };
  });
  const sides = [
    { bars: drawn.filter((bar) => bar.up), rgba: tokens.up },
    { bars: drawn.filter((bar) => !bar.up), rgba: tokens.down },
  ];
  return {
    lines: sides.map(({ bars, rgba }) => ({ points: Float64Array.from(bars.flatMap(({ x, high, low }) => [x, high, x, low, NaN, NaN])), rgba, width: 1 })),
    bands: sides.map(({ bars, rgba }) => ({
      upper: Float64Array.from(bars.flatMap(({ x, top }) => [x - half, top, x + half, top, NaN, NaN])),
      lower: Float64Array.from(bars.flatMap(({ x, foot }) => [x - half, foot, x + half, foot, NaN, NaN])),
      rgba,
    })),
    rects: {
      x0: Float64Array.from(bars, (_, i) => i * slot),
      x1: Float64Array.from(bars, (_, i) => (i + 1) * slot),
      y0: new Float64Array(bars.length),
      y1: new Float64Array(bars.length).fill(h),
      rgba: new Uint32Array(bars.length),
      row: Uint32Array.from(bars, (_, i) => i),
    },
  };
}

/** The levels' names and prices, over the plot: a short pane cuts what is under it. */
function Key({ levels, item }: { levels: (Named & { figure: ReturnType<typeof useFigure> })[]; item: string }) {
  return (
    <Stack row gap="s" style={NOTE}>
      {levels.map(({ label, tone = "muted", figure }, i) => {
        const price = decimalNumber(figure.value);
        return (
          <span key={i} data-eid="view.candles.level" className={figure.held ? "vw-held" : undefined}>
            <i className="lvl-swatch" data-tone={tone} aria-hidden style={{ marginRight: "var(--sp-4)" }} />
            {label}{" "}
            {figure.pending ? (
              "…"
            ) : price === null ? (
              <Tipped tip={figure.error ? whyOf(figure.error) : undefined}>not served</Tipped>
            ) : (
              <Tipped tip={figure.calc}>
                <span style={{ color: "var(--ink)", fontVariantNumeric: "tabular-nums" }}>{priceText(price, item)}</span>
              </Tipped>
            )}
            {figure.lapsed !== null && <OffChip eid="view.off" lapsed why={figure.lapsed} short />}
          </span>
        );
      })}
    </Stack>
  );
}

/** Which bars they are, as the chart words it: their timeframe and style, days in the ordinary one unsaid. */
function kindOf({ timeframe = "", style }: Record<string, string> = {}) {
  if (!style && /^1?d$/i.test(timeframe)) return "";
  return [intervalWord(timeframe), STYLES.find((one) => one.id === style)?.name].filter(Boolean).join(" ");
}

/** The bars `of` asks for, the newest `MOST_BARS` of them, each level always in the prices they are drawn over. */
export function Candles({ of, levels = [] }: { of: Source; levels?: Named[] }) {
  const zone = useDisplayTz();
  const item = of.words?.symbols ?? "";
  const asked = itemsIn(item);
  const several = asked.length > 1;
  const { data, error, pending, held } = useSource(several ? null : of);
  const drawn = useMemo(() => {
    const all = (data?.rows ?? []).flatMap((row) => {
      const [open, high, low, close] = [row.open, row.high, row.low, row.close].map(decimalNumber) as (number | null)[];
      return open == null || high == null || low == null || close == null ? [] : [{ row, open, high, low, close }];
    });
    const bars = all.slice(-MOST_BARS);
    const { times, xText, ...words } = timesOf(bars.map((bar) => bar.row), zone);
    const days = onlyDays(times.filter((at) => at !== null), zone);
    const text = (of: keyof Bar) => bars.map((bar) => priceText(bar[of], item));
    return {
      bars,
      ...words,
      of: all.length,
      text: { Date: times.map((at, i) => (days ? xText(i) : (printed(at, "date", zone) ?? xText(i)))), Open: text("open"), High: text("high"), Low: text("low"), Close: text("close") },
    };
  }, [data, zone, item]);
  if (several) return <Waiting label="The chart" of={of} error={null} pending={false} empty={`Candles draw one symbol, not ${asked.map(textOf).join(", ")}`} />;
  if (!pending && drawn.bars.length === 0) return <Waiting label="The chart" of={of} error={error} pending={false} />;
  const caption = [
    [textOf(item), kindOf(of.words), drawn.over].filter(Boolean).join(", "),
    // No trade was at one: a style's prices are off the bars'.
    of.words?.style && "Worked-out prices",
    drawn.of > drawn.bars.length && data?.cut === undefined && `The last ${drawn.bars.length} of ${drawn.of} bars`,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <Joined>
      <Figures of={levels.map((level) => level.value)}>
        {(figures) => {
          if (!data) return <Waiting label="The chart" of={of} error={null} pending charts={1} plot={PLOT} lines={levels.length ? 3 : 2} />;
          const named = levels.map((level, i) => ({ ...level, figure: figures[i]! }));
          return (
            <Drawn held={held} whose={whoseOf(data, undefined, "bars")}>
              <p style={NOTE}>{caption}</p>
              {named.length > 0 && <Key levels={named} item={item} />}
              <Plot
                {...drawn}
                label={`${textOf(item)} candles`}
                levels={named.flatMap(({ tone = "muted", figure }) => {
                  const price = decimalNumber(figure.value);
                  return price === null ? [] : [{ tone, price, held: figure.held }];
                })}
              />
            </Drawn>
          );
        }}
      </Figures>
    </Joined>
  );
}

function Plot({ label, bars, text, acrossText, across, levels }: { label: string; bars: Bar[]; text: Record<keyof Said, string[]>; acrossText: (row: number) => string; across: number[]; levels: { tone: Tone; price: number; held: boolean }[] }) {
  const [lo, hi] = spanOf([...bars.flatMap((bar) => [bar.high, bar.low]), ...levels.map((level) => level.price)], 0.04);
  // `Chart` draws again on new `rows` alone, so a range a level opens is part of them, and a level moving inside it draws no bar again.
  const { rows, y } = useMemo(() => ({ rows: { length: bars.length, ...text }, y: [lo, hi] as [number, number] }), [bars, text, lo, hi]);
  return (
    <Axes x={[-0.5, bars.length - 0.5]} y={y} xText={acrossText} yText={roundText} across={across} plot={PLOT}>
      <>
        {levels.map(({ tone, price, held }, i) => (
          <i key={i} aria-hidden data-eid="view.candles.line" className={held ? "vw-rule lvl-line vw-held" : "vw-rule lvl-line"} data-tone={tone} style={{ top: `${((hi - price) / (hi - lo)) * 100}%` }} />
        ))}
        <Chart<Said> label={label} startsLast rows={rows} shapes={(size, tokens) => shapesOf(bars, y, size, tokens)} />
      </>
    </Axes>
  );
}
