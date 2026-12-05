// The chart Settings, from a chart head's gear, the plot menu's
// Settings…, the axes' corner and their menus' More settings…: the rows the
// window draws by, each one honoured end to end. The draft previews on the
// chart at once (`preview`); Ok posts it in one `set_view`, one undo step, and
// Cancel, Escape or the close drop it. The time zone is the window's
// `ui/display_tz`, set on Ok. The Trading tab's rows are every chart's
// (`trade/settings.ts`) but Positions and orders and Execution marks, the
// chart's own; they preview and keep with the rest. Template's Save as… keeps
// the draft as a chart template (the plot menu's); Apply to all, with more than
// one chart in the layout, posts the draft to each of them and stays open, saying
// any chart's refusal; Cancel then puts back what each had before. The Sounds
// tab is Taji's own: every sound cue (`shell/cues.ts`), Filled being Trading's
// Execution sound, and the user's own sound files (`ui/sounds`); kept on Ok.
import { Menu } from "@base-ui/react/menu";
import { Play, Plus, Volume2, X } from "lucide-react";
import * as G from "@taji/kit/ui/glyphs";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Fragment, useEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import { invalidate, keep, read, setting, useDisplayTz, useNode, verb, ONE_CLICK_TIP, tradingSettings, type Alignment, type PnlUnit, type TradingSettings, setView } from "@taji/plugin";
import { setDisplayTz, keepTrading, previewTrading, sayRefused, TRADING, send, type Post } from "@taji/plugin/window";
import { heldSounds, SOUNDED, SOUNDS_KEY, WHO, type Cue, type CueSetting, type SoundsSettings, type Who } from "@taji/kit/shell/cues";
import { refusalLine } from "@taji/kit/trade/refusal";
import { offsetOf, zonesFor } from "@taji/kit/shell/zones";
import { lengthOf, playSound } from "@taji/kit/trade/sounds";
import { SOUNDS, type OwnSound } from "@taji/kit/trade/sounds/names";
import { chartTemplateOf, safe, useChartTemplates, writeChartTemplates } from "./chartTemplates";
import { SaveTemplate } from "./Drawing";
import { kept as keptTemplate } from "./templates";
import type { LayoutNode, Node as LayoutTreeNode } from "@taji/kit/shell/layout";
import type { Style } from "@taji/kit/shell/tbglyphs";
import { boxPickOf, STYLES } from "./marks";
import { useDividends } from "./data";
import { Check, Choice, type DialogTab, type LineStyle, Note, Row, Section, SettingsShell, Swatch } from "@taji/kit/chart/Sheet";
import { DEFAULTS, preview } from "./settings";
import type { ChartSettings as Settings, Shown } from "@taji/kit/chart/view";
import Float from "@taji/kit/ui/Float";
import { Updown } from "@taji/kit/ui/Select";
import type { SettingsTab } from "@taji/kit/chart/view";
import { keyLabel, useKeymap } from "@taji/kit/shell/keymap";

/** The Sounds tab's sections: each cue under the words a person reads it by. */
const CUE_ROWS: {
  section: string;
  rows: [Exclude<Cue, "filled">, string][];
}[] = [
  {
    section: "Orders",
    rows: [
      ["partial", "Partially filled"],
      ["cancelled", "Cancelled"],
      ["rejected", "Rejected"],
      ["placed", "Placed"],
      ["modified", "Modified"],
    ],
  },
  {
    section: "Held stops and targets",
    rows: [
      ["exit_fired", "Stop or target sent"],
      ["exit_failed", "Stop or target failed"],
    ],
  },
  {
    section: "Halts",
    rows: [
      ["plugin", "Plugin alert"],
      ["trading_halted", "Trading halted"],
    ],
  },
  {
    section: "Connections",
    rows: [
      ["feed_lost", "Data feed lost"],
      ["feed_restored", "Data feed back"],
      ["broker_lost", "Broker lost"],
      ["broker_restored", "Broker back"],
      ["taji_stopped", "Taji stopped"],
    ],
  },
];
/** Who acted, and the line under each: halts and connections play whoever caused them. */
const WHO_WORDS: Record<Who, [string, string]> = {
  you: ["You", "Plays sounds for orders you place yourself"],
  agent: ["Your agent", "Plays sounds for orders your agent places through Taji"],
  seat: ["Automations", "Plays sounds for orders your automations place"],
  exit: ["Taji", "Plays sounds for stops and targets Taji holds and sends for you"],
};
/** An own sound's file and length at most: a cue is short, and the kernel refuses a bigger file too. */
const OWN_BYTES = 1 << 20;
const OWN_SECONDS = 5;

let asked: { chart: string; tab: SettingsTab } | null = null;
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));

/** Opens `chart`'s Settings on `tab`. */
export function openSettings(chart: string, tab: SettingsTab = "symbol"): void {
  asked = { chart, tab };
  listeners.forEach((one) => one());
}

const SHOWN: { id: Shown; name: string }[] = [
  { id: "hover", name: "Visible on mouse over" },
  { id: "always", name: "Always visible" },
  { id: "never", name: "Hidden" },
];
/** A price's label and line as one pick. */
const LABELLED = [
  { id: "both", name: "Value, line" },
  { id: "value", name: "Value" },
  { id: "line", name: "Line" },
  { id: "none", name: "Hidden" },
] as const;
type Labelled = (typeof LABELLED)[number]["id"];
const labelled = (value: boolean, line: boolean): Labelled => (value && line ? "both" : value ? "value" : line ? "line" : "none");

/** The Precision menu stops at 15 decimals (`taji-pane-layout` `MAX_PRECISION`). */
const MAX_PRECISION = 15;
/** The Precision menu, its decimals; its fractions (1/2 to 1/320) are left out. */
const PRECISION = [
  { id: "default", name: "Default" },
  { id: "0", name: "Integer" },
  ...Array.from({ length: MAX_PRECISION }, (_, k) => ({ id: String(k + 1), name: `${k + 1} decimal${k === 0 ? "" : "s"}` })),
];

const PNL: { id: PnlUnit; name: string }[] = [
  { id: "percent", name: "%" },
  { id: "money", name: "Money" },
  { id: "ticks", name: "Ticks" },
];
const ALIGN: { id: Alignment; name: string }[] = [
  { id: "left", name: "Left" },
  { id: "center", name: "Center" },
  { id: "right", name: "Right" },
];

/** `zone`'s offset now and its name: `(UTC-4) New York`. */
export function zoneName(zone: string, name: string, at = new Date()): string {
  return `(${offsetOf(zone, at)}) ${name}`;
}

const treePanes = (node: LayoutTreeNode): number[] =>
  "stack" in node ? node.stack.panes : [...treePanes(node.split.a), ...treePanes(node.split.b)];

/** The layout's chart panes, as `desk/<id>/chart/<pane>` paths beside `chart`'s. */
export function layoutCharts(chart: string, layout: LayoutNode | undefined): string[] {
  const tree = layout?.layout.kind === "tree" ? layout.layout.value : null;
  const desk = chart.replace(/\/chart\/\d+$/, "");
  const charts = new Set(layout?.panes.filter((pane) => pane.kind === "chart").map((pane) => pane.paneId));
  return (tree ? treePanes(tree.root) : []).filter((id) => charts.has(id)).map((id) => `${desk}/chart/${id}`);
}

/** Apply to all's posts: the draft's rows a template keeps (never orders, executions or alert lines) and the axis's side, on each chart. */
export const applyAllPosts = (charts: string[], draft: Settings, axis: "right" | "left"): Post[] =>
  charts.map((one) => setView(one, { settings: safe(draft), axis }));

type Answer = { status: number; body: unknown };
type ViewOf = { settings?: Partial<Settings>; axis?: "right" | "left" };

/** Apply to all: each chart's view read, then its post; an applied chart's undo (its view before the first apply) kept in
 *  `was`; every refused chart's words, `Chart 4: 400 · …`, else null. */
export async function applyAll(
  charts: string[],
  draft: Settings,
  axis: "right" | "left",
  was: Map<string, Post>,
  io: { read: (path: string) => Promise<unknown>; send: (post: Post) => Promise<Answer> } = { read, send },
): Promise<string | null> {
  const before = await Promise.all(charts.map((one) => (was.has(one) ? null : (io.read(`${one}/view`) as Promise<ViewOf>).catch(() => null))));
  const answers = await Promise.all(applyAllPosts(charts, draft, axis).map(io.send));
  const refused: string[] = [];
  answers.forEach((answer, n) => {
    const one = charts[n]!;
    if (answer.status !== 200) {
      refused.push(`Chart ${one.split("/").pop()}: ${refusalLine(answer.status, answer.body)}`);
      return;
    }
    const view = before[n];
    if (view) was.set(one, setView(one, { settings: safe({ ...DEFAULTS, ...view.settings }), axis: view.axis ?? "right" }));
  });
  return refused.length ? refused.join("; ") : null;
}

/** Cancel after Apply to all: each applied chart's undo posted and dropped from `was`; the refusals' words, else null. */
export async function undoAll(was: Map<string, Post>, post: (path: string, body: unknown) => Promise<Answer> = verb): Promise<string | null> {
  const undo = [...was.values()];
  was.clear();
  const answers = await Promise.all(undo.map((one) => post(one.path, one.body)));
  const refused = answers.flatMap((answer) => (answer.status === 200 ? [] : [refusalLine(answer.status, answer.body)]));
  return refused.length ? refused.join("; ") : null;
}

/** The box the dialog holds for a set box: the kernel's `box_size`, the typed box snapped to the tick; null for the ATR's. */
export function keptBox(view: { box?: number | null; box_size?: string | null } | undefined): number | null {
  if (view?.box == null) return null;
  return view.box_size == null ? view.box : Number(view.box_size);
}

/** The ladder field's words when each is an interval as the kernel spells it (`5m`, `1h`, `D`, `2W`; not `60m` or `1D`), else null. */
export function ladderWords(text: string): string[] | null {
  const words = text.split(/[\s,]+/).filter(Boolean);
  const spelt = (word: string) => /^([1-9]\d*[mh]|([2-9]|[1-9]\d+)?[DWM]|Y)$/.test(word) && !(word.endsWith("m") && Number(word.slice(0, -1)) % 60 === 0);
  return words.length > 0 && words.every(spelt) ? words : null;
}

/** The keys `draft` changes from `kept`: what `set_view {settings}` patches. */
export function patchOf(kept: Settings, draft: Settings): Partial<Settings> {
  return Object.fromEntries(Object.entries(draft).filter(([key, value]) => kept[key as keyof Settings] !== value)) as Partial<Settings>;
}

export default function ChartSettings() {
  useKeymap();
  const wanted = useSyncExternalStore(subscribe, () => asked);
  const chart = wanted?.chart || null;
  const view = useNode<{ settings?: Partial<Settings>; axis?: "right" | "left"; style?: Style; box?: number | null; box_size?: string | null }>(chart ? `${chart}/view` : null).data;
  const style = view?.style ?? "candles";
  const kept: Settings = { ...DEFAULTS, ...view?.settings };
  const zone = useDisplayTz();
  const [draft, setDraft] = useState(kept);
  /** The ladder as typed: the draft takes it once every word is an interval. */
  const [ladder, setLadder] = useState(kept.auto_ladder.join(", "));
  const [side, setSide] = useState(view?.axis ?? "right");
  const [box, setBox] = useState<number | null>(keptBox(view));
  const [zoneDraft, setZoneDraft] = useState(zone);
  const dividends = useDividends(chart);
  const [adjust, setAdjust] = useState(dividends?.value ?? false);
  const [tab, setTab] = useState<SettingsTab>("symbol");
  const [trading, setTrading] = useState<TradingSettings>(tradingSettings);
  const own = useNode<OwnSound[]>("ui/sounds").data ?? [];
  const busy = useNode<{ running: string[] }>("busy").data?.running ?? [];
  const [sounds, setSounds] = useState<SoundsSettings>(() => heldSounds(setting<unknown>(SOUNDS_KEY, null), own));
  /** An own sound refused (too big, the kernel's words), said beside Add sound…. */
  const [ownSaid, setOwnSaid] = useState<string | null>(null);
  /** The Sounds row whose sound is playing now: its play button is lit until it ends. */
  const [playing, setPlaying] = useState<string | null>(null);
  const [naming, setNaming] = useState(false);
  /** A refusal of Apply to all's or of its undo, said in the foot. */
  const [said, say] = useSaid();
  /** What Cancel puts back on each chart Apply to all reached. */
  const [applied] = useState(() => new Map<string, Post>());
  const templates = useChartTemplates();
  const layout = useNode<LayoutNode>(chart ? `${chart.replace(/\/chart\/\d+$/, "")}/layout` : null).data;
  const charts = chart ? layoutCharts(chart, layout) : [];
  // Built as the dialog opens: `zonesFor` is dozens of `Intl` formatters, and the closed dialog renders with the chart's bar.
  const zones = useMemo(() => (chart ? zonesFor(Intl.DateTimeFormat().resolvedOptions().timeZone).map((one) => ({ id: one.id, name: zoneName(one.id, one.name) })) : []), [chart]);
  useEffect(() => {
    if (!wanted?.chart) return;
    setDraft(kept);
    setLadder(kept.auto_ladder.join(", "));
    setTrading(tradingSettings());
    setSounds(heldSounds(setting<unknown>(SOUNDS_KEY, null), own));
    setOwnSaid(null);
    setSide(view?.axis ?? "right");
    setBox(keptBox(view));
    setZoneDraft(zone);
    say(null);
    applied.clear();
    setAdjust(dividends?.value ?? false);
    setTab(wanted.tab);
  }, [wanted]);

  const set = <K extends keyof Settings>(key: K, value: Settings[K]) => {
    const next = { ...draft, [key]: value };
    setDraft(next);
    if (chart) preview(chart, next);
  };
  const trade = <K extends keyof TradingSettings>(key: K, value: TradingSettings[K]) => {
    const next = { ...trading, [key]: value };
    setTrading(next);
    previewTrading(next);
  };
  const close = () => {
    if (chart) preview(chart, null);
    previewTrading(null);
    asked = null;
    listeners.forEach((one) => one());
  };
  /** Cancel, Escape or the close: after Apply to all, each chart it reached is put back first; a refused one is said
   *  and the dialog stays, the next Cancel closing it. */
  const drop = async () => {
    if (!applied.size) return close();
    const refused = await undoAll(applied);
    await Promise.all(charts.map((one) => invalidate(`${one}/view`)));
    if (refused) return say(refused);
    close();
  };
  /** Ok closes at once, the chart wearing what it set; a refusal is said on the focused pane's note. */
  const ok = () => {
    if (!chart) return;
    const patch = patchOf(kept, draft);
    const axis = side !== (view?.axis ?? "right") ? side : undefined;
    // The box as typed: the kernel snaps it to the tick (`view.box_size`), which the dialog shows back.
    const boxed = box !== keptBox(view);
    if (Object.keys(patch).length || axis || boxed) {
      const post = setView(chart, { ...(Object.keys(patch).length ? { settings: patch } : {}), ...(axis ? { axis } : {}), ...(boxed ? { box } : {}) });
      void send(post).then((answer) => answer.status !== 200 && sayRefused(answer.body));
    }
    if (zoneDraft !== zone) void setDisplayTz(zoneDraft);
    if (dividends && adjust !== dividends.value) dividends.set(adjust);
    keepTrading(trading);
    keep(SOUNDS_KEY, sounds);
    // Ok keeps what Apply to all posted.
    applied.clear();
    close();
  };
  const toAll = async () => {
    say(await applyAll(charts, draft, side, applied));
  };

  const picks = [...SOUNDS.map((id) => ({ id: id as string, name: id as string })), ...own.map((one) => ({ id: one.name, name: one.name }))];
  const cue = (key: Exclude<Cue, "filled">, patch: Partial<CueSetting>) =>
    setSounds({
      ...sounds,
      cues: { ...sounds.cues, [key]: { ...sounds.cues[key], ...patch } },
    });
  /** `sound` played for the row `key`, lit while it plays. */
  const listen = (key: string, sound: string, volume: number) => {
    setPlaying(key);
    void playSound(sound, volume, own).finally(() => setPlaying((now) => (now === key ? null : now)));
  };
  /** A sound's preview, beside its pick. */
  const hear = (key: string, label: string, sound: string, volume: number) => (
    <button type="button" className="sh-play" aria-label={`Play ${label}'s sound`} data-tip="Play" data-playing={playing === key || undefined} onClick={() => listen(key, sound, volume)}>
      <Play size={14} strokeWidth={1.75} />
    </button>
  );
  /** One cue's row: its tick, its sound (played as it is picked) and its preview. */
  const cueRow = (key: Exclude<Cue, "filled">, label: string) => (
    <Row key={key} label={<Check label={label} on={sounds.cues[key].on} disabled={!sounds.on} onChange={(on) => cue(key, { on })} />}>
      <span className="sh-pick">
        <Choice<string>
          label={label}
          value={sounds.cues[key].sound}
          options={picks}
          disabled={!sounds.on || !sounds.cues[key].on}
          onChange={(pick) => {
            cue(key, { sound: pick });
            listen(key, pick, sounds.volume / 100);
          }}
        />
        {hear(key, label, sounds.cues[key].sound, sounds.volume / 100)}
      </span>
    </Row>
  );
  const addOwn = async (file: File) => {
    if (file.size > OWN_BYTES) return setOwnSaid("Too big: a sound is 1 MB at most");
    const bytes = new Uint8Array(await file.arrayBuffer());
    const seconds = await lengthOf(bytes);
    if (seconds === null) return setOwnSaid("Not a sound Taji can play");
    if (seconds > OWN_SECONDS) return setOwnSaid(`Too long: ${seconds.toFixed(1)} s, and a sound is ${OWN_SECONDS} s at most`);
    let binary = "";
    for (const byte of bytes) binary += String.fromCharCode(byte);
    const answer = await verb("ui/sounds/add", {
      name: file.name.replace(/\.[^.]+$/, ""),
      file: file.name,
      base64: btoa(binary),
    });
    setOwnSaid(answer.status === 200 ? null : refusalLine(answer.status, answer.body));
    await invalidate("ui/sounds");
  };
  const removeOwn = async (name: string) => {
    const answer = await verb("ui/sounds/remove", { name });
    setOwnSaid(answer.status === 200 ? null : refusalLine(answer.status, answer.body));
    await invalidate("ui/sounds");
  };

  const check = (key: keyof Settings, label: string, tip?: string) => <Check label={label} on={draft[key] as boolean} tip={tip} onChange={(on) => set(key, on as never)} />;
  /** A Trading row of every chart's, greyed while `off` (its parent unticked). */
  const tick = (key: keyof TradingSettings, label: string, more: { tip?: string; off?: boolean } = {}) => (
    <Check label={label} on={trading[key] as boolean} tip={more.tip} disabled={more.off} onChange={(on) => trade(key, on as never)} />
  );
  const swatch = (key: keyof Settings, label: string, line?: keyof Settings) => (
    <Swatch
      label={label}
      color={draft[key] as string}
      onChange={(color) => set(key, color as never)}
      line={line ? (draft[line] as LineStyle) : undefined}
      onLine={line ? (style) => set(line, style as never) : undefined}
    />
  );
  const both = (value: "last_value" | "high_low_value" | "ext_value", line: "last_line" | "high_low_line" | "ext_line", label: string) => (
    <Choice<Labelled>
      label={label}
      wide
      value={labelled(draft[value], draft[line])}
      options={[...LABELLED]}
      onChange={(pick) => {
        const next = { ...draft, [value]: pick === "both" || pick === "value", [line]: pick === "both" || pick === "line" };
        setDraft(next);
        if (chart) preview(chart, next);
      }}
    />
  );

  const count = (key: "baseline_level" | "line_break_lines" | "pnf_reversal", label: string, min: number, max?: number) => (
    <input
      className="sh-num"
      type="number"
      aria-label={label}
      min={min}
      max={max}
      step={1}
      value={draft[key]}
      onChange={(event) => {
        const n = Math.round(Number(event.target.value));
        if (Number.isFinite(n) && n >= min && (max === undefined || n <= max)) set(key, n);
      }}
    />
  );
  /** An auto timeframe bar width, taken while the band stays as the kernel holds it: the narrowest at least 0.5, the widest over twice it. */
  const px = (key: "auto_min_px" | "auto_max_px", label: string) => (
    <input
      className="sh-num"
      type="number"
      aria-label={label}
      min={key === "auto_min_px" ? 0.5 : undefined}
      step={0.5}
      value={draft[key]}
      disabled={!draft.auto_timeframe}
      onChange={(event) => {
        const n = Number(event.target.value);
        const [lo, hi] = key === "auto_min_px" ? [n, draft.auto_max_px] : [draft.auto_min_px, n];
        if (Number.isFinite(n) && lo >= 0.5 && hi > 2 * lo) set(key, n);
      }}
    />
  );
  const candleRows = (
    <>
      <Row label={check("body", "Body")}>
        {swatch("body_up", "Body up")}
        {swatch("body_down", "Body down")}
      </Row>
      <Row label={check("border", "Borders")}>
        {swatch("border_up", "Borders up")}
        {swatch("border_down", "Borders down")}
      </Row>
      <Row label={check("wick", "Wick")}>
        {swatch("wick_up", "Wick up")}
        {swatch("wick_down", "Wick down")}
      </Row>
    </>
  );
  const brickRows = (
    <>
      <Row label="Up bars">{swatch("brick_up", "Up bars")}</Row>
      <Row label="Down bars">{swatch("brick_down", "Down bars")}</Row>
    </>
  );
  /** Renko's, Kagi's and point & figure's box: the ATR(14), a size of the user's, or a percent of the last price. */
  const pick = boxPickOf(box, draft.box_percent);
  const boxRows = (
    <>
      <Row label="Box size assignment method">
        <Choice
          label="Box size assignment method"
          value={pick}
          options={[
            { id: "atr", name: "ATR" },
            { id: "traditional", name: "Traditional" },
            { id: "percentage", name: "Percentage LTP" },
          ]}
          onChange={(pick) => {
            // The Traditional box starts at 1.
            setBox(pick === "traditional" ? (keptBox(view) ?? 1) : null);
            set("box_percent", pick === "percentage" ? (draft.box_percent ?? 1) : null);
          }}
        />
      </Row>
      {pick === "percentage" ? (
        <Row label="Percentage">
          <input
            className="sh-num"
            type="number"
            aria-label="Percentage"
            min={0}
            max={100}
            step="any"
            value={draft.box_percent ?? 1}
            onChange={(event) => {
              const n = Number(event.target.value);
              if (n > 0 && n <= 100) set("box_percent", n);
            }}
          />
          <span>%</span>
        </Row>
      ) : pick === "atr" ? (
        <Row label="ATR length">
          <input className="sh-num" type="number" aria-label="ATR length" value={14} disabled data-tip="Taji's ATR box is 14 bars" />
        </Row>
      ) : (
        <Row label="Box size">
          <input
            className="sh-num"
            type="number"
            aria-label="Box size"
            min={0}
            step="any"
            value={box ?? 1}
            onChange={(event) => {
              const n = Number(event.target.value);
              if (n > 0) setBox(n);
            }}
          />
        </Row>
      )}
    </>
  );
  /** The Symbol tab's first section: the rows for the pane's style. */
  const styleRows: Record<Style, ReactNode> = {
    candles: (
      <>
        <Row>{check("prev_close_colors", "Color bars based on previous close")}</Row>
        {candleRows}
      </>
    ),
    heikin: (
      <>
        <Row>{check("prev_close_colors", "Color bars based on previous close")}</Row>
        {candleRows}
      </>
    ),
    hollow_candles: candleRows,
    volume_candles: (
      <>
        <Row>{check("prev_close_colors", "Color bars based on previous close")}</Row>
        {candleRows}
      </>
    ),
    bars: (
      <>
        <Row>{check("prev_close_colors", "Color bars based on previous close")}</Row>
        <Row>{check("hlc_bars", "HLC bars")}</Row>
        <Row label="Up color">{swatch("bar_up", "Up color")}</Row>
        <Row label="Down color">{swatch("bar_down", "Down color")}</Row>
      </>
    ),
    line: <Row label="Line">{swatch("line_color", "Line")}</Row>,
    line_markers: <Row label="Line">{swatch("line_color", "Line")}</Row>,
    step_line: <Row label="Line">{swatch("line_color", "Line")}</Row>,
    area: <Row label="Line">{swatch("area_line", "Line")}</Row>,
    hlc_area: (
      <>
        <Row label="High line">{swatch("hlc_high", "High line")}</Row>
        <Row label="Low line">{swatch("hlc_low", "Low line")}</Row>
        <Row label="Close line">{swatch("hlc_close", "Close line")}</Row>
      </>
    ),
    baseline: (
      <>
        <Row label="Top line">{swatch("baseline_top", "Top line")}</Row>
        <Row label="Bottom line">{swatch("baseline_bottom", "Bottom line")}</Row>
        <Row label="Base level">
          {count("baseline_level", "Base level", 0, 100)}
          <span>%</span>
        </Row>
      </>
    ),
    columns: (
      <>
        <Row>{check("column_prev_close", "Color bars based on previous close")}</Row>
        <Row label="Up color">{swatch("column_up", "Up color")}</Row>
        <Row label="Down color">{swatch("column_down", "Down color")}</Row>
      </>
    ),
    high_low: <Row label="Body">{swatch("high_low_color", "Body")}</Row>,
    renko: (
      <>
        {brickRows}
        {boxRows}
      </>
    ),
    line_break: (
      <>
        {brickRows}
        <Row label="Number of line">{count("line_break_lines", "Number of line", 1, 255)}</Row>
      </>
    ),
    kagi: (
      <>
        {brickRows}
        {boxRows}
      </>
    ),
    point_figure: (
      <>
        {brickRows}
        {boxRows}
        <Row label="Reversal amount">{count("pnf_reversal", "Reversal amount", 1, 255)}</Row>
        <Row>{check("pnf_one_step_back", "One step back building", "At a reversal amount of 1, a one-figure column takes the turn's figure")}</Row>
      </>
    ),
    range: brickRows,
  };

  const tabs: DialogTab<SettingsTab>[] = [
    {
      id: "symbol",
      name: "Symbol",
      icon: <G.Candles />,
      body: (
        <>
          <Section name={STYLES.find((one) => one.id === style)!.name} />
          {styleRows[style]}
          <Section name="Data modification" />
          {dividends && (
            <Row>
              <Check label="Adjust data for dividends" on={adjust} onChange={setAdjust} disabled={dividends.why !== null} help={dividends.note} title={dividends.why ?? undefined} />
            </Row>
          )}
          <Row label="Precision">
            <Choice
              label="Precision"
              value={draft.precision === null ? "default" : String(draft.precision)}
              options={PRECISION}
              onChange={(pick) => set("precision", pick === "default" ? null : Number(pick))}
            />
          </Row>
          <Row label="Timezone">
            <Choice
              label="Timezone"
              value={zoneDraft}
              options={zones}
              onChange={setZoneDraft}
            />
          </Row>
        </>
      ),
    },
    {
      id: "status",
      name: "Status line",
      icon: <G.StatusLines />,
      body: (
        <>
          <Section name="Instrument" />
          <Row>{check("logo", "Logo")}</Row>
          <Row label={check("title", "Title")}>
            <Choice
              label="Title"
              value={draft.title_source}
              options={[
                { id: "description", name: "Name" },
                { id: "ticker", name: "Symbol" },
              ]}
              onChange={(source) => set("title_source", source)}
            />
          </Row>
          <Row>{check("ohlc", "Chart values")}</Row>
          <Row>{check("bar_change", "Bar change values")}</Row>
          <Row>{check("volume", "Volume")}</Row>
          <Row>{check("day_change", "Last day change values")}</Row>
          <Section name="Indicators" />
          <Row>{check("indicator_titles", "Titles")}</Row>
          <Row>{check("indicator_inputs", "Inputs")}</Row>
          <Row>{check("indicator_values", "Values")}</Row>
        </>
      ),
    },
    {
      id: "scales",
      name: "Scales and lines",
      icon: <G.Axes />,
      body: (
        <>
          <Section name="Price scale" />
          <Row label="Scale modes (A and L)">
            <Choice label="Scale modes (A and L)" wide value={draft.scale_modes} options={SHOWN} onChange={(shown) => set("scale_modes", shown)} />
          </Row>
          <Row label="Scales placement">
            <Choice
              label="Scales placement"
              value={side}
              options={[
                { id: "left", name: "Left" },
                { id: "right", name: "Right" },
              ]}
              onChange={setSide}
            />
          </Row>
          <Section name="Price labels & lines" />
          <Row>{check("plus_button", "Plus button")}</Row>
          <Row>{check("countdown", "Countdown to bar close")}</Row>
          <Row label="Symbol">{both("last_value", "last_line", "Symbol")}</Row>
          <Row label="Pre/post/night market">{both("ext_value", "ext_line", "Pre/post/night market")}</Row>
          <Row label="High and low">{both("high_low_value", "high_low_line", "High and low")}</Row>
          <Section name="Time scale" />
          <Row>{check("day_of_week", "Day of week on labels")}</Row>
          <Section name="Auto timeframe" />
          <Row>{check("auto_timeframe", "Timeframe follows the zoom")}</Row>
          <Note>Zooming past the bar widths moves to the ladder's next timeframe. {keyLabel("autoTimeframe")} turns it on or off.</Note>
          <Row label="Bar width">
            {px("auto_min_px", "Narrowest bar")}
            <span>to</span>
            {px("auto_max_px", "Widest bar")}
            <span>px</span>
          </Row>
          <Row label="Ladder">
            <input
              className="sh-num sh-ladder"
              aria-label="Ladder"
              aria-invalid={!ladderWords(ladder) || undefined}
              value={ladder}
              disabled={!draft.auto_timeframe}
              onChange={(event) => {
                setLadder(event.target.value);
                const words = ladderWords(event.target.value);
                if (words) set("auto_ladder", words);
              }}
            />
          </Row>
        </>
      ),
    },
    {
      id: "canvas",
      name: "Canvas",
      icon: <G.Pencil />,
      body: (
        <>
          <Section name="Chart basic styles" />
          <Row label="Background">
            <Choice
              label="Background"
              value={draft.background_type}
              options={[
                { id: "solid", name: "Solid" },
                { id: "gradient", name: "Gradient" },
              ]}
              onChange={(type) => set("background_type", type)}
            />
            {draft.background_type === "gradient" && swatch("background_top", "Background top")}
            {swatch("background", draft.background_type === "gradient" ? "Background bottom" : "Background")}
          </Row>
          <Row label={check("grid_v", "Vertical grid lines")}>{swatch("grid_v_color", "Vertical grid lines", "grid_v_style")}</Row>
          <Row label={check("grid_h", "Horizontal grid lines")}>{swatch("grid_h_color", "Horizontal grid lines", "grid_h_style")}</Row>
          <Row label="Pane separators">{swatch("separator_color", "Pane separators")}</Row>
          <Row label="Crosshair">{swatch("crosshair_color", "Crosshair", "crosshair_style")}</Row>
          <Section name="Scales" />
          <Row label="Text">{swatch("scale_text", "Scales text")}</Row>
          <Section name="Buttons" />
          <Row label="Navigation">
            <Choice label="Navigation" wide value={draft.nav_buttons} options={SHOWN} onChange={(shown) => set("nav_buttons", shown)} />
          </Row>
        </>
      ),
    },
    {
      id: "trading",
      name: "Trading",
      icon: <G.Zigzag />,
      // The rows, words and order; Multiple exit levels and chart snapshots are left out.
      body: (
        <>
          <Section name="General" />
          <Row>{tick("one_click", "One-click trading", { tip: ONE_CLICK_TIP })}</Row>
          <Row label={tick("sound", "Execution sound")}>
            <span className="sh-vol">
              <Volume2 size={18} strokeWidth={1.5} />
              <input
                type="range"
                className="sh-range"
                aria-label="Execution sound volume"
                min={0}
                max={100}
                value={trading.sound_volume}
                disabled={!trading.sound}
                onChange={(event) => trade("sound_volume", Number(event.target.value))}
              />
            </span>
          </Row>
          <Row label={null}>
            <Choice<string>
              label="Execution sound"
              value={trading.sound_name}
              options={picks}
              disabled={!trading.sound}
              onChange={(pick) => {
                trade("sound_name", pick);
                playSound(pick, trading.sound_volume / 100, own);
              }}
            />
          </Row>
          <Row>{tick("rejections_only", "Show only rejection notifications")}</Row>
          <Section name="Appearance" />
          <Row>{check("orders", "Positions and orders", "Your positions and working orders on the chart")}</Row>
          <Row nest>{tick("reverse_button", "Reverse position button", { off: !draft.orders })}</Row>
          <Note nest>Adds the reverse button next to the open position on the chart</Note>
          <Row>{tick("project_market", "Project order for market orders")}</Row>
          <Note>Shows a project order on the chart before sending a market order</Note>
          <Row>{tick("pnl", "Profit and loss value", { tip: "The profit or loss on the position's and the brackets' lines" })}</Row>
          <Row nest label={tick("pnl_positions", "Positions", { off: !trading.pnl })}>
            <Choice<PnlUnit> label="Positions" value={trading.pnl_positions_unit} options={PNL} disabled={!trading.pnl || !trading.pnl_positions} onChange={(pick) => trade("pnl_positions_unit", pick)} />
          </Row>
          <Row nest label={tick("pnl_brackets", "Brackets", { off: !trading.pnl })}>
            <Choice<PnlUnit> label="Brackets" value={trading.pnl_brackets_unit} options={PNL} disabled={!trading.pnl || !trading.pnl_brackets} onChange={(pick) => trade("pnl_brackets_unit", pick)} />
          </Row>
          <Row>{check("executions", "Execution marks", "An arrow at each fill's bar")}</Row>
          <Row nest>{tick("execution_labels", "Execution labels", { off: !draft.executions })}</Row>
          <Row>{tick("extended_lines", "Extended price lines across the entire chart width")}</Row>
          <Row label="Order and position alignment">
            <Choice<Alignment> label="Order and position alignment" value={trading.alignment} options={ALIGN} onChange={(pick) => trade("alignment", pick)} />
          </Row>
        </>
      ),
    },
    {
      id: "alerts",
      name: "Alerts",
      icon: <G.AlarmClock />,
      body: (
        <>
          <Section name="Chart line visibility" />
          <Row label={check("alert_lines", "Alert lines")}>{swatch("alert_color", "Alert lines")}</Row>
          <Row>{check("alert_active_only", "Only active alerts")}</Row>
          <Section name="Notifications" />
          <Row label={check("alert_sound", "Alert volume")}>
            <input
              type="range"
              className="sh-range"
              aria-label="Alert volume"
              min={0}
              max={100}
              value={draft.alert_volume}
              disabled={!draft.alert_sound}
              onChange={(event) => set("alert_volume", Number(event.target.value))}
            />
          </Row>
          <Row>{check("alert_hide_toasts", "Automatically hide toasts")}</Row>
        </>
      ),
    },
    {
      id: "events",
      name: "Events",
      icon: <G.Calendar />,
      body: (
        <>
          <Section name="Events" />
          <Row>{check("events_dividends", "Dividends")}</Row>
          <Row>{check("events_splits", "Splits")}</Row>
          <Row>{check("events_earnings", "Earnings")}</Row>
          <Row nest>
            <Check
              label="Earnings breaks"
              on={draft.events_earnings_breaks}
              disabled
              title="Earnings breaks aren't drawn yet"
              onChange={(on) => set("events_earnings_breaks", on)}
            />
          </Row>
          <Row>{check("events_news", "Latest news")}</Row>
          <Row>{check("events_insiders", "Insider trades")}</Row>
          <Row>{check("events_filings", "SEC filings")}</Row>
          <Row>{check("session_breaks", "Session breaks")}</Row>
        </>
      ),
    },
    {
      id: "sounds",
      name: "Sounds",
      icon: <G.Speaker />,
      body: (
        <>
          <Section name="Sound cues" />
          <Row label={<Check label="Sound cues" on={sounds.on} onChange={(on) => setSounds({ ...sounds, on })} />}>
            <span className="sh-vol">
              <Volume2 size={18} strokeWidth={1.5} />
              <input
                type="range"
                className="sh-range"
                aria-label="Sound cues volume"
                min={0}
                max={100}
                value={sounds.volume}
                disabled={!sounds.on}
                onChange={(event) => setSounds({ ...sounds, volume: Number(event.target.value) })}
              />
            </span>
          </Row>
          <Note>Heard while Taji runs, with its window open or closed</Note>
          <Section name="Play for" />
          {WHO.filter((who) => who !== "seat" || busy.length > 0).map((who) => (
            <Fragment key={who}>
              <Row>
                <Check label={WHO_WORDS[who][0]} on={sounds.who[who]} disabled={!sounds.on} onChange={(on) => setSounds({ ...sounds, who: { ...sounds.who, [who]: on } })} />
              </Row>
              <Note>{WHO_WORDS[who][1]}</Note>
            </Fragment>
          ))}
          {CUE_ROWS.map(({ section, rows }) => (
            <Fragment key={section}>
              <Section name={section} />
              {section === "Orders" && (
                <>
                  <Row label={<Check label="Filled" on={trading.sound} disabled={!sounds.on} onChange={(on) => trade("sound", on)} />}>
                    <span className="sh-pick">
                      <Choice<string>
                        label="Filled"
                        value={trading.sound_name}
                        options={picks}
                        disabled={!sounds.on || !trading.sound}
                        onChange={(pick) => {
                          trade("sound_name", pick);
                          listen("filled", pick, trading.sound_volume / 100);
                        }}
                      />
                      {hear("filled", "Filled", trading.sound_name, trading.sound_volume / 100)}
                    </span>
                  </Row>
                </>
              )}
              {rows.map(([key, label]) => cueRow(key, label))}
            </Fragment>
          ))}
          <Section name="Your sounds" />
          {own.map((one) => (
            <Row key={one.name} label={one.name}>
              <span className="sh-own">
                <button
                  type="button"
                  className="sh-btn"
                  data-eid="chart.settings.sounds.play"
                  data-playing={playing === `own:${one.name}` || undefined}
                  onClick={() => listen(`own:${one.name}`, one.name, sounds.volume / 100)}
                >
                  <Play size={14} strokeWidth={1.75} />
                  Play
                </button>
                <button type="button" className="sh-btn" data-eid="chart.settings.sounds.remove" onClick={() => void removeOwn(one.name)}>
                  <X size={14} strokeWidth={1.75} />
                  Remove
                </button>
              </span>
            </Row>
          ))}
          <Row>
            <span className="sh-own">
              <button type="button" className="sh-btn sh-add" data-eid="chart.settings.sounds.add" onClick={(event) => event.target instanceof HTMLInputElement || event.currentTarget.querySelector("input")?.click()}>
                <Plus size={14} strokeWidth={1.75} />
                Add sound…
                <input
                  type="file"
                  accept="audio/wav,audio/mpeg,audio/ogg,.wav,.mp3,.ogg"
                  hidden
                  onChange={(event) => {
                    const file = event.target.files?.[0];
                    event.target.value = "";
                    if (file) void addOwn(file);
                  }}
                />
              </button>
              <span className="sh-hint" role={ownSaid ? "status" : undefined}>
                {ownSaid ?? `WAV, MP3 or OGG, up to 1 MB and ${OWN_SECONDS} seconds`}
              </span>
            </span>
          </Row>
        </>
      ),
    },
  ];

  return (
    <SettingsShell
      open={!!chart}
      onOpenChange={(now) => !now && void drop()}
      eid="chart.settings"
      title="Settings"
      className="chart-settings"
      rail
      tabs={tabs}
      tab={tab}
      onTab={setTab}
      onOk={ok}
      foot={
        <>
          <Menu.Root>
            <Menu.Trigger className="select sh-left" data-eid="chart.settings.template">
              <span className="select-v">Template</span>
              <Updown />
            </Menu.Trigger>
            <Menu.Portal>
              <Menu.Positioner className="presets-layer over-sheet" side="top" align="start" sideOffset={4}>
                <Menu.Popup className="ctxmenu sh-menu" render={(props) => <Float {...props} />}>
                  <Menu.Item
                    className="ctx"
                    data-eid="chart.settings.defaults"
                    onClick={() => {
                      setDraft(DEFAULTS);
                      setSide("right");
                      if (chart) preview(chart, DEFAULTS);
                      setTrading(TRADING);
                      previewTrading(TRADING);
                      setSounds(SOUNDED);
                    }}
                  >
                    <span className="lb">Apply defaults</span>
                  </Menu.Item>
                  <Menu.Item className="ctx" data-eid="chart.settings.save" onClick={() => setNaming(true)}>
                    <span className="lb">Save as…</span>
                  </Menu.Item>
                </Menu.Popup>
              </Menu.Positioner>
            </Menu.Portal>
          </Menu.Root>
          <SaveTemplate
            what="chart"
            open={naming}
            onOpenChange={setNaming}
            taken={templates.map((one) => one.name)}
            onSave={(name) => writeChartTemplates(keptTemplate(templates, chartTemplateOf(name, { style, box, axis: side, settings: draft })))}
          />
          <Said className="said sh-said" data-eid="chart.settings.said" said={said} />
          {charts.length > 1 && (
            <button type="button" className="sh-btn sh-apply" data-eid="chart.settings.all" onClick={() => void toAll()}>
              Apply to all
            </button>
          )}
        </>
      }
    />
  );
}
