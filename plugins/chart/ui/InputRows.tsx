// The indicator dialog's Inputs tab: the rows the schema's dialect names (`x-order`, `x-group`, `x-inline`, `x-active`, `title`,
// `x-tooltip`, `x-titles`).
import { Fragment } from "react";
import { SECTIONS, lengthOf } from "./Intervals";
import { DEFAULT_ZONE, wallParts, wallUtc } from "@taji/plugin";
import type { CatalogRow } from "./Catalog";
import { intervalWords } from "./gesture";
import { titleOf } from "./looks";
import type { Indicator } from "./marks";
import { Check, Choice, Row, Section, Swatch, Tip } from "@taji/kit/chart/Sheet";
import { wordOf } from "./StyleRows";
import { enter } from "@taji/kit/shell/keys";

export type Params = Record<string, unknown>;
/** Instance settings the kernel reserves in params; not generic Inputs rows. */
const RESERVED = ["source", "calc", "calc_closes", "offset", "origin", "style"];
type Field = NonNullable<NonNullable<CatalogRow["schema"]>["properties"]>[string] & {
  title?: string;
  "x-tooltip"?: string;
  "x-group"?: string;
  "x-inline"?: string;
  /** What enables this one, greyed and disabled otherwise: a boolean property that reads true, or `{ key: words }`, an enum property whose shown value is one of the words. */
  "x-active"?: string | Record<string, string[]>;
  "x-titles"?: string[];
  /** The `step`: a number's increment. */
  "x-step"?: number;
  /** A `timestamp` or `price` input the chart picks when the indicator is added (`pick.ts`). */
  "x-confirm"?: boolean;
  oneOf?: { enum?: string[] }[];
};
/** `CatalogRow["schema"]` with the dialect the kernel serves beside it. */
export type Schema = { properties?: Record<string, Field>; "x-order"?: string[] };
export type Option = { id: string; name: string };
/** The Source fields, where the schema serves none. */
const FIELDS = ["open", "high", "low", "close", "volume", "hl2", "hlc3", "ohlc4", "hlcc4"];
const CHART = "chart";
const plotId = (binding: string, plot: string) => JSON.stringify({ binding, plot });

/** A parameter's label: a period is its Length, `calc` its Timeframe. */
export const wordsOf = (key: string) =>
  key === "period"
    ? "Length"
    : key === "calc"
      ? "Timeframe"
      : key
          .split("_")
          .map((word, k) => (["ma", "rth", "atr"].includes(word) ? word.toUpperCase() : k === 0 ? word[0]!.toUpperCase() + word.slice(1) : word))
          .join(" ");

/** Whether `value` is a number `field` takes. */
const fits = (field: Field, value: unknown) =>
  typeof value === "number" &&
  Number.isFinite(value) &&
  (field.minimum === undefined || value >= field.minimum) &&
  (field.maximum === undefined || value <= field.maximum) &&
  (field.type !== "integer" || Number.isInteger(value));

/** The schema's inputs, Sources and reserved settings aside: the generic rows. */
export const inputsOf = (row: CatalogRow | undefined) => Object.entries(row?.schema?.properties ?? {}).filter(([key, field]) => !RESERVED.includes(key) && field.format !== "source");

/** The value a field shows: what `params` holds, else the schema's default. */
const shown = (field: Field | undefined, params: Params, key: string) => params[key] ?? field?.default;

/** One Source select per `format: "source"` property of `row`: the served field words, titled by `x-titles` in their order, then every
 *  other binding's output on the pane as `<legend name>: <output title>`, each id the `{binding, plot}` it posts as JSON; `value`
 *  the id `params[key]` names. */
export function sourcesOf(row: CatalogRow | undefined, indicators: Indicator[], id: string, params: Params): { key: string; options: Option[]; value: string }[] {
  const plots = indicators.filter((one) => one.id !== id && !one.valueless).map((one) => ({ id: plotId(one.id, one.name), name: `${titleOf(one.meta, one.name).name}: ${one.plot?.title ?? one.name}` }));
  return Object.entries((row?.schema as Schema | null | undefined)?.properties ?? {})
    .filter(([, field]) => field.format === "source")
    .map(([key, field]) => {
      const words = field.oneOf?.find((one) => one.enum)?.enum ?? FIELDS;
      const options = [...words.map((word, k) => ({ id: word, name: field["x-titles"]?.[k] ?? word })), ...plots];
      const given = params[key] as string | { binding: string; plot: string } | undefined;
      return { key, options, value: typeof given === "object" ? plotId(given.binding, given.plot) : (given ?? (field.default as string | undefined) ?? "") };
    });
}

/** What a Source id posts: a field word, or `{binding, plot}`. */
export const sourceOf = (id: string): string | { binding: string; plot: string } => (id.startsWith("{") ? JSON.parse(id) : id);

/** The Timeframe select: Chart (no `calc`), then the toolbar menu's intervals longer than the chart's, in its order. */
export const timeframesOf = (chart: string | null): Option[] => [
  { id: CHART, name: "Chart" },
  ...SECTIONS.flatMap((section) => section.items)
    .filter((tf) => chart === null || lengthOf(tf) > lengthOf(chart))
    .map((tf) => ({ id: tf, name: intervalWords(tf) })),
];

/** `params` with `calc` set to `tf`, or without it for Chart. */
export const withCalc = (params: Params, tf: string): Params => {
  const { calc: _, ...rest } = params;
  return tf === CHART ? rest : { ...rest, calc: tf };
};

/** Whether Ok may post: every number the Inputs tab draws holds a value its schema takes, every symbol one. */
export const readyOf = (row: CatalogRow | undefined, params: Params) =>
  rowsOf(row?.schema).every(
    (entry) =>
      "group" in entry ||
      entry.fields.every((one) => {
        if (one.kind === "number" || one.kind === "time" || one.kind === "price") return fits(one.field, shown(one.field, params, one.key));
        return one.field.format !== "symbol" || String(shown(one.field, params, one.key) ?? "") !== "";
      }),
  );

/** One control of the Inputs tab; `label` and `tip` absent where the schema names none. */
export type Item = {
  key: string;
  kind: "check" | "number" | "choice" | "source" | "timeframe" | "color" | "session" | "interval" | "text" | "time" | "price";
  field: Field;
  label?: string;
  tip?: string;
  options?: Option[];
};
/** A group's heading, or one row of controls (several where the schema pairs them inline). */
export type Entry = { group: string } | { fields: Item[] };

const kindOf = (field: Field): Item["kind"] =>
  field.format === "source"
    ? "source"
    : field.format === "timestamp"
      ? "time"
      : field.format === "price"
        ? "price"
        : field.type === "boolean"
      ? "check"
      : field.enum
        ? "choice"
        : field.format === "color" || field.format === "session" || field.format === "interval"
          ? field.format
          : field.type === "string"
            ? "text"
            : "number";

/** The interval menu, a script's `interval` input picking from it. */
const INTERVALS: Option[] = SECTIONS.flatMap((section) => section.items).map((tf) => ({ id: tf, name: intervalWords(tf) }));
const pad = (n: number) => String(n).padStart(2, "0");
/** A UTC millisecond as the date and time fields show it in `zone`: `YYYY-MM-DD` and `HH:MM`; empty when unset. */
export function wallOf(zone: string, ms: unknown): [string, string] {
  if (typeof ms !== "number") return ["", ""];
  const p = wallParts(zone, ms);
  return [`${p.year}-${pad(p.month)}-${pad(p.day)}`, `${pad(p.hour)}:${pad(p.minute)}`];
}
/** The UTC millisecond of the date and time fields in `zone`; null until both hold a value. */
export function msOf(zone: string, date: string, clock: string): number | null {
  const d = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  const t = /^(\d{2}):(\d{2})$/.exec(clock);
  return d && t ? wallUtc(zone, +d[1]!, +d[2]!, +d[3]!, +t[1]!, +t[2]!) * 1000 : null;
}
/** A session word `HHMM-HHMM` as its two `HH:MM` ends. */
const endsOf = (word: string) => word.split("-").map((end) => `${end.slice(0, 2)}:${end.slice(2)}`) as [string?, string?];

/** The Inputs tab's rows as the schema draws them: in `x-order` (a schema with none draws only Timeframe), each property's title and
 *  tooltip verbatim (an untitled property keeps its `wordsOf` words, but for one paired inline), a group's heading where the group
 *  changes, properties sharing an `x-inline` id one row, an enum's options by `x-titles`. */
export function rowsOf(schema: Schema | null | undefined): Entry[] {
  const props = schema?.properties ?? {};
  const order = schema?.["x-order"] ?? ["calc"];
  const item = (key: string): Item | null => {
    // The reserved settings need no property of their own; an indicator's own `offset` (ALMA's) keeps its type.
    const field = props[key] ?? (key === "offset" ? { type: "integer", default: 0 } : {});
    if (key === "calc") return { key, kind: "timeframe", field, label: field.title ?? "Timeframe", tip: field["x-tooltip"] };
    if (key === "calc_closes") return { key, kind: "check", field, label: field.title ?? "Wait for timeframe closes", tip: field["x-tooltip"] };
    // A layer's `style` object is the Style tab's rows, not an input.
    if (key === "style" || !(key in props || key === "offset")) return null;
    const titles = field["x-titles"];
    const options = field.enum?.map((word, k) => ({ id: word, name: titles?.[k] ?? wordsOf(word) }));
    // One paired inline is the checkbox beside another's title.
    const label = field.title ?? (field["x-inline"] === undefined ? wordsOf(key) : undefined);
    return { key, kind: kindOf(field), field, label, tip: field["x-tooltip"], options };
  };
  const entries: Entry[] = [];
  let group: string | undefined;
  const taken = new Set<string>();
  for (const key of order) {
    if (taken.has(key)) continue;
    const inline = props[key]?.["x-inline"];
    const keys = inline === undefined ? [key] : order.filter((other) => props[other]?.["x-inline"] === inline);
    keys.forEach((one) => taken.add(one));
    const fields = keys.flatMap((one) => item(one) ?? []);
    if (fields.length === 0) continue;
    const heading = props[key]?.["x-group"];
    if (heading !== group && heading !== undefined) entries.push({ group: heading });
    group = heading;
    entries.push({ fields });
  }
  return entries;
}

/** The Inputs tab: `rowsOf` the schema, a Source select under each source input and Timeframe's under `calc`. */
export function InputRows({
  row,
  params,
  onParams,
  onCommit,
  indicators,
  id,
  timeframe,
  zone = DEFAULT_ZONE,
  tick,
}: {
  row: CatalogRow | undefined;
  params: Params;
  onParams: (change: (was: Params) => Params) => void;
  /** A commit point: the edit applies. */
  onCommit: () => void;
  indicators: Indicator[];
  id: string;
  /** The chart's interval, the floor of Timeframe's picks. */
  timeframe: string | null;
  /** The display timezone a time input's date and time are in. */
  zone?: string;
  /** The instrument's tick, a price input's step. */
  tick?: number;
}) {
  const set = (key: string, value: unknown) => onParams((was) => ({ ...was, [key]: value }));
  /** An edit a pick makes: a check or a select, committed as it is made. */
  const pick = (key: string, value: unknown) => {
    set(key, value);
    onCommit();
  };
  const schema = row?.schema as Schema | null | undefined;
  const sources = sourcesOf(row, indicators, id, params);
  const calc = typeof params.calc === "string" ? params.calc : CHART;
  /** Whether an `x-active` gate is open. */
  const active = (gate: Field["x-active"]) => {
    if (gate === undefined) return true;
    if (typeof gate === "string") return shown(schema?.properties?.[gate], params, gate) === true;
    return Object.entries(gate).every(([key, words]) => words.includes(String(shown(schema?.properties?.[key], params, key))));
  };
  const control = (one: Item, label = one.label) => {
    const words = label ?? wordsOf(one.key);
    const off = !active(one.field["x-active"]);
    const value = shown(one.field, params, one.key);
    if (one.kind === "check") return <Check key={one.key} label={label ?? ""} tip={one.tip} on={value === true} disabled={off} onChange={(on) => pick(one.key, on)} />;
    if (one.kind === "source") {
      const source = sources.find((found) => found.key === one.key)!;
      return <Choice key={one.key} label={words} disabled={off} value={source.value} options={source.options} onChange={(picked) => pick(one.key, sourceOf(picked))} />;
    }
    if (one.kind === "timeframe")
      return (
        <Choice
          key={one.key}
          label={words}
          disabled={off}
          value={calc}
          options={timeframesOf(timeframe)}
          onChange={(tf) => {
            onParams((was) => withCalc(was, tf));
            onCommit();
          }}
        />
      );
    if (one.kind === "color") {
      const word = typeof value === "string" ? value : "";
      const opacity = word.length === 9 ? parseInt(word.slice(7), 16) / 255 : 1;
      return <Swatch key={one.key} label={words} color={word.slice(0, 7)} opacity={opacity} onChange={(picked) => pick(one.key, wordOf(picked, opacity))} onOpacity={(picked) => pick(one.key, wordOf(word, picked))} />;
    }
    if (one.kind === "session") {
      const ends = endsOf(String(value ?? ""));
      const end = (at: 0 | 1, side: string) => (
        <input
          key={`${one.key}.${at}`}
          className="sh-num"
          type="time"
          aria-label={`${words} ${side}`}
          disabled={off}
          value={ends[at] ?? ""}
          onChange={(event) => {
            const next = [...ends];
            next[at] = event.target.value;
            if (next[0] && next[1]) set(one.key, next.map((time) => time!.replace(":", "")).join("-"));
          }}
          onBlur={onCommit}
        />
      );
      return <Fragment key={one.key}>{end(0, "from")}{end(1, "to")}</Fragment>;
    }
    if (one.kind === "time") {
      const [date, clock] = wallOf(zone, value);
      const field = (side: "date" | "time", shownValue: string, to: (typed: string) => number | null) => (
        <input
          key={`${one.key}.${side}`}
          className="sh-num"
          type={side}
          aria-label={`${words} ${side}`}
          disabled={off}
          value={shownValue}
          onChange={(event) => {
            const ms = to(event.target.value);
            if (ms !== null) set(one.key, ms);
          }}
          onBlur={onCommit}
        />
      );
      return (
        <Fragment key={one.key}>
          {field("date", date, (typed) => msOf(zone, typed, clock))}
          {field("time", clock, (typed) => msOf(zone, date, typed))}
        </Fragment>
      );
    }
    if (one.kind === "interval") {
      const given = String(value ?? "");
      const options = INTERVALS.some((tf) => tf.id === given) ? INTERVALS : [...INTERVALS, { id: given, name: intervalWords(given) }];
      return <Choice key={one.key} label={words} disabled={off} value={given} options={options} onChange={(tf) => pick(one.key, tf)} />;
    }
    if (one.kind === "text")
      return (
        <input
          key={one.key}
          className="sh-num"
          type="text"
          aria-label={words}
          disabled={off}
          value={String(value ?? "")}
          onChange={(event) => set(one.key, event.target.value)}
          onBlur={onCommit}
          onKeyDown={(event) => enter(event) && event.currentTarget.blur()}
        />
      );
    if (one.kind === "choice") return <Choice key={one.key} label={words} disabled={off} value={String(value ?? one.options![0]!.id)} options={one.options!} onChange={(word) => pick(one.key, word)} />;
    return (
      <input
        key={one.key}
        className="sh-num"
        type="number"
        aria-label={words}
        disabled={off}
        min={one.field.minimum}
        max={one.field.maximum}
        step={one.field.type === "integer" ? 1 : one.kind === "price" && tick ? tick : (one.field["x-step"] ?? "any")}
        value={String(value ?? "")}
        onChange={(event) => set(one.key, event.target.value === "" ? "" : Number(event.target.value))}
        onBlur={onCommit}
        onKeyDown={(event) => enter(event) && event.currentTarget.blur()}
      />
    );
  };
  /** A non-checkbox's tooltip, after its control: Timeframe's is the "?", an input's the ⓘ of a script input's `tooltip`. */
  const tipAfter = (one: Item, tip = one.tip) => tip && one.kind !== "check" && <Tip key={`${one.key}.tip`} words={tip} glyph={one.key === "calc" ? "?" : "info"} />;
  /** A control after another on its row: a titled one wears its words before it. */
  const beside = (one: Item) => (
    <Fragment key={one.key}>
      {one.kind !== "check" && one.label && <span>{one.label}</span>}
      {control(one)}
      {tipAfter(one)}
    </Fragment>
  );
  return (
    <>
      {rowsOf(schema).map((entry, k) => {
        if ("group" in entry) return <Section key={`g${k}`} name={entry.group} />;
        const [first, second, ...rest] = entry.fields;
        if (!second) {
          if (first!.kind === "check") return <Row key={first!.key}>{control(first!)}</Row>;
          return (
            <Row key={first!.key} label={first!.label}>
              {control(first!)}
              {tipAfter(first!)}
            </Row>
          );
        }
        // A bare checkbox before a titled field: the checkbox wears its words, the fields sit in the controls' column.
        if (first!.kind === "check" && !first!.label && second.kind !== "check" && second.label)
          return (
            <Row key={first!.key} label={control(first!, second.label)}>
              {control(second)}
              {tipAfter(second, second.tip ?? first!.tip)}
              {rest.map(beside)}
            </Row>
          );
        return <Row key={first!.key}>{entry.fields.map(beside)}</Row>;
      })}
    </>
  );
}
