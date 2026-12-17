// The indicator dialog's Style and Visibility tabs over the binding's draft `params.style`.
import { Menu } from "@base-ui/react/menu";
import { Slider } from "@base-ui/react/slider";

import type { ReactNode } from "react";
import type { CatalogRow } from "./Catalog";
import { partOf, TICK_REASON, type Dash, type Indicator, type PlotStyle, type Show } from "./marks";
import { resolveColor } from "@taji/kit/chart/color";
import type { Palette } from "./palette";
import { tokenOf } from "./looks";
import type { Option, Params } from "./InputRows";
import { Check, Choice, Row, Section, Swatch } from "@taji/kit/chart/Sheet";
import Float from "@taji/kit/ui/Float";
import Switch from "@taji/kit/ui/Switch";
import { enter } from "@taji/kit/shell/keys";

type Unit = "minutes" | "hours" | "days" | "weeks" | "months";
type Shown = Exclude<keyof Show, "interval">;
/** A binding's look over its defaults. */
export type Style = {
  plots?: Record<string, { visible?: boolean; color?: string; colors?: string[]; width?: number; kind?: PlotStyle; price_line?: boolean; line?: Dash }>;
  fills?: ({ visible?: boolean; colors?: string[]; alpha?: number } | null)[];
  levels?: ({ visible?: boolean; color?: string; line?: Dash; value?: number } | null)[];
  show?: Partial<Record<Shown, boolean>>;
  precision?: number;
  visibility?: Partial<Record<Unit, [number, number] | false>>;
};
export type Edit = (path: (string | number)[], value: unknown) => void;
const PRECISIONS: Option[] = [{ id: "default", name: "Default" }, ...Array.from({ length: 9 }, (_, n) => ({ id: String(n), name: String(n) }))];
const UNITS: [Unit, string, number][] = [
  ["minutes", "Minutes", 59],
  ["hours", "Hours", 24],
  ["days", "Days", 366],
  ["weeks", "Weeks", 52],
  ["months", "Months", 12],
];

/** The plot styles `row`'s style schema offers output `name`, in its order, each by its `x-titles` label (the menu). */
export function plotStyles(row: CatalogRow | undefined, name: string): { id: PlotStyle; name: string }[] {
  type Node = { properties?: Record<string, Node>; enum?: string[]; "x-titles"?: string[] };
  const kind = (row?.schema as Node | null | undefined)?.properties?.style?.properties?.plots?.properties?.[name]?.properties?.kind;
  return (kind?.enum ?? []).map((id, k) => ({ id: id as PlotStyle, name: kind?.["x-titles"]?.[k] ?? id }));
}

/** One 18 px glyph per served plot style, drawn from its name; a style with none reads as a line. */
export const PLOT_ICONS: Record<string, ReactNode> = {
  line: <path d="M2 13 6 7l4 4 6-7" fill="none" />,
  line_breaks: <path d="M2 13 6 7l3 3M11 9l5-5" fill="none" />,
  step: <path d="M2 12h4V7h4v4h4V5h2" fill="none" />,
  step_breaks: <path d="M2 12h4V7h3M11 11h3V5h2" fill="none" />,
  step_diamonds: (
    <>
      <path d="M2 12h4V7h4v4h4V5h2" fill="none" />
      <path d="M6 8l1.5 1.5L6 11l-1.5-1.5zM10 8l1.5 1.5L10 11l-1.5-1.5zM14 7l1.5 1.5L14 10l-1.5-1.5z" stroke="none" fill="currentColor" />
    </>
  ),
  histogram: <path d="M3 15V9M6 15V5M9 15V11M12 15V7M15 15V3" fill="none" strokeWidth="1" />,
  cross: <path d="M2.5 12h3M4 10.5v3M7.5 6h3M9 4.5v3M12.5 10h3M14 8.5v3" fill="none" />,
  area: (
    <>
      <path d="M2 13 6 7l4 4 6-7v11H2z" stroke="none" fill="currentColor" opacity={0.3} />
      <path d="M2 13 6 7l4 4 6-7" fill="none" />
    </>
  ),
  area_breaks: (
    <>
      <path d="M2 13 6 7l3 3v5H2zM11 9l5-5v11h-5z" stroke="none" fill="currentColor" opacity={0.3} />
      <path d="M2 13 6 7l3 3M11 9l5-5" fill="none" />
    </>
  ),
  columns: <path d="M2 15v-5h3v5zM7 15V5h3v10zM12 15V8h3v7z" stroke="none" fill="currentColor" />,
  circles: (
    <>
      <circle cx="3" cy="13" r="1.5" stroke="none" fill="currentColor" />
      <circle cx="7" cy="7" r="1.5" stroke="none" fill="currentColor" />
      <circle cx="11" cy="11" r="1.5" stroke="none" fill="currentColor" />
      <circle cx="15" cy="4" r="1.5" stroke="none" fill="currentColor" />
    </>
  ),
};

/** The plot-style menu: its "Price line" toggle at the head, then the styles, the current one checked. */
export function PlotStyleMenu({
  label,
  value,
  options,
  priceLine,
  onKind,
  onPriceLine,
}: {
  label: string;
  value: PlotStyle;
  options: { id: PlotStyle; name: string }[];
  priceLine: boolean;
  onKind: (kind: PlotStyle) => void;
  onPriceLine: (on: boolean) => void;
}) {
  return (
    <Menu.Root>
      <Menu.Trigger className="select icon" aria-label={label} data-style={value} data-tip={options.find((one) => one.id === value)?.name ?? value}>
        <svg width="18" height="18" viewBox="0 0 18 18" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" aria-hidden>
          {PLOT_ICONS[value] ?? PLOT_ICONS.line}
        </svg>
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={4}>
          <Menu.Popup className="ctxmenu sh-menu sh-kinds" render={(props) => <Float {...props} />} data-eid="sheet.plot_style">
            <Menu.CheckboxItem className="ctx sh-head" checked={priceLine} onCheckedChange={onPriceLine}>
              <span className="lb">Price line</span>
              {/* The row is the control: the switch only shows its state, inert so a press lands on the row. */}
              <span className="sh-state" inert aria-hidden>
                <Switch on={priceLine} label="Price line" eid="sheet.plot_style.price_line" onValueChange={onPriceLine} />
              </span>
            </Menu.CheckboxItem>
            <Menu.RadioGroup value={value} onValueChange={(next) => onKind(next as PlotStyle)}>
              {options.map((one) => (
                <Menu.RadioItem key={one.id} className="ctx" value={one.id} closeOnClick data-checked={one.id === value || undefined}>
                  <span className="lb">{one.name}</span>
                </Menu.RadioItem>
              ))}
            </Menu.RadioGroup>
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

/** A colour and its opacity as a style word: `#rrggbbaa`, or `#rrggbb` when opaque. A colour that is no hex (a P3 token, `color(display-p3 …)`) is read as sRGB first; `canvas` stands in for the probe. */
export function wordOf(color: string, opacity: number, canvas?: CanvasRenderingContext2D): string {
  const byte = (v: number) => Math.round(Math.min(Math.max(v, 0), 1) * 255).toString(16).padStart(2, "0");
  let hex = color.slice(0, 7).toLowerCase();
  if (!/^#[0-9a-f]{6}/i.test(color)) {
    const { r, g, b } = resolveColor(color, "srgb", canvas);
    hex = `#${byte(r)}${byte(g)}${byte(b)}`;
  }
  const alpha = byte(opacity);
  return `${hex}${alpha === "ff" ? "" : alpha}`;
}

/** A served word as the picker shows it: a theme token or the palette slot (`""`, `slot`) resolved, its alpha byte as opacity. */
export function splitWord(word: string, palette: Pick<Palette, "accent" | "up" | "down">, slot: string): { color: string; opacity: number } {
  const color = tokenOf(word, palette) ?? slot;
  return /^#[0-9a-f]{8}$/i.test(color) ? { color: color.slice(0, 7), opacity: parseInt(color.slice(7), 16) / 255 } : { color, opacity: 1 };
}

/** `style` with the field at `path` set to `value`, or cleared when `value` is undefined. */
export function edited(style: Style, path: (string | number)[], value: unknown): Style {
  const put = (at: unknown, [key, ...rest]: (string | number)[]): unknown => {
    const into = (typeof key === "number" ? [...((at as unknown[] | undefined) ?? [])] : { ...((at as object | undefined) ?? {}) }) as Record<string | number, unknown>;
    if (Array.isArray(into)) while (into.length < (key as number)) into.push(null);
    const next = rest.length > 0 ? put(into[key!] ?? undefined, rest) : value;
    if (next !== undefined) into[key!] = next;
    else if (Array.isArray(into)) into[key!] = null;
    else delete into[key!];
    return into;
  };
  return put(style, path) as Style;
}

/** `value` without empty objects, and arrays without trailing empties; undefined when nothing is left. */
export function pruned(value: unknown): unknown {
  if (Array.isArray(value)) {
    const items = value.map((one) => pruned(one) ?? null);
    while (items.length > 0 && items.at(-1) === null) items.pop();
    return items.length > 0 ? items : undefined;
  }
  if (value === null || typeof value !== "object") return value;
  const kept = Object.entries(value).flatMap(([key, one]) => {
    const left = pruned(one);
    return left === undefined ? [] : [[key, left] as const];
  });
  return kept.length > 0 ? Object.fromEntries(kept) : undefined;
}

/** `params` with `style` as its `style` key, or with none when the style is empty. */
export function styled(params: Params, style: Style): Params {
  const { style: _, ...rest } = params;
  const left = pruned(style);
  return left === undefined ? rest : { ...rest, style: left };
}

/** The Style tab's rows over the binding's `entries` (its outputs, or its one valueless entry) and the draft `style`. */
export function StyleRows({
  entries,
  row,
  style,
  onStyle,
  onCommit,
  palette,
  slot,
}: {
  entries: Indicator[];
  row: CatalogRow | undefined;
  style: Style;
  onStyle: Edit;
  /** A commit point: the edit applies. */
  onCommit: () => void;
  palette: Pick<Palette, "accent" | "up" | "down">;
  /** The palette slot's colour an output served with `""` draws in. */
  slot: (entry: Indicator) => string;
}) {
  const outputs = entries.filter((one, n) => !one.valueless && !partOf(entries, n));
  const meta = entries[0]?.meta;
  /** An edit a pick makes: a check, a select, a swatch or a thickness, each committed as it is made. */
  const pick: Edit = (path, value) => {
    onStyle(path, value);
    onCommit();
  };
  const show = (key: Shown, label: string) => (
    <Row key={key}>
      <Check label={label} on={style.show?.[key] ?? meta?.show[key] ?? true} onChange={(on) => pick(["show", key], on)} />
    </Row>
  );
  // What the script has drawn, the manifest declaring no drawings.
  const drew = meta?.drawings;
  const objects = [
    drew?.lines.length || drew?.polylines?.length ? show("lines", "Lines") : null,
    drew?.boxes?.length ? show("boxes", "Boxes") : null,
    drew?.labels?.length ? show("labels", "Pane labels") : null,
    drew?.tables.length ? show("tables", "Tables") : null,
  ].filter(Boolean);
  const well = (label: string, word: string, fallback: string, onWord: (word: string) => void, more: Partial<Parameters<typeof Swatch>[0]> = {}) => {
    const { color, opacity } = splitWord(word, palette, fallback);
    return <Swatch label={label} color={color} opacity={opacity} onChange={(picked) => onWord(wordOf(picked, opacity))} onOpacity={(picked) => onWord(wordOf(color, picked))} {...more} />;
  };
  return (
    <>
      {outputs.map((entry) => {
        const name = entry.name;
        const look = style.plots?.[name] ?? {};
        const title = entry.plot?.title ?? name;
        const thickness = {
          lined: true,
          thickness: look.width ?? entry.plot?.width ?? 1,
          onThickness: (px: number) => pick(["plots", name, "width"], px),
          line: look.line ?? entry.plot?.line ?? "solid",
          onLine: (line: Dash) => pick(["plots", name, "line"], line),
        };
        const check = <Check label={title} on={look.visible ?? entry.plot?.visible ?? true} onChange={(on) => pick(["plots", name, "visible"], on)} />;
        // A script's own kinds (a marker, a char, a candle…) keep their kind: no style to pick.
        const options = plotStyles(row, name);
        const served = row?.indicator.plots?.find((one) => one.name === name)?.kind;
        const kind =
          served !== undefined && !options.some((one) => one.id === served) ? null : (
            <PlotStyleMenu
              label={`${title} plot style`}
              value={look.kind ?? entry.style ?? "line"}
              options={options}
              priceLine={look.price_line ?? entry.plot?.priceLine ?? false}
              onKind={(picked) => pick(["plots", name, "kind"], picked)}
              onPriceLine={(on) => pick(["plots", name, "price_line"], on)}
            />
          );
        // A colour the script computes per bar has no colour to pick: the well keeps its thickness and line.
        if (entry.plot?.computed)
          return (
            <Row key={name} label={check}>
              <Swatch label={`${title} line`} color="currentColor" {...thickness} />
              {kind}
            </Row>
          );
        const colors = look.colors ?? entry.plot?.colors;
        if (!colors)
          return (
            <Row key={name} label={check}>
              {well(`${title} color`, look.color ?? entry.plot?.color ?? "", slot(entry), (word) => pick(["plots", name, "color"], word), thickness)}
              {kind}
            </Row>
          );
        return [
          <Row key={name}>{check}</Row>,
          ...colors.map((word, k) => (
            <Row key={`${name}:${k}`} nest label={`Color ${k}`}>
              {well(`${title} color ${k}`, word, slot(entry), (picked) => pick(["plots", name, "colors"], colors.map((one, j) => (j === k ? picked : one))), thickness)}
              {k === 0 && kind}
            </Row>
          )),
        ];
      })}
      {(meta?.fills ?? []).map((fill, k) => {
        const look = style.fills?.[k] ?? {};
        const colors = fill.computed ? [] : (look.colors ?? fill.colors);
        return [
          <Row key={`fill:${k}`}>
            <Check label={fill.title} on={look.visible ?? fill.visible !== false} onChange={(on) => pick(["fills", k, "visible"], on)} />
          </Row>,
          // One alpha per fill: each colour's Opacity is the fill's.
          ...colors.map((word, j) => (
            <Row key={`fill:${k}:${j}`} nest label={`Color ${j}`}>
              <Swatch
                label={`${fill.title} color ${j}`}
                color={splitWord(word, palette, palette.accent).color}
                opacity={look.alpha ?? fill.alpha}
                onChange={(picked) => pick(["fills", k, "colors"], colors.map((one, i) => (i === j ? picked : one)))}
                onOpacity={(picked) => pick(["fills", k, "alpha"], picked)}
              />
            </Row>
          )),
        ];
      })}
      {(meta?.levels ?? []).map((level, k) => {
        const look = style.levels?.[k] ?? {};
        const title = level.title ?? String(level.value);
        const value = look.value ?? level.value;
        return (
          <Row key={`level:${k}`} label={<Check label={title} on={look.visible ?? level.visible !== false} onChange={(on) => pick(["levels", k, "visible"], on)} />}>
            {well(`${title} color`, look.color ?? level.color, palette.accent, (word) => pick(["levels", k, "color"], word), {
              line: look.line ?? level.line ?? "solid",
              onLine: (line: Dash) => pick(["levels", k, "line"], line),
            })}
            {/* Applied as it is left; a value moved elsewhere remounts it. */}
            <input
              key={value}
              className="sh-num"
              type="number"
              aria-label={`${title} value`}
              defaultValue={value}
              onBlur={(event) => {
                const typed = event.currentTarget.valueAsNumber;
                if (Number.isFinite(typed) && typed !== value) pick(["levels", k, "value"], typed);
              }}
              onKeyDown={(event) => enter(event) && event.currentTarget.blur()}
            />
          </Row>
        );
      })}
      {objects.length > 0 && (
        <>
          <Section name="Graphic objects" />
          {objects}
        </>
      )}
      {outputs.length > 0 && (
        <>
          <Section name="Output values" />
          <Row label="Precision">
            <Choice label="Precision" value={style.precision === undefined ? "default" : String(style.precision)} options={PRECISIONS} onChange={(picked) => pick(["precision"], picked === "default" ? undefined : Number(picked))} />
          </Row>
          {show("scale_labels", "Labels on price scale")}
          {show("values", "Values in status line")}
        </>
      )}
      <Section name="Input values" />
      {show("inputs", "Inputs in status line")}
    </>
  );
}

/** A Visibility row's span: from, Base UI's two-thumbed slider over the unit's bounds, to; `off` greys it. */
function Span({
  name,
  most,
  span,
  off,
  onSpan,
  onCommit,
}: {
  name: string;
  most: number;
  span: [number, number];
  off?: boolean;
  onSpan: (span: [number, number]) => void;
  onCommit: () => void;
}) {
  const [from, to] = span;
  const typed = (value: string, end: 0 | 1) => {
    const n = Math.min(Math.max(Math.round(Number(value)) || 1, 1), most);
    onSpan(end === 0 ? [n, Math.max(n, to)] : [Math.min(from, n), n]);
  };
  return (
    <span className="sh-span" inert={off}>
      <input
        className="sh-num"
        type="number"
        aria-label={`${name} from`}
        min={1}
        max={most}
        value={from}
        onChange={(event) => typed(event.target.value, 0)}
        onBlur={onCommit}
        onKeyDown={(event) => enter(event) && event.currentTarget.blur()}
      />
      <Slider.Root className="is-slider" value={span} min={1} max={most} disabled={off} onValueChange={(next) => onSpan(next as [number, number])} onValueCommitted={onCommit}>
        <Slider.Control className="is-control">
          <Slider.Track className="is-track">
            <Slider.Indicator className="is-fill" />
            <Slider.Thumb className="is-thumb" index={0} getAriaLabel={() => `${name} from, drag`} />
            <Slider.Thumb className="is-thumb" index={1} getAriaLabel={() => `${name} to, drag`} />
          </Slider.Track>
        </Slider.Control>
      </Slider.Root>
      <input
        className="sh-num"
        type="number"
        aria-label={`${name} to`}
        min={1}
        max={most}
        value={to}
        onChange={(event) => typed(event.target.value, 1)}
        onBlur={onCommit}
        onKeyDown={(event) => enter(event) && event.currentTarget.blur()}
      />
    </span>
  );
}

const still = () => {};
const SECONDS_REASON = "Seconds visibility is not built";

/** The Visibility tab over the draft `style`: Ticks are off Taji's intervals, Seconds not built, Ranges off its bars. */
export function VisibilityRows({ style, onStyle, onCommit }: { style: Style; onStyle: Edit; onCommit: () => void }) {
  return (
    <>
      <Row>
        <Check label="Ticks" on onChange={still} disabled title={TICK_REASON} />
      </Row>
      <Row label={<Check label="Seconds" on onChange={still} disabled title={SECONDS_REASON} />}>
        <Span name="Seconds" most={59} span={[1, 59]} off onSpan={still} onCommit={still} />
      </Row>
      {UNITS.map(([unit, name, most]) => {
        const held = style.visibility?.[unit];
        return (
          <Row
            key={unit}
            label={
              <Check
                label={name}
                on={held !== false}
                onChange={(on) => {
                  onStyle(["visibility", unit], on ? undefined : false);
                  onCommit();
                }}
              />
            }
          >
            <Span name={name} most={most} span={held || [1, most]} off={held === false} onSpan={(span) => onStyle(["visibility", unit], span)} onCommit={onCommit} />
          </Row>
        );
      })}
      <Row>
        <Check label="Ranges" on onChange={still} disabled title="Indicators read time bars" />
      </Row>
    </>
  );
}
