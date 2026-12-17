// The drawing strip, drawn in the focused chart under its legend while the Drawings panel is on (`taji.strip`): the
// cursor, Trendline, Horizontal line, Rectangle, Fib retracement, Text and Measure; then the slot holding the last tool
// picked from All tools; All tools, the whole catalogue in its groups' sections; and More, the magnet, Keep drawing,
// Lock, Hide, Sync and Remove. A pick arms the tool on the focused chart and hands it the keys (Escape drops the tool).
// Remove acts on the focused pane's drawings and indicators. A tool row's star keeps it on the favourites bar
// (`FavoriteDrawings.tsx`), which the strip's last button shows or hides. Sync drawings picks the scope every new drawing
// posts (`newSync`), kept in the kernel's settings; its "globally" is disabled (`NO_GLOBAL`). Left out: the Image (no
// order, alert or analysis needs it), Post and Idea (its social network's).
import * as G from "@taji/kit/ui/glyphs";
import { removeAll, useRemovable } from "./removable";
import { ownNow } from "./own";
import { ICON_GROUPS, ICONS, iconWords, STICKERS } from "./iconset";
import { EMOJI_GROUPS } from "./emoji";
import { hideDrawings, setStrip, useStrip, zoomOut, type Pointer, type ToolId } from "./tool";
import { Strip, StripButton, StripMenu, type FlySection } from "./Tools";
import FavoriteDrawings, { showFavoriteDrawings, starTool, useFavoriteDrawings } from "./FavoriteDrawings";
import { Star } from "@taji/kit/shell/tbglyphs";
import { PopoverPop } from "@taji/kit/ui/Pop";
import { useRef, useState, useSyncExternalStore, type KeyboardEvent } from "react";
import { Popover } from "@base-ui/react/popover";
import { Tabs } from "@base-ui/react/tabs";
import { Apple, Car, Flag, Heart, Lightbulb, PawPrint, PersonStanding, Smile, Volleyball } from "lucide-react";
import { keep, onSettings, setting } from "@taji/plugin";
import { NO_GLOBAL, SYNC_KEY, syncPick } from "./acts";
import type { ShortcutId } from "@taji/kit/shell/shortcuts";

type Tool = { id: ToolId; name: string; icon: G.Glyph; keys?: ShortcutId };
type Group = { sections: { title: string; tools: Tool[] }[] };

/** The drawing groups and rows, All tools' sections; the hotkeys its Keyboard shortcuts panel lists. */
const GROUPS: Group[] = [
  {
    sections: [
      {
        title: "Lines",
        tools: [
          { id: "trend", name: "Trendline", icon: G.Trendline, keys: "trendTool" },
          { id: "ray", name: "Ray", icon: G.Ray },
          { id: "info", name: "Info line", icon: G.InfoLine },
          { id: "extended", name: "Extended line", icon: G.ExtendedLine },
          { id: "angle", name: "Trend angle", icon: G.TrendAngle },
          { id: "hline", name: "Horizontal line", icon: G.HorizontalLine, keys: "hline" },
          { id: "hray", name: "Horizontal ray", icon: G.HorizontalRay, keys: "hray" },
          { id: "vline", name: "Vertical line", icon: G.VerticalLine, keys: "vline" },
          { id: "cross", name: "Crossline", icon: G.Crossline, keys: "crossline" },
        ],
      },
      {
        title: "Channels",
        tools: [
          { id: "channel", name: "Parallel channel", icon: G.ParallelChannel },
          { id: "regression", name: "Regression trend", icon: G.RegressionTrend },
          { id: "flat", name: "Flat top/bottom", icon: G.FlatTopBottom },
          { id: "disjoint", name: "Disjoint channel", icon: G.DisjointChannel },
        ],
      },
      {
        title: "Pitchforks",
        tools: [
          { id: "pitchfork", name: "Pitchfork", icon: G.Pitchfork },
          { id: "schiff_pitchfork", name: "Schiff pitchfork", icon: G.SchiffPitchfork },
          { id: "modified_schiff_pitchfork", name: "Modified Schiff pitchfork", icon: G.ModifiedSchiffPitchfork },
          { id: "inside_pitchfork", name: "Inside pitchfork", icon: G.InsidePitchfork },
        ],
      },
    ],
  },
  {
    sections: [
      {
        title: "Fibonacci",
        tools: [
          { id: "fib", name: "Fib retracement", icon: G.FibRetracement, keys: "fibTool" },
          { id: "fibext", name: "Trend-based fib extension", icon: G.FibExtension },
          { id: "fibchannel", name: "Fib channel", icon: G.FibChannel },
          { id: "fib_time_zone", name: "Fib time zone", icon: G.FibTimeZone },
          { id: "fib_speed_resistance_fan", name: "Fib speed resistance fan", icon: G.FibSpeedFan },
          { id: "trend_based_fib_time", name: "Trend-based fib time", icon: G.TrendFibTime },
          { id: "fib_circles", name: "Fib circles", icon: G.FibCircles },
          { id: "fib_spiral", name: "Fib spiral", icon: G.FibSpiral },
          { id: "fib_speed_resistance_arcs", name: "Fib speed resistance arcs", icon: G.FibSpeedArcs },
          { id: "fib_wedge", name: "Fib wedge", icon: G.FibWedge },
          { id: "pitchfan", name: "Pitchfan", icon: G.Pitchfan },
        ],
      },
      {
        title: "Gann",
        tools: [
          { id: "gann_box", name: "Gann box", icon: G.GannBox },
          { id: "gann_square_fixed", name: "Gann square fixed", icon: G.GannSquareFixed },
          { id: "gann_square", name: "Gann square", icon: G.GannSquare },
          { id: "gann_fan", name: "Gann fan", icon: G.GannFan },
        ],
      },
    ],
  },
  {
    sections: [
      {
        title: "Chart patterns",
        tools: [
          { id: "xabcd_pattern", name: "XABCD pattern", icon: G.XabcdPattern },
          { id: "cypher_pattern", name: "Cypher pattern", icon: G.CypherPattern },
          { id: "head_and_shoulders", name: "Head and shoulders", icon: G.HeadShoulders },
          { id: "abcd_pattern", name: "ABCD pattern", icon: G.AbcdPattern },
          { id: "triangle_pattern", name: "Triangle pattern", icon: G.TrianglePattern },
          { id: "three_drives_pattern", name: "Three drives pattern", icon: G.ThreeDrives },
        ],
      },
      {
        title: "Elliott waves",
        tools: [
          { id: "elliott_impulse_wave", name: "Elliott impulse wave (1·2·3·4·5)", icon: G.ElliottImpulse },
          { id: "elliott_correction_wave", name: "Elliott correction wave (A·B·C)", icon: G.ElliottCorrection },
          { id: "elliott_triangle_wave", name: "Elliott triangle wave (A·B·C·D·E)", icon: G.ElliottTriangle },
          { id: "elliott_double_combo_wave", name: "Elliott double combo wave (W·X·Y)", icon: G.ElliottDouble },
          { id: "elliott_triple_combo_wave", name: "Elliott triple combo wave (W·X·Y·X·Z)", icon: G.ElliottTriple },
        ],
      },
      {
        title: "Cycles",
        tools: [
          { id: "cyclic_lines", name: "Cyclic lines", icon: G.CyclicLines },
          { id: "time_cycles", name: "Time cycles", icon: G.TimeCycles },
          { id: "sine_line", name: "Sine line", icon: G.SineLine },
        ],
      },
    ],
  },
  {
    sections: [
      {
        title: "Forecasting",
        tools: [
          { id: "long", name: "Long position", icon: G.LongPosition },
          { id: "short", name: "Short position", icon: G.ShortPosition },
          { id: "position_forecast", name: "Position forecast", icon: G.PositionForecast },
          { id: "bars_pattern", name: "Bars pattern", icon: G.BarsPattern },
          { id: "ghost_feed", name: "Ghost feed", icon: G.GhostFeed },
          { id: "sector", name: "Sector", icon: G.Sector },
        ],
      },
      {
        title: "Volume-based",
        tools: [
          { id: "anchored_vwap", name: "Anchored VWAP", icon: G.AnchoredVwap },
          { id: "fixed_range_volume_profile", name: "Fixed range volume profile", icon: G.FixedRangeVp },
          { id: "anchored_volume_profile", name: "Anchored volume profile", icon: G.AnchoredVp },
        ],
      },
      {
        title: "Measurers",
        tools: [
          { id: "pricerange", name: "Price range", icon: G.PriceRange },
          { id: "daterange", name: "Date range", icon: G.DateRange },
          { id: "dprange", name: "Date and price range", icon: G.DatePriceRange },
        ],
      },
    ],
  },
  {
    sections: [
      {
        title: "Brushes",
        tools: [
          { id: "brush", name: "Brush", icon: G.Brush },
          { id: "highlighter", name: "Highlighter", icon: G.Highlighter },
        ],
      },
      {
        title: "Arrows",
        tools: [
          { id: "arrow_marker", name: "Arrow marker", icon: G.ArrowMarker },
          { id: "arrow", name: "Arrow", icon: G.ArrowLine },
          { id: "arrow_mark_up", name: "Arrow mark up", icon: G.ArrowMarkUp },
          { id: "arrow_mark_down", name: "Arrow mark down", icon: G.ArrowMarkDown },
        ],
      },
      {
        title: "Shapes",
        tools: [
          { id: "rect", name: "Rectangle", icon: G.Rectangle, keys: "rectTool" },
          { id: "rotated_rectangle", name: "Rotated rectangle", icon: G.RotatedRectangle },
          { id: "path", name: "Path", icon: G.PathTool },
          { id: "circle", name: "Circle", icon: G.CircleTool },
          { id: "ellipse", name: "Ellipse", icon: G.EllipseTool },
          { id: "polyline", name: "Polyline", icon: G.Polyline },
          { id: "triangle", name: "Triangle", icon: G.TriangleTool },
          { id: "arc", name: "Arc", icon: G.ArcTool },
          { id: "curve", name: "Curve", icon: G.Curve },
          { id: "double_curve", name: "Double curve", icon: G.DoubleCurve },
        ],
      },
    ],
  },
  {
    sections: [
      {
        title: "Text and notes",
        tools: [
          { id: "text", name: "Text", icon: G.Text },
          { id: "note", name: "Note", icon: G.Note },
          { id: "price_note", name: "Price note", icon: G.PriceNote },
          { id: "pin", name: "Pin", icon: G.Pin },
          { id: "table", name: "Table", icon: G.Table },
          { id: "callout", name: "Callout", icon: G.Callout },
          { id: "comment", name: "Comment", icon: G.Comment },
          { id: "price_label", name: "Price label", icon: G.PriceLabel },
          { id: "signpost", name: "Signpost", icon: G.Signpost },
          { id: "flag_mark", name: "Flag mark", icon: G.FlagMark },
        ],
      },
    ],
  },
];

/** A tool's name and glyph, as the strip shows them. */
export const toolNamed = (id: ToolId) => TOOLS.find((tool) => tool.id === id);

const POINTERS: { id: Pointer; name: string; icon: G.Glyph }[] = [
  { id: "cross", name: "Cross", icon: G.Cross },
  { id: "dot", name: "Dot", icon: G.Dot },
  { id: "arrow", name: "Arrow", icon: G.Arrow },
  { id: "demonstration", name: "Demonstration", icon: G.Demonstration },
  { id: "magic", name: "Magic", icon: G.Magic },
  { id: "eraser", name: "Eraser", icon: G.Eraser },
];

/** The focused chart takes the keys back after a pick on the strip. */
const refocus = () => document.querySelector<HTMLElement>('.pane[data-active="true"] .chart')?.focus();

type Tab = "emoji" | "sticker" | "icon";

/** The emoji categories' tab marks, one a Unicode group. */
const EMOJI_MARKS = [Smile, PersonStanding, PawPrint, Apple, Car, Volleyball, Lightbulb, Heart, Flag];

/**
 * Where an arrow, Home or End leads from cell `l` of grid `g`, the grids' sizes and the row's width `cols` as laid out:
 * ←/→ by cell, ↑/↓ by row (past a grid's end, the same column in the next or previous grid), Home/End the row's
 * ends, with Ctrl the first and last cell; null for any other key or a move off the ends.
 */
function roam(key: string, ctrl: boolean, sizes: number[], g: number, l: number, cols: number): [number, number] | null {
  const col = l % cols;
  const last = (k: number) => sizes[k]! - 1;
  const rowEnd = Math.min(l - col + cols - 1, last(g));
  const lastRow = (k: number) => last(k) - (last(k) % cols);
  switch (key) {
    case "ArrowLeft":
      return l > 0 ? [g, l - 1] : g > 0 ? [g - 1, last(g - 1)] : null;
    case "ArrowRight":
      return l < last(g) ? [g, l + 1] : g < sizes.length - 1 ? [g + 1, 0] : null;
    case "ArrowDown":
      if (l - col < lastRow(g)) return [g, Math.min(l + cols, last(g))];
      return g < sizes.length - 1 ? [g + 1, Math.min(col, last(g + 1))] : null;
    case "ArrowUp":
      if (l >= cols) return [g, l - cols];
      return g > 0 ? [g - 1, Math.min(lastRow(g - 1) + col, last(g - 1))] : null;
    case "Home":
      return ctrl ? [0, 0] : [g, l - col];
    case "End":
      return ctrl ? [sizes.length - 1, last(sizes.length - 1)] : [g, rowEnd];
    default:
      return null;
  }
}

/**
 * The Icons picker: Emojis and Icons under a row of category tabs,
 * one scrolling body titled by category, the tab following the scroll;
 * Stickers one grid; a pick arms the tool with it. The cells are one Tab stop
 * (roving tabindex on the last focused, else the first); `roam` leads the arrows.
 */
export function Icons({ pick }: { pick: (tool: Tab, mark: string) => void }) {
  const [tab, setTab] = useState<Tab>("emoji");
  const [category, setCategory] = useState(0);
  const [stop, setStop] = useState(0);
  const body = useRef<HTMLDivElement>(null);
  const heads = () => [...(body.current?.querySelectorAll<HTMLElement>(".tl-head") ?? [])];
  const jump = (k: number) => {
    const head = heads()[k];
    if (head && body.current) body.current.scrollTop = head.offsetTop - body.current.offsetTop;
    setCategory(k);
  };
  const follow = () => {
    const top = (body.current?.scrollTop ?? 0) + (body.current?.offsetTop ?? 0) + 1;
    setCategory(Math.max(0, heads().filter((head) => head.offsetTop <= top).length - 1));
  };
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const from = (event.target as HTMLElement).closest<HTMLElement>(".tl-cell");
    if (!from || event.altKey || event.metaKey || event.shiftKey) return;
    const grids = [...event.currentTarget.querySelectorAll<HTMLElement>(".tl-grid")].map((grid) => [...grid.querySelectorAll<HTMLElement>(".tl-cell")]);
    const g = grids.findIndex((cells) => cells.includes(from));
    // The widest first row: a category shorter than a row would report its own count.
    const cols = Math.max(...grids.map((cells) => cells.filter((cell) => cell.offsetTop === cells[0]!.offsetTop).length));
    const to = roam(event.key, event.ctrlKey, grids.map((cells) => cells.length), g, grids[g]!.indexOf(from), cols);
    if (!to) return;
    event.preventDefault();
    grids[to[0]]![to[1]]!.focus();
  };
  const cell = (set: Tab, name: string, i: number) => {
    const roving = { tabIndex: i === stop ? 0 : -1, onFocus: () => setStop(i) };
    if (set === "emoji")
      return (
        <button type="button" key={name} className="tl-cell emoji" aria-label={name} {...roving} onClick={() => pick("emoji", name)}>
          {name}
        </button>
      );
    const Icon = (set === "sticker" ? STICKERS : ICONS)[name]!;
    return (
      <button type="button" key={name} className={`tl-cell ${set}`} aria-label={iconWords(name)} {...roving} data-tip={iconWords(name)} onClick={() => pick(set, name)}>
        <Icon size={set === "sticker" ? 18 : 20} strokeWidth={set === "sticker" ? 2.25 : 1.75} />
      </button>
    );
  };
  const sections =
    tab === "emoji"
      ? EMOJI_GROUPS.map((group, k) => ({ name: group.name, mark: EMOJI_MARKS[k]!, cells: group.emoji }))
      : tab === "icon"
        ? ICON_GROUPS.map((group) => ({ name: group.name, mark: group.mark, cells: Object.keys(group.icons) }))
        : [{ name: "Trading", mark: null, cells: Object.keys(STICKERS) }];
  const offsets = sections.map((_, k) => sections.slice(0, k).reduce((n, one) => n + one.cells.length, 0));
  return (
    <>
      {sections.length > 1 && (
        <Tabs.Root className="tl-cats" value={category} onValueChange={jump}>
          <Tabs.List className="tl-catlist" aria-label="Categories" activateOnFocus>
            {sections.map(({ name, mark: Icon }, k) => (
              <Tabs.Tab key={name} value={k} className="tl-cat" aria-label={name} data-tip={name}>
                {Icon && <Icon size={20} strokeWidth={1.5} />}
              </Tabs.Tab>
            ))}
          </Tabs.List>
        </Tabs.Root>
      )}
      <div className="tl-body" ref={body} onScroll={sections.length > 1 ? follow : undefined} onKeyDown={onKey} data-eid="strip.icons.grid">
        {sections.map((section, k) => (
          <section key={section.name}>
            <div className="tl-head">{section.name}</div>
            <div className="tl-grid" role="group" aria-label={section.name}>
              {section.cells.map((name, i) => cell(tab, name, offsets[k]! + i))}
            </div>
          </section>
        ))}
      </div>
      <Tabs.Root
        className="tl-tabs"
        value={tab}
        onValueChange={(id: Tab) => {
          setTab(id);
          setCategory(0);
          setStop(0);
          if (body.current) body.current.scrollTop = 0;
        }}
      >
        <Tabs.List className="tl-setlist" aria-label="Icon set" activateOnFocus>
          {(
            [
              ["emoji", "Emojis"],
              ["sticker", "Stickers"],
              ["icon", "Icons"],
            ] as const
          ).map(([id, name]) => (
            <Tabs.Tab key={id} value={id} className="tl-cat">
              {name}
            </Tabs.Tab>
          ))}
        </Tabs.List>
      </Tabs.Root>
    </>
  );
}

const TOOLS = GROUPS.flatMap((group) => group.sections.flatMap((section) => section.tools));
/** The strip's buttons past the cursor; a pick of one of them, or of the cursor, off All tools leaves the slot as it is. */
const DOCK: Tool[] = [...(["trend", "hline", "rect", "fib", "text"] as const).map((id) => toolNamed(id)!), { id: "measure", name: "Measure", icon: G.Ruler }];
const ZOOM: Tool = { id: "zoom", name: "Zoom in", icon: G.ZoomIn };
/** What the slot shows for a tool All tools holds past the groups: Zoom in, and the Icons picker's sets. */
const PICKED: Tool[] = [ZOOM, { id: "emoji", name: "Emoji", icon: G.Smiley }, { id: "sticker", name: "Sticker", icon: G.Smiley }, { id: "icon", name: "Icon", icon: G.Smiley }];
/** The Drawings panel switch (the account menu's): on unless turned off. */
const shownNow = () => setting<unknown>("taji.strip", true) !== false;

/** The strip while the Drawings panel is on. */
export default function LeftStrip() {
  return useSyncExternalStore(onSettings, shownNow) ? <Dock /> : null;
}

/** The phone's strip, a row under its chip row while Draw is pressed: Draw is its switch. */
export const DrawRow = () => <Dock row />;

function Dock({ row = false }: { row?: boolean }) {
  const strip = useStrip();
  const removable = useRemovable();
  const favorites = useFavoriteDrawings();
  const [icons, setIcons] = useState(false);
  const all = useRef<HTMLButtonElement>(null);
  const arm = (tool: ToolId, patch: { pointer?: Pointer; mark?: string; last?: ToolId } = {}) => {
    setStrip({ tool, ...patch });
    refocus();
  };
  /** A pick off All tools: one the strip has no button for fills the slot. */
  const fromAll = (tool: ToolId, patch: { mark?: string } = {}) => arm(tool, DOCK.some((one) => one.id === tool) ? patch : { ...patch, last: tool });
  const pointer = POINTERS.find((one) => one.id === strip.pointer)!;
  const last = strip.last && [...TOOLS, ...PICKED].find((tool) => tool.id === strip.last);
  const hidden = strip.hide.drawings && strip.hide.indicators && strip.hide.positions;
  const lockedAll = strip.lock && strip.lockIndicators;
  const spared = () => (strip.removeLocked ? new Set<string>() : ownNow().locked);
  const [drawings, indicators] = [removable?.drawings.length ?? 0, removable?.indicators.length ?? 0];
  const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
  const sync = syncPick(useSyncExternalStore(onSettings, () => setting<unknown>(SYNC_KEY, null)));
  const hide = (patch: Partial<typeof strip.hide>) => setStrip({ hide: { ...strip.hide, ...patch } });
  const allTools: FlySection[] = [
    {
      title: "Cursors",
      rows: [
        ...POINTERS.map((one) => ({ ...one, checked: one.id === strip.pointer, onPick: () => arm("cursor", { pointer: one.id }) })),
        { id: "values", name: "Values tooltip on long press", toggle: true, checked: strip.valuesTooltip, onPick: () => setStrip({ valuesTooltip: !strip.valuesTooltip }) },
      ],
    },
    ...GROUPS.flatMap((group) =>
      group.sections.map((section) => ({
        title: section.title,
        rows: section.tools.map((tool) => ({
          ...tool,
          checked: tool.id === strip.tool,
          starred: favorites.stars.includes(tool.id),
          onStar: () => starTool(tool.id),
          onPick: () => fromAll(tool.id),
        })),
      })),
    ),
    { title: "Icons", rows: [{ id: "icons", name: "Emojis, stickers and icons", icon: G.Smiley, onPick: () => setIcons(true) }] },
    {
      title: "Zoom",
      rows: [
        { ...ZOOM, checked: strip.tool === "zoom", onPick: () => fromAll("zoom") },
        ...(strip.zoomed > 0 ? [{ id: "zoomout", name: "Zoom out", icon: G.ZoomOut, onPick: zoomOut }] : []),
      ],
    },
  ];
  const more: FlySection[] = [
    {
      title: "Drawing",
      rows: [
        { id: "weak", name: "Weak magnet", toggle: true, checked: strip.magnet === "weak", onPick: () => setStrip({ magnet: strip.magnet === "weak" ? "off" : "weak" }) },
        { id: "strong", name: "Strong magnet", toggle: true, checked: strip.magnet === "strong", onPick: () => setStrip({ magnet: strip.magnet === "strong" ? "off" : "strong" }) },
        { id: "snap", name: "Snap to indicators", toggle: true, checked: strip.snapIndicators, onPick: () => setStrip({ snapIndicators: !strip.snapIndicators }) },
        { id: "keep", name: "Keep drawing", toggle: true, checked: strip.keep, onPick: () => setStrip({ keep: !strip.keep }) },
      ],
    },
    {
      title: "Lock",
      rows: [
        { id: "lock.drawings", name: "Lock drawings", toggle: true, checked: strip.lock, onPick: () => setStrip({ lock: !strip.lock }) },
        { id: "lock.indicators", name: "Lock indicators", toggle: true, checked: strip.lockIndicators, onPick: () => setStrip({ lockIndicators: !strip.lockIndicators }) },
        { id: "lock.all", name: "Lock all", toggle: true, checked: lockedAll, onPick: () => setStrip({ lock: !lockedAll, lockIndicators: !lockedAll }) },
      ],
    },
    {
      title: "Hide",
      rows: [
        { id: "hide.drawings", name: "Hide drawings", toggle: true, keys: "hideDrawings", checked: strip.hide.drawings, onPick: hideDrawings },
        { id: "hide.indicators", name: "Hide indicators", toggle: true, checked: strip.hide.indicators, onPick: () => hide({ indicators: !strip.hide.indicators }) },
        { id: "hide.positions", name: "Hide positions and orders", toggle: true, checked: strip.hide.positions, onPick: () => hide({ positions: !strip.hide.positions }) },
        { id: "hide.all", name: "Hide all", toggle: true, checked: hidden, onPick: () => hide({ drawings: !hidden, indicators: !hidden, positions: !hidden }) },
      ],
    },
    {
      title: "Sync",
      rows: [
        { id: "layout", name: "New drawings sync in layout", toggle: true, checked: sync.on, onPick: () => keep(SYNC_KEY, { on: !sync.on }) },
        { id: "global", name: "New drawings sync globally", why: NO_GLOBAL, onPick: () => {} },
      ],
    },
    // With no focused chart's drawings published there is nothing to remove.
    ...(removable === null
      ? []
      : [
          {
            title: "Remove",
            rows: [
              { id: "drawings", name: `Remove ${plural(drawings, "drawing")}`, onPick: () => void removeAll(true, false, spared()) },
              { id: "indicators", name: `Remove ${plural(indicators, "indicator")}`, onPick: () => void removeAll(false, true) },
              { id: "all", name: `Remove ${plural(drawings, "drawing")} & ${plural(indicators, "indicator")}`, onPick: () => void removeAll(true, true, spared()) },
              { id: "locked", name: "Always remove locked drawings", toggle: true, checked: strip.removeLocked, onPick: () => setStrip({ removeLocked: !strip.removeLocked }) },
            ],
          },
        ]),
  ];
  return (
    <>
      <Strip label="Drawing tools" row={row}>
        <StripButton eid="strip.cursor" main={{ name: pointer.name, icon: pointer.icon, pressed: strip.tool === "cursor", onClick: () => arm("cursor") }} />
        {DOCK.map((tool) => (
          <StripButton key={tool.id} eid={`strip.${tool.id}`} main={{ ...tool, pressed: strip.tool === tool.id, onClick: () => arm(tool.id) }} />
        ))}
        {last && <StripButton eid="strip.last" main={{ ...last, pressed: strip.tool === last.id, onClick: () => arm(last.id) }} />}
        {strip.zoomed > 0 && <StripButton eid="strip.zoomout" main={{ name: "Zoom out", icon: G.ZoomOut, pressed: false, onClick: zoomOut }} />}
        <StripMenu ref={all} eid="strip.all" name="All tools" icon={G.AllTools} sections={allTools} />
        <StripMenu eid="strip.more" name="More drawing options" icon={G.More} sections={more} />
        {favorites.stars.length > 0 && (
          <StripButton eid="strip.favorites" main={{ name: "Show favorite drawing tools toolbar", icon: Star, pressed: favorites.shown, onClick: () => showFavoriteDrawings(!favorites.shown) }} />
        )}
      </Strip>
      <Popover.Root open={icons} onOpenChange={setIcons}>
        <PopoverPop side="right" align="start" anchor={all} className="tl-picker" data-eid="strip.icons">
          <Icons
            pick={(tool, mark) => {
              setIcons(false);
              fromAll(tool, { mark });
            }}
          />
        </PopoverPop>
      </Popover.Root>
      <FavoriteDrawings tools={TOOLS} onArm={arm} />
    </>
  );
}
