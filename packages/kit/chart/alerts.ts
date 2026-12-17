// An alert's words, as the kernel states them and as the alert dialogs print them: the watch rows, their conditions and default messages. Pure, so the frame and the panes read the same sentences.
import type { components } from "@taji/wire";
import { textOf, type Session } from "../state/item";

/** An indicator's plot as a watch takes it: the binding's definition name (`rsi` of `rsi@1`), its params, one of its `series`, and
 *  the legend's words for the message. */
export type Plot = { name: string; params: Record<string, unknown>; plot: string; title?: string };

export type ProductColumn = components["schemas"]["ProductColumn"];
export type ToolColumn = components["schemas"]["ToolColumn"];

/** A side other than a typed value: the spot, a plot, a product's column or a stored table's value. */
export type Kind = "price" | { indicator: Plot } | { product: ProductColumn } | { tool: ToolColumn };

/** A side that is read: any `Kind` but the spot. */
export type Read = Exclude<Kind, "price">;
/** Whether a side is an indicator's plot. */
export const isPlot = (one: Kind | null | undefined): one is { indicator: Plot } => typeof one === "object" && one !== null && "indicator" in one;
/** Whether a side is a stored table's value. */
export const isTool = (one: Kind | null | undefined): one is { tool: ToolColumn } => typeof one === "object" && one !== null && "tool" in one;

export type Day = (typeof DAYS)[number];

/** The schedule's days, Monday first, as the kernel spells them. */
export const DAYS = ["mo", "tu", "we", "th", "fr", "sa", "su"] as const;

/** When a fire is told, in the display timezone (`watches::open`, the row's `schedule_tz`). */
export type Schedule = "24/7" | "weekdays" | "working" | { days: Day[]; from: string; to: string };

/** Who hears a fire: the window's toast and sound (`sound_secs` its length, 0 once); only inside `schedule`. */
export type Notify = {
  toast: boolean;
  sound: boolean;
  sound_secs: number;
  schedule: Schedule;
  /** Whether a fire starts a turn of the user's agent; the kernel leaves it out when off. */
  agent?: boolean;
};

/** The kernel's conditions (`When::word`), in dialog order. */
export const WHENS = [
  "crosses", "crosses_up", "crosses_down", "above", "below", "entering_channel", "exiting_channel", "inside_channel", "outside_channel",
  "moving_up", "moving_down", "moving_up_pct", "moving_down_pct",
] as const;

export type When = (typeof WHENS)[number];

export const channel = (when: string) => when.endsWith("_channel");

export const moving = (when: string) => when.startsWith("moving_");

/** The drawings an alert is set on (`Shape`): the field name and conditions, the default first. */
export const SHAPES = {
  trend_line: { name: "Trendline", whens: ["crosses", "crosses_up", "crosses_down", "above", "below"] },
  ray: { name: "Ray", whens: ["crosses", "crosses_up", "crosses_down", "above", "below"] },
  extended_line: { name: "Extended line", whens: ["crosses", "crosses_up", "crosses_down", "above", "below"] },
  horizontal_line: { name: "Horizontal line", whens: ["crosses", "crosses_up", "crosses_down", "above", "below"] },
  horizontal_ray: { name: "Horizontal ray", whens: ["crosses", "crosses_up", "crosses_down", "above", "below"] },
  parallel_channel: { name: "Parallel channel", whens: ["entering_channel", "exiting_channel", "inside_channel", "outside_channel"] },
  rectangle: { name: "Rectangle", whens: ["entering_channel", "exiting_channel", "inside_channel", "outside_channel", "above", "below"] },
  vertical_line: { name: "Vertical line", whens: ["crosses"] },
} as const satisfies Record<string, { name: string; whens: readonly When[] }>;

export type Shape = keyof typeof SHAPES;

/** `muted` a fire outside its alert's schedule: logged, told to no one. */
export type Fire = { at_utc: number; price: number; read: boolean; muted?: boolean };

export type Watch = {
  id: string;
  /** The alert's item (`equity:AAPL`); its messages say the text. */
  symbol: string;
  when: When;
  /** A level's; a move's is null; an indicator condition's bound the price or a plot in place of a number. */
  price: number | Kind | null;
  upper: number | Kind | null;
  /** An indicator condition's source and its value this poll (the spot for the price); null on the rest. */
  of?: Kind | null;
  of_value?: number | null;
  /** A move's size and bars back, its interval; null on a level. */
  value?: number | null;
  bars?: number | null;
  interval?: string | null;
  /** The second condition, as the kernel keeps it. */
  and?: AndRow[];
  trigger: "once" | "every";
  expires_utc: number | null;
  /** The kernel's: the alert's own, else the default. */
  message: string;
  name: string | null;
  notify: Notify;
  state: "active" | "paused" | "triggered" | "expired";
  added_utc: number;
  fires: Fire[];
  fired: Fire | null;
  spot: number | null;
  source: string | null;
  refused: string | null;
  /** Why a move or a drawing cannot be judged yet. */
  waiting?: string | null;
  /** A drawing's annotation id and kind, and its level at the forming bar this poll; null on the rest. */
  drawing?: string | null;
  shape?: Shape | null;
  /** The alert's session. */
  session?: Session | null;
  level?: number | { upper: number; lower: number } | { time: number } | null;
};

export type AndRow = { when: When; price?: number; upper?: number; value?: number; bars?: number };

/** The condition titles (`When::phrase`). */
export const WORDS: Record<When, string> = {
  crosses: "Crossing",
  crosses_up: "Crossing Up",
  crosses_down: "Crossing Down",
  above: "Greater Than",
  below: "Less Than",
  entering_channel: "Entering Channel",
  exiting_channel: "Exiting Channel",
  inside_channel: "Inside Channel",
  outside_channel: "Outside Channel",
  moving_up: "Moving Up",
  moving_down: "Moving Down",
  moving_up_pct: "Moving Up %",
  moving_down_pct: "Moving Down %",
};

export const phrase = (when: string) => WORDS[when as When] ?? when;

/** A price as a message prints it: as given, at least two decimals (`price_words`). */
export const priceWords = (price: number) => ((String(price).split(".")[1]?.length ?? 0) >= 2 ? String(price) : price.toFixed(2));

/** "bar" at 1, else "bars". */
export const barsWord = (bars: number) => (bars === 1 ? "bar" : "bars");

/** One condition's words (`Condition::words`): `Crossing 778.10`, `Moving Up 1% in 3 bars`, an absolute move at 4 decimals. */
export function conditionText({ when, price, upper, value, bars }: AndRow): string {
  if (moving(when)) {
    const size = when.endsWith("_pct") ? `${value}%` : (value ?? 0).toFixed(4);
    return `${phrase(when).replace(/ %$/, "")} ${size} in ${bars} ${barsWord(bars ?? 0)}`;
  }
  if (channel(when) && upper != null)
    return `${phrase(when)} (Upper Bound: ${priceWords(Math.max(price!, upper))}, Lower Bound: ${priceWords(Math.min(price!, upper))})`;
  return `${phrase(when)} ${priceWords(price!)}`;
}

/** An interval as a message prints it: `D` is `1D`. */
export const intervalLabel = (interval: string) => (/^\d/.test(interval) ? interval : `1${interval}`);

/** A plot as a message names it (`Plot::title`): the legend's words, else its name and its params' values in key order. */
export function plotTitle({ name, params, title }: Plot): string {
  if (title) return title;
  const values = Object.keys(params ?? {})
    .sort()
    .map((key) => String(params[key]));
  return values.length > 0 ? `${name} (${values.join(", ")})` : name;
}

/** A read side as a message prints it (`Operand::words`): a plot's title, a column's label (else its name). */
export function readWords(one: Read): string {
  if (isPlot(one)) return plotTitle(one.indicator);
  const column = "product" in one ? one.product : one.tool;
  return column.label ?? column.column;
}

/** A bound as a message prints it (`Operand::words`). */
export const kindWords = (one: number | Kind | null | undefined) => (typeof one === "object" && one ? readWords(one) : one === "price" ? "Price" : priceWords(Number(one ?? 0)));

/** An indicator condition's words (`Condition::words`): `RSI (14) Greater Than 70.00`, `Crossing EMA (20)`. */
export function plotWords(when: When, of: Kind | null | undefined, price: number | Kind | null, upper: number | Kind | null, value?: number | null, bars?: number | null): string {
  const head = typeof of === "object" && of ? `${readWords(of)} ` : "";
  if (moving(when)) return head + conditionText({ when, value: value ?? 0, bars: bars ?? 1 });
  if (channel(when)) {
    const both = typeof price === "number" && typeof upper === "number";
    const [hi, lo] = both ? [priceWords(Math.max(price, upper)), priceWords(Math.min(price, upper))] : [kindWords(upper), kindWords(price)];
    return `${head}${phrase(when)} (Upper Bound: ${hi}, Lower Bound: ${lo})`;
  }
  return `${head}${phrase(when)} ${kindWords(price)}`;
}

/** Whether a row's condition is an indicator's (`Condition::Indicator`). */
export const plotsOf = (watch: Pick<Watch, "of" | "price" | "upper">) => watch.of != null || [watch.price, watch.upper].some((one) => one !== null && typeof one !== "number");

/** The default message, the kernel's (`Watch::message`): a move's carries `<symbol>, <interval>`; an indicator
 *  source's ends `on <symbol>, <interval>`. */
export function defaultMessage(
  symbol: string,
  when: When,
  price: number | Kind | null,
  upper: number | Kind | null,
  more: { value?: number | null; bars?: number | null; interval?: string | null; and?: AndRow[]; of?: Kind | null } = {},
): string {
  const and = (more.and ?? []).map(conditionText);
  // A table's value is judged at the table's recompute: no interval.
  const on = more.interval && !isTool(more.of) ? `${symbol}, ${intervalLabel(more.interval)}` : symbol;
  if (plotsOf({ of: more.of && more.of !== "price" ? more.of : null, price, upper })) {
    const first = plotWords(when, more.of, price, upper, more.value, more.bars);
    if (typeof more.of === "object" && more.of) return [`${first} on ${on}`, ...and].join(" and ");
    return `${on} ${[first, ...and].join(" and ")}`;
  }
  const all: AndRow[] = [{ when, price: (price as number | null) ?? undefined, upper: (upper as number | null) ?? undefined, value: more.value ?? undefined, bars: more.bars ?? undefined }, ...(more.and ?? [])];
  const head = more.interval && all.some((one) => moving(one.when)) ? on : symbol;
  return `${head} ${all.map(conditionText).join(" and ")}`;
}

/** A drawing condition's words (`Condition::words`): the drawing's name lower-cased, a channel's bounds named by it. */
export function drawingWords(when: When, shape: Shape): string {
  if (shape === "parallel_channel") return `${phrase(when)} (Upper Bound: parallel channel, Lower Bound: parallel channel)`;
  if (shape === "rectangle") return `${phrase(when).replace(/ Channel$/, "")} rectangle`;
  return `${phrase(when)} ${SHAPES[shape].name.toLowerCase()}`;
}

/** A drawing alert's default message: `SPY, 1D Crossing trendline`. */
export const drawingMessage = (symbol: string, interval: string | null, when: When, shape: Shape) =>
  `${interval ? `${symbol}, ${intervalLabel(interval)}` : symbol} ${drawingWords(when, shape)}`;

/** `watch`'s default message. */
export const watchMessage = (watch: Watch) =>
  watch.drawing && watch.shape
    ? [drawingMessage(textOf(watch.symbol), watch.interval ?? null, watch.when, watch.shape), ...(watch.and ?? []).map(conditionText)].join(" and ")
    : defaultMessage(textOf(watch.symbol), watch.when, watch.price, watch.upper, watch);

/** The default message after its symbol: `Crossing 778.10`, a move's `1D Moving Up 1% in 1 bar`; an indicator source's
 *  before ` on <symbol>`. */
export const conditionWords = (watch: Watch) =>
  typeof watch.of === "object" && watch.of ? watchMessage(watch).replace(` on ${textOf(watch.symbol)}`, ",") : watchMessage(watch).slice(textOf(watch.symbol).length).replace(/^,? /, "");

export const unread = (watches: Watch[]) => watches.reduce((n, watch) => n + watch.fires.filter((fire) => !fire.read).length, 0);

/** The red pill: 99 at most. */
export const badge = (n: number) => (n > 99 ? "99+" : String(n));
