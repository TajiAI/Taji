// The settings dialog, the one shell the drawing, indicator and chart
// settings share: a title and close, tabs (words over a rail, or a column down
// the left), the tab's rows, then a ruled foot of a left slot, Cancel and Ok.
// Every tab's rows stay laid out under the others, so a switch never moves the
// dialog. Closing any way but Ok is Cancel: `onOpenChange(false)`.
import { Dialog } from "@base-ui/react/dialog";
import { Popover } from "@base-ui/react/popover";
import { Tabs } from "@base-ui/react/tabs";
import { Info, Pencil, Plus, X } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import Float from "../ui/Float";
import { PopoverTrigger } from "../ui/Pop";
import Segmented from "../ui/Segmented";
import { Dropdown } from "../ui/Select";
import "./sheet.css";
import { enter } from "../shell/keys";

export type LineStyle = "solid" | "dashed" | "dotted";

export type DialogTab<T extends string> = { id: T; name: string; icon?: ReactNode; body: ReactNode };

export function SettingsShell<T extends string>({
  open,
  onOpenChange,
  eid,
  title,
  className,
  tabs,
  tab,
  onTab,
  rail = false,
  foot,
  onOk,
  ready = true,
  trigger,
  initialFocus,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  eid: string;
  title: ReactNode;
  className?: string;
  tabs: DialogTab<T>[];
  tab: T;
  onTab: (tab: T) => void;
  /** The tabs down the left, chart Settings'; else a row of words. */
  rail?: boolean;
  /** The foot's left slot: Template, Defaults. */
  foot?: ReactNode;
  onOk: () => void;
  /** Ok waits on a draft the kernel would refuse. */
  ready?: boolean;
  trigger?: React.ReactElement;
  /** The field focused on open, else the dialog's first. */
  initialFocus?: React.RefObject<HTMLElement | null>;
}) {
  const popup = useRef<HTMLDivElement>(null);
  const heads = tabs.length > 1 && (
    <Tabs.List className={rail ? "sh-rail" : "sh-tabs"} aria-label="Sections" activateOnFocus>
      {tabs.map((one) => (
        <Tabs.Tab key={one.id} value={one.id} className={rail ? "sh-nav" : "sh-tab"}>
          {rail && <span className="sh-nav-ic">{one.icon}</span>}
          <span className="sh-nav-lb">{one.name}</span>
        </Tabs.Tab>
      ))}
    </Tabs.List>
  );
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      {trigger && <Dialog.Trigger render={trigger} />}
      <Dialog.Portal>
        {/* Opened by key, focus goes to the first field; else to the dialog, so no ring sits on its ✕. */}
        <Dialog.Popup
          className={`sheet${className ? ` ${className}` : ""}`}
          data-eid={eid}
          ref={popup}
          initialFocus={initialFocus ?? ((type) => type === "keyboard" || popup.current)}
          render={(props) => <Float {...props} corner="--r-glass-dialog" drag />}
        >
          <Head title={title} eid={`${eid}.close`} />
          <Tabs.Root className="sh-root" orientation={rail ? "vertical" : "horizontal"} value={tab} onValueChange={(next: T) => onTab(next)}>
            {!rail && heads}
            <div className="sh-main">
              {rail && heads}
              <div className="sh-body">
                {tabs.map((one) => (
                  <Tabs.Panel key={one.id} value={one.id} keepMounted tabIndex={-1} className="sh-panel" data-tab={one.id} data-on={one.id === tab} inert={one.id !== tab}>
                    {one.body}
                  </Tabs.Panel>
                ))}
              </div>
            </div>
          </Tabs.Root>
          <div className="sh-foot">
            {foot}
            <Dialog.Close className="sh-btn" data-eid={`${eid}.cancel`}>
              Cancel
            </Dialog.Close>
            <button type="button" className="sh-btn sh-ok" data-eid={`${eid}.ok`} disabled={!ready} onClick={onOk}>
              Ok
            </button>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** A chart dialog's ✕. */
export const Close = ({ eid, className = "dlg-x" }: { eid?: string; className?: string }) => (
  <Dialog.Close className={className} data-eid={eid} aria-label="Close">
    {/* The ✕ spans 15 px at a 1 px stroke: lucide's X spans half its box */}
    <X size={30} strokeWidth={1} absoluteStrokeWidth />
  </Dialog.Close>
);

/** A chart dialog's head: its title, then `children`, then the ✕. A worded title cut by its ellipsis (a script's name
 *  runs long) is its own tip, under it. */
export const Head = ({ title, eid, className = "dlg-head", children }: { title: ReactNode; eid?: string; className?: string; children?: ReactNode }) => (
  <div className={className} data-drag>
    <Dialog.Title className="dlg-t" data-tip={typeof title === "string" ? title : undefined} data-tip-cut data-tip-side="bottom">
      {title}
    </Dialog.Title>
    {children}
    <Close eid={eid} />
  </div>
);

/** A group's title over its rows. */
export const Section = ({ name }: { name: string }) => (
  <div className="sh-sec">
    <span>{name}</span>
  </div>
);

/** A label and its controls on one row; with no label the controls take the row; `nest` sets it under the row above, as a child row. */
export function Row({ label, children, nest }: { label?: ReactNode; children?: ReactNode; nest?: boolean }) {
  return label === undefined ? (
    <div className={nest ? "sh-c sh-wide sh-nest" : "sh-c sh-wide"}>{children}</div>
  ) : (
    <>
      <div className={nest ? "sh-l sh-nest" : "sh-l"}>{typeof label === "string" ? <span>{label}</span> : label}</div>
      <div className="sh-c">{children}</div>
    </>
  );
}

/** A row's description under it, a grey line. */
export const Note = ({ children, nest }: { children: ReactNode; nest?: boolean }) => <div className={nest ? "sh-note sh-nest" : "sh-note"}>{children}</div>;

/** The tooltip mark, its words on hover: the ⓘ of an input's own tooltip, or the "?" disc of its chrome (never dimmed with a disabled row). */
export const Tip = ({ words, glyph }: { words: string; glyph: "info" | "?" }) =>
  glyph === "?" ? (
    <i className="sh-help" role="img" aria-label={words} data-tip={words}>
      ?
    </i>
  ) : (
    <i className="sh-info" role="img" aria-label={words} data-tip={words}>
      <Info size={16} strokeWidth={1.5} />
    </i>
  );

/** A checkbox; `tip` adds an ⓘ after its words and `help` its "?" disc; `title` says why it is disabled. */
export function Check({ label, on, onChange, disabled, tip, help, title }: { label: string; on: boolean; onChange: (on: boolean) => void; disabled?: boolean; tip?: string; help?: string; title?: string }) {
  return (
    <label className="sh-check" data-disabled={disabled || undefined} data-tip={title}>
      <input type="checkbox" className="sh-box" checked={on} disabled={disabled} onChange={(event) => onChange(event.target.checked)} />
      <span>{label}</span>
      {tip && <Tip words={tip} glyph="info" />}
      {help && <Tip words={help} glyph="?" />}
    </label>
  );
}

/** A one-of-N pick: the current one's words on the button, the rest in its menu. */
export function Choice<T extends string>({
  label,
  value,
  options,
  onChange,
  wide,
  narrow,
  disabled,
}: {
  label: string;
  value: T;
  options: { id: T; name: string }[];
  onChange: (value: T) => void;
  wide?: boolean;
  /** A 100 px select, a text's font size. */
  narrow?: boolean;
  disabled?: boolean;
}) {
  return (
    <Dropdown
      className={wide ? "sh-select wide" : narrow ? "sh-select narrow" : "sh-select"}
      label={label}
      disabled={disabled}
      value={value}
      face={options.find((one) => one.id === value)?.name ?? value}
      options={options.map((one) => ({ value: one.id, label: one.name }))}
      onValueChange={onChange}
    />
  );
}

const HUES = [0, 25, 45, 120, 165, 190, 215, 255, 285, 330];

/** `hsl` as `#rrggbb`. */
function hex(h: number, s: number, l: number): string {
  const a = (s / 100) * Math.min(l / 100, 1 - l / 100);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    const v = l / 100 - a * Math.max(-1, Math.min(k - 3, 9 - k, 1));
    return Math.round(v * 255)
      .toString(16)
      .padStart(2, "0");
  };
  return `#${f(0)}${f(8)}${f(4)}`;
}

/** The picker's grid: a grey ramp, the hues, then each hue's tints and shades. */
export const GRID: string[][] = [
  Array.from({ length: 10 }, (_, k) => hex(0, 0, 100 - k * 11)),
  HUES.map((h) => hex(h, 85, 55)),
  ...[88, 78, 68, 42, 32, 22].map((l) => HUES.map((h) => hex(h, 70, l))),
];

const LINES: { id: LineStyle; name: string }[] = [
  { id: "solid", name: "Solid" },
  { id: "dashed", name: "Dashed" },
  { id: "dotted", name: "Dotted" },
];

/**
 * The colour picker, the floating bar's and the dialogs': the grid's
 * greys and hues over its tints and shades, `+` for a `#rrggbb` of one's own,
 * and with `onOpacity` its Opacity track and percent, each posted on release.
 */
export function Picker({ label, color, onChange, opacity, onOpacity }: { label: string; color: string; onChange: (color: string) => void; opacity?: number; onOpacity?: (opacity: number) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  const [pct, setPct] = useState<string | null>(null);
  const valid = (word: string) => /^#[0-9a-f]{6}$/i.test(word);
  const shown = pct ?? String(Math.round((opacity ?? 1) * 100));
  const commit = () => {
    const n = Number(shown);
    if (onOpacity && Number.isFinite(n)) onOpacity(Math.min(100, Math.max(0, Math.round(n))) / 100);
    setPct(null);
  };
  const block = (rows: string[][]) => (
    <div className="pk-block">
      {rows.map((row) => (
        <div key={row[0]} className="pk-row">
          {row.map((one) => (
            <button key={one} type="button" className="pk-sw" aria-label={one} aria-pressed={one === color.toLowerCase()} style={{ backgroundColor: one }} onClick={() => onChange(one)} />
          ))}
        </div>
      ))}
    </div>
  );
  return (
    <>
      {block(GRID.slice(0, 2))}
      {block(GRID.slice(2))}
      <i className="pk-sep" />
      <div className="pk-block">
        <div className="pk-row">
          <button type="button" className="pk-add" aria-label="Add custom color" data-tip="Add custom color" onClick={() => setTyped(typed ?? color)}>
            <Plus size={16} strokeWidth={1.75} />
          </button>
        </div>
      </div>
      {typed !== null && (
        <input
          className="sh-hex"
          aria-label={`${label} #rrggbb`}
          spellCheck={false}
          autoFocus
          value={typed}
          data-bad={!valid(typed)}
          onChange={(event) => {
            const word = event.target.value.trim();
            setTyped(word);
            if (valid(word)) onChange(word.toLowerCase());
          }}
        />
      )}
      {onOpacity && (
        <>
          <div className="pk-title">Opacity</div>
          <div className="pk-op">
            <input
              type="range"
              className="pk-slider"
              aria-label={`${label} opacity`}
              min={0}
              max={100}
              value={shown}
              style={{ color }}
              onChange={(event) => setPct(event.target.value)}
              onPointerUp={commit}
              onKeyUp={commit}
            />
            <label className="pk-pct">
              <input
                aria-label={`${label} opacity percent`}
                inputMode="numeric"
                value={shown}
                onChange={(event) => setPct(event.target.value.replace(/\D/g, ""))}
                onBlur={commit}
                onKeyDown={(event) => enter(event) && commit()}
              />
              <span>%</span>
            </label>
          </div>
        </>
      )}
    </>
  );
}

/**
 * A colour well opening the picker; with `line`, the line styles under it and
 * a preview on the well. Without `onChange`, no chip and no picker: the line
 * alone (a colour the script computes).
 */
export function Swatch({
  label,
  color,
  onChange,
  opacity,
  onOpacity,
  line,
  onLine,
  lined,
  thickness,
  onThickness,
}: {
  label: string;
  color: string;
  onChange?: (color: string) => void;
  opacity?: number;
  onOpacity?: (opacity: number) => void;
  line?: LineStyle;
  onLine?: (line: LineStyle) => void;
  /** The wide well with a line beside the chip, for a plot. */
  lined?: boolean;
  /** A border's thickness, 1 to 4, picked under the grid (a callout's Border). */
  thickness?: number;
  onThickness?: (thickness: number) => void;
}) {
  return (
    <Popover.Root>
      <PopoverTrigger className={line || lined ? "sh-swatch lined" : "sh-swatch"} aria-label={label} data-tip={label}>
        {!onChange ? null : opacity !== undefined && opacity < 1 ? (
          <i className="sh-chip" data-alpha style={{ ["--chip" as string]: `color-mix(in srgb, ${color} ${opacity * 100}%, transparent)` }} />
        ) : (
          <i className="sh-chip" style={{ background: color }} />
        )}
        {(line || lined) && <i className="sh-dash" data-style={line ?? "solid"} style={{ color, borderTopWidth: thickness }} />}
      </PopoverTrigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer over-sheet" side="bottom" align="start" sideOffset={4}>
          <Popover.Popup className="pk" render={(props) => <Float {...props} />} data-eid="sheet.picker">
            {onChange && <Picker label={label} color={color} onChange={onChange} opacity={opacity} onOpacity={onOpacity} />}
            {thickness !== undefined && onThickness && (
              <>
                <div className="pk-title">Thickness</div>
                <Segmented aria-label="Thickness" value={String(thickness)} options={[1, 2, 3, 4].map((px) => ({ value: String(px), label: `${px}px` }))} onValueChange={(next) => onThickness(Number(next))} />
              </>
            )}
            {line && onLine && (
              <Segmented aria-label="Line style" value={line} options={LINES.map((one) => ({ value: one.id, label: one.name }))} onValueChange={(next) => onLine(next as LineStyle)} />
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/**
 * A dialog title with a rename pencil: the pencil makes the title
 * an input, focused with its words selected; Enter or leaving keeps the name,
 * Escape reverts it and leaves the dialog open.
 */
export function Rename({ name, onName }: { name: string; onName: (name: string) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  const done = () => {
    if (typed?.trim()) onName(typed.trim());
    setTyped(null);
  };
  return typed === null ? (
    <>
      <span>{name}</span>
      <button type="button" className="sh-rename" data-eid="sheet.rename" aria-label="Rename" data-tip="Rename" onClick={() => setTyped(name)}>
        <Pencil size={18} strokeWidth={1.5} />
      </button>
    </>
  ) : (
    <input
      className="sh-title-in"
      aria-label="Name"
      autoFocus
      value={typed}
      onFocus={(event) => event.currentTarget.select()}
      onChange={(event) => setTyped(event.target.value)}
      onBlur={done}
      onKeyDown={(event) => {
        if (enter(event)) done();
        if (event.key !== "Escape") return;
        event.stopPropagation();
        event.preventDefault();
        setTyped(null);
      }}
    />
  );
}
