// The selected drawing's floating toolbar: flush with the window's right edge
// 15px under the toolbar,
// dragged by its grip and kept there; a row of 38px buttons: Templates, line
// colour, text colour, width, line style, a position's Risk, Stage and
// settings, Settings (the properties dialog), a drawing's alert, Lock,
// Remove and More (the rows: Visual order, Visibility on intervals,
// Clone, Copy, the sync, Hide). Each change is one post, but a Visual order
// that ties block renumbers the chart's drawings, post by post; Lock and Hide
// are this window's (`own.ts`). Escape or a click off the drawing deselects.
import { Dialog } from "@base-ui/react/dialog";
import { Menu } from "@base-ui/react/menu";
import { Popover } from "@base-ui/react/popover";
import { Bell, Bold, ChevronDown, ChevronUp, Copy as CloneIcon, Ellipsis, GripVertical, Italic, Layers, LayoutTemplate, Lock, LockOpen, Pencil, Settings, Trash2, Type } from "lucide-react";
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { invalidate, keep, read, setting, STAGE_LOADING, useNode, useNodes, usePaneShown, useStage, verb } from "@taji/plugin";
import { useBookAccount, send } from "@taji/plugin/window";
import { refusalLine } from "@taji/kit/trade/refusal";
import Segmented from "@taji/kit/ui/Segmented";
import { usePicked } from "@taji/kit/ui/picked";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { deleteObject, inOrder, NO_GLOBAL, restack, stagePosition, type RiskUnit, type Side, type Span, type Style, type TextStyle, type Visibility, type Width } from "./acts";
import { openAlert, type AlertAsk } from "./AlertDialog";
import { LABELLED, NOTE_LABEL, split, TEXT_TOOLS, textOf, withAlpha, type DrawingTool } from "./drawings";
import { annotations, reorder, WIDTHS, type DrawnObject, type ObjectBody, type ObjectRow, type Point, type Visual } from "./objects";
import { deleteDrawing, relabelDrawing, restyleDrawing } from "./drawact";
import { Item, Sep, Sub, Template } from "@taji/kit/chart/ctxmenu";
import { EyeOff } from "@taji/kit/ui/glyphs";
import { Check, Choice, Head, Picker, Rename, Row, SettingsShell, Swatch } from "@taji/kit/chart/Sheet";
import { toggleOwn, useOwn } from "./own";
import { toolOfObject } from "./tool";
import { spinPrice, spinText } from "./gesture";
import { toolNamed } from "./LeftStrip";
import { TICK_REASON } from "./marks";
import "./drawtools.css";
import Float from "@taji/kit/ui/Float";
import { PopoverTrigger } from "@taji/kit/ui/Pop";
import { Updown } from "@taji/kit/ui/Select";
import { enter } from "@taji/kit/shell/keys";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";

/**
 * The Coordinates tab's price field with the spinner: two chevrons at its right while hovered or
 * focused, each a tick on the tick's grid (ten with Shift) as the chart's ↑ and ↓ nudge the drawing; ↑ and ↓ step it too.
 */
function PriceSpin({ label, text, tick, digits, onText }: { label: string; text: string; tick: number; digits: number; onText: (text: string) => void }) {
  const step = (up: boolean, shift: boolean) => {
    const next = spinPrice(text, up, shift, tick, digits);
    if (next !== null) onText(next);
  };
  const now = Number(text);
  return (
    <span className="sh-spin" data-eid="pane.drawing.props.price">
      <input
        className="sh-num sh-coord"
        role="spinbutton"
        aria-label={label}
        aria-valuenow={text.trim() && Number.isFinite(now) ? now : undefined}
        inputMode="decimal"
        value={text}
        onChange={(event) => onText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
          event.preventDefault();
          step(event.key === "ArrowUp", event.shiftKey);
        }}
      />
      <span className="sh-spin-keys">
        <button type="button" tabIndex={-1} aria-label={`${label} up`} onClick={(event) => step(true, event.shiftKey)}>
          <ChevronUp size={12} strokeWidth={1.75} />
        </button>
        <button type="button" tabIndex={-1} aria-label={`${label} down`} onClick={(event) => step(false, event.shiftKey)}>
          <ChevronDown size={12} strokeWidth={1.75} />
        </button>
      </span>
    </span>
  );
}

const LayersGlyph = () => <Layers strokeWidth={1.5} />;
const CloneGlyph = () => <CloneIcon strokeWidth={1.5} />;
export const VISUAL: [Visual, string][] = [
  ["front", "Bring to front"],
  ["back", "Send to back"],
  ["forward", "Bring forward"],
  ["backward", "Send backward"],
];
const SYNCS = [
  ["pane", "No sync"],
  ["desk", "Sync in layout"],
  ["global", "Sync globally"],
] as const;

/** A Visual order row, the bar's or the drawing menu's: the chart's drawings read afresh, their posts in order; the first refusal's line, else null. */
export async function visualOrder(chart: string, id: string, act: Visual): Promise<string | null> {
  try {
    const rows = annotations((await read(`${chart}/objects`)) as ObjectRow[]);
    const now = await Promise.all(rows.map((row) => read(`${chart}/objects/${row.id}`) as Promise<ObjectBody | null>));
    const posts = reorder(rows.map((row, k) => ({ id: row.id, z: now[k]?.z_index ?? 0 })), id, act);
    const refused = posts && (await inOrder(posts.map((one) => restack(chart, one.id, one.z)), (post) => send(post, { worded: true })));
    return refused ? refusalLine(refused.status, refused.body) : null;
  } catch (e) {
    return `Visual order: ${e instanceof Error ? e.message : String(e)}`;
  }
}

/** A selected position, as Stage puts it in the draft. */
/** `symbol` is the chart's item. */
export type Staged = { symbol: string; side: Side; entry: number; stop: number; target: number; spot: number; digits: number; orderable: boolean };
/** The last Risk typed on a position and its unit, kept for the window. */
const RISK_KEY = "taji.position.risk";
const UNIT_KEY = "taji.position.risk.unit";
/** Where the bar was dragged to, and each tool's saved templates. */
const BAR_KEY = "taji.drawing.bar";
const TEMPLATES_KEY = "taji.drawing.templates";
const kept = (key: string): string => {
  const held = setting<unknown>(key, "");
  return typeof held === "string" ? held : "";
};

/** A position's three prices, as the form and the drawing trade them. */
export type Prices = { entry: number; stop: number; target: number };


/** The strip's Lines tools drawn on the generic primitive: the bar offers a line style only for a line. */
const LINES_SECTION: ReadonlySet<DrawingTool> = new Set(["info_line", "trend_angle", "horizontal_ray", "cross_line"]);

/** The bar's offset under its pane's head, in px. */
const UNDER_HEADER = 15;

/** Where the bar's top right corner sits: where it was dragged, else on its pane's right edge under the pane's head, clear of its buttons. */
function barAt(anchor: HTMLElement | null): { right: number; top: number } {
  const was = setting<{ right?: unknown; top?: unknown } | null>(BAR_KEY, null);
  if (typeof was?.right === "number" && typeof was.top === "number") return { right: was.right, top: was.top };
  const pane = anchor?.closest(".pane");
  const head = (pane?.querySelector(".pane-head") ?? document.querySelector(".fr-top"))?.getBoundingClientRect().bottom ?? 38;
  return { right: pane?.getBoundingClientRect().right ?? window.innerWidth, top: Math.round(head + UNDER_HEADER) };
}

type Templates = Record<string, Record<string, Style>>;
const templatesOf = (): Templates => setting<Templates>(TEMPLATES_KEY, {});

const LINES = [
  { id: "solid", name: "Line" },
  { id: "dashed", name: "Dashed line" },
  { id: "dotted", name: "Dotted line" },
] as const;

export default function Drawing({
  chart,
  id,
  kind,
  object,
  tool,
  anchor,
  position,
  digits,
  tick,
  level,
  style,
  base,
  refused,
  onStaged,
  onApply,
  onCoords,
  onClone,
  onCopy,
  onClose,
  ask,
}: {
  chart: string;
  id: string;
  kind: string;
  /** The drawing as drawn, whose points the dialog's Coordinates edit. */
  object: DrawnObject;
  /** Its kernel tool, the key its templates are kept under. */
  tool: string;
  anchor: HTMLElement | null;
  /** The selected position, else null. */
  position: Staged | null;
  /** The pane's price digits and the tick its ↑ and ↓ nudge a drawing by: the Coordinates spinner's. */
  digits: number;
  tick: number;
  /** A selected drawing that takes an alert: its bar's bell opens the Create alert dialog on it. */
  level: AlertAsk | null;
  /** The object's style as the kernel holds it, in the words a post takes. */
  style: Style;
  /** The tool's style on creation: Apply default drawing template. */
  base: Style;
  /** The kernel's refusal of the last re-price this drawing sent its draft. */
  refused: string | null;
  /** The settings form's Apply: the drawing's new prices, and the linked draft's; the kernel's refusal in its words, else null. */
  onApply: (prices: Prices) => Promise<string | null>;
  /** On a 200 from Stage: this drawing now drives the draft. */
  onStaged: () => void;
  /** The dialog's Coordinates: the drawing on its new points. */
  onCoords: (points: Point[]) => void;
  onClone: () => void;
  onCopy: () => void;
  onClose: () => void;
  /** The context menu's Template ▸ Save as… or Settings…, or a double-click's Text, opened here; `n` counts the asks. */
  ask?: { what: Ask; n: number } | null;
}) {
  useKeymap();
  // A sibling tab shown hides the chart, mounted and inert; its portaled bar would stay over that tab.
  const shown = usePaneShown();
  useEffect(() => {
    if (!shown) onClose();
  }, [shown, onClose]);
  // The chart's drawings as the pane reads them (one cache), for Visual order's rows and this one's sync.
  const listed = annotations(useNode<ObjectRow[]>(`${chart}/objects`).data ?? []);
  const bodies = useNodes<ObjectBody>(listed.map((row) => `${chart}/objects/${row.id}`));
  // Every body read first: an unread drawing's place is unknown, so the rows wait.
  const layers = bodies.every((one) => one.data) ? listed.map((row, k) => ({ id: row.id, z: bodies[k]!.data!.z_index ?? 0 })) : [];
  const scope = bodies[listed.findIndex((row) => row.id === id)]?.data?.scope?.kind ?? "desk";
  const [ordered, setOrdered] = useState<string | null>(null);
  const restackTo = async (act: Visual) => {
    setOrdered(null);
    setOrdered(await visualOrder(chart, id, act));
  };
  const change = (patch: Partial<Style>) => void restyleDrawing(chart, id, { ...style, ...patch });
  const account = useBookAccount();
  const stageNow = useStage();
  const live = stageNow === "live";
  const own = useOwn();
  const locked = own.locked.has(id);
  const [said, setSaid] = useSaid();
  const [risk, setRisk] = useState(() => kept(RISK_KEY));
  const [unit, setUnit] = useState<RiskUnit>(() => (kept(UNIT_KEY) === "%" ? "%" : "$"));
  const [at, setAt] = useState(() => barAt(anchor));
  const [dialog, setDialog] = useState(false);
  /** The tab the dialog opens on: Text, its words selected, off a note's or callout's double-click. */
  const [onText, setOnText] = useState(false);
  const [templates, setTemplates] = useState(templatesOf);
  const mine = templates[tool] ?? {};
  const equityText = useNode<{ money: { equity: string | null } | null } | null>(account ? `trading/${account.id}/account` : null).data?.money?.equity;
  const noEquity = unit === "%" && !(equityText && Number.isFinite(Number(equityText)));
  const field = (eid: string, onEnter?: () => void) => (
    <RiskField
      eid={eid}
      unit={unit}
      onUnit={() => {
        const next = unit === "$" ? "%" : "$";
        setUnit(next);
        keep(UNIT_KEY, next);
      }}
      text={risk}
      onText={(text) => {
        setRisk(text);
        keep(RISK_KEY, text);
      }}
      noEquity={noEquity}
      onEnter={onEnter}
    />
  );
  const stage = async (o: Staged) => {
    if (!account) return;
    setSaid(null);
    const post = stagePosition(account.id, { ...o, id }, o.spot, o.digits, live, noEquity ? undefined : { unit, text: risk });
    const answer = await verb(post.path, post.body);
    await Promise.all(["ticket", "draft"].map((node) => invalidate(`trading/${account.id}/${node}`)));
    if (answer.status === 200) onStaged();
    else setSaid(refusalLine(answer.status, answer.body));
  };
  const [naming, setNaming] = useState(false);
  // Only an ask made while this bar is up: one left from an earlier selection does not reopen.
  const asked = useRef(ask?.n);
  useEffect(() => {
    if (!ask || ask.n === asked.current) return;
    asked.current = ask.n;
    if (ask.what === "save") return setNaming(true);
    setOnText(ask.what === "text");
    setDialog(true);
  }, [ask?.n]);
  const saveTemplate = (name: string) => {
    const next = { ...templates, [tool]: { ...mine, [name]: style } };
    setTemplates(next);
    keep(TEMPLATES_KEY, next);
  };
  const dropTemplate = (name: string) => {
    const { [name]: _gone, ...rest } = mine;
    const next = { ...templates, [tool]: rest };
    setTemplates(next);
    keep(TEMPLATES_KEY, next);
  };
  // The grip drags the bar; where it lets go is kept for the next selection.
  const grip = useRef<{ x: number; y: number; width: number; right: number; top: number } | null>(null);
  const drag = {
    onPointerDown: (event: ReactPointerEvent<HTMLElement>) => {
      event.currentTarget.setPointerCapture(event.pointerId);
      const bar = event.currentTarget.closest(".drawing-bar");
      grip.current = { x: event.clientX, y: event.clientY, width: bar?.getBoundingClientRect().width ?? 0, ...at };
    },
    onPointerMove: (event: ReactPointerEvent<HTMLElement>) => {
      const from = grip.current;
      if (from) setAt({ right: Math.max(from.width, Math.min(window.innerWidth, from.right + event.clientX - from.x)), top: Math.max(0, from.top + event.clientY - from.y) });
    },
    onPointerUp: () => {
      grip.current = null;
      keep(BAR_KEY, at);
    },
  };
  const why = stageNow === null ? STAGE_LOADING : !account ? "No account to stage on" : position && !position.orderable ? "This instrument takes no orders" : undefined;
  const texted = kind === "text" || (kind === "drawing" && LABELLED.has(tool as DrawingTool));
  /** A note's or callout's rows, whose words' colour the bar's Text color sets. */
  const words = kind === "drawing" && TEXT_TOOLS.has(tool as DrawingTool) ? textOf({ tool, color: style.color, text: style.text }) : null;
  const stroked = !texted && kind !== "position";
  const lined = kind === "trendline" || kind === "horizontal" || kind === "vertical" || (kind === "drawing" && LINES_SECTION.has(tool as DrawingTool));
  const point = { getBoundingClientRect: () => new DOMRect(at.right, at.top, 0, 0) };
  return (
    // A press on its own pane is no outside press: on the chart it is the chart's to read (a pick, a Cmd+click, a move); on the head, Ask reads this selection off `ui/cursor`.
    <Popover.Root
      open
      onOpenChange={(open, details) => {
        if (open || dialog || naming) return;
        const target = details.event.target as Element;
        // The drawing's context menu is portaled out of the chart; its rows act on this drawing.
        if (details.reason === "outside-press" && ((anchor?.closest(".pane") ?? anchor?.closest(".chart"))?.contains(target) || target.closest?.(".ctxmenu"))) return;
        onClose();
      }}
    >
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" anchor={point} side="bottom" align="end" sideOffset={0} collisionPadding={0}>
          <Popover.Popup className="drawing-bar float-bar" data-eid="pane.drawing.bar" initialFocus={false}>
            <span className="fb-grip" role="img" aria-label="Move the toolbar" {...drag}>
              <GripVertical size={16} strokeWidth={1.75} />
            </span>
            <Menu.Root>
              <Menu.Trigger className="fb-btn" data-eid="pane.drawing.templates" aria-label="Templates" data-tip="Templates" data-tip-side="bottom">
                <LayoutTemplate size={16} strokeWidth={1.75} />
              </Menu.Trigger>
              <Menu.Portal>
                <Menu.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4}>
                  <Menu.Popup className="ctxmenu fb-menu" render={(props) => <Float {...props} />} data-eid="pane.drawing.templates.menu">
                    <Menu.Item className="ctx" onClick={() => setNaming(true)}>
                      <span className="lb">Save drawing template as…</span>
                    </Menu.Item>
                    <Menu.Item className="ctx" onClick={() => void restyleDrawing(chart, id, base)}>
                      <span className="lb">Apply default drawing template</span>
                    </Menu.Item>
                    {Object.keys(mine).length > 0 && <Menu.Separator className="ctxsep"><i /></Menu.Separator>}
                    {Object.entries(mine).map(([name, saved]) => (
                      <Template key={name} name={name} onApply={() => void restyleDrawing(chart, id, saved)} onRemove={() => dropTemplate(name)} />
                    ))}
                  </Menu.Popup>
                </Menu.Positioner>
              </Menu.Portal>
            </Menu.Root>
            <Swatches
              eid="pane.drawing.color"
              label={texted && !stroked ? "Text color" : "Line color"}
              icon={texted && !stroked ? Type : Pencil}
              style={words ? { ...style, ...opaque(words.color) } : style}
              onPick={words ? (patch) => change({ text: { ...words, color: withAlpha(patch.color ?? words.color, patch.opacity ?? split(words.color).alpha) } }) : change}
            />
            {stroked && (
              <>
                <Pick
                  eid="pane.drawing.width"
                  label="Line width"
                  text={`${WIDTHS[style.width]}px`}
                  face={<span className="fb-width"><i style={{ height: WIDTHS[style.width] }} />{`${WIDTHS[style.width]}px`}</span>}
                  options={(Object.keys(WIDTHS) as Width[]).map((width) => ({
                    id: width,
                    on: width === style.width,
                    body: <span className="fb-width"><i style={{ height: WIDTHS[width] }} />{`${WIDTHS[width]}px`}</span>,
                    pick: () => change({ width }),
                  }))}
                />
                {lined && (
                  <Pick
                    eid="pane.drawing.style"
                    label="Line style"
                    face={<i className="fb-line" data-style={style.line_style} />}
                    options={LINES.map((line) => ({
                      id: line.id,
                      on: line.id === style.line_style,
                      body: (
                        <>
                          <i className="fb-line" data-style={line.id} />
                          {line.name}
                        </>
                      ),
                      pick: () => change({ line_style: line.id }),
                    }))}
                  />
                )}
              </>
            )}
            {position && (
              <>
                <i className="dv" />
                {field("pane.position.risk", () => why === undefined && void stage(position))}
                <button type="button" className="stage" data-eid="pane.position.stage" disabled={why !== undefined} data-tip={why} data-tip-side="bottom" onClick={() => void stage(position)}>
                  Stage
                </button>
                <Form
                  position={position}
                  risk={field("pane.position.settings.risk")}
                  onApply={async (prices) => {
                    setSaid(null);
                    const line = await onApply(prices);
                    setSaid(line);
                    return line === null;
                  }}
                />
                <Said className="said" said={said}>{refused}</Said>
              </>
            )}
            {ordered && <span className="said" data-eid="pane.drawing.order.said">{ordered}</span>}
            <button type="button" className="fb-btn" data-eid="pane.drawing.settings" aria-label="Settings" data-tip="Settings" data-tip-side="bottom" onClick={() => setDialog(true)}>
              <Settings size={16} strokeWidth={1.75} />
            </button>
            {level && (
              <>
                <button type="button" className="fb-btn" data-eid="pane.drawing.alert" aria-label="Add alert" data-tip="Add alert" {...tipKeys("alert")} data-tip-side="bottom" onClick={() => openAlert(level)}>
                  <Bell size={16} strokeWidth={1.75} />
                </button>
                <Said className="said" said={said} />
              </>
            )}
            <button
              type="button"
              className="fb-btn"
              data-eid="pane.drawing.lock"
              aria-label="Lock"
              data-tip={locked ? "Unlock" : "Lock"} data-tip-side="bottom"
              aria-pressed={locked}
              onClick={() => toggleOwn("locked", id)}
            >
              {locked ? <Lock size={16} strokeWidth={1.75} /> : <LockOpen size={16} strokeWidth={1.75} />}
            </button>
            <button
              type="button"
              className="fb-btn"
              data-eid="pane.drawing.remove"
              aria-label="Remove"
              data-tip="Remove" {...tipKeys("remove")} data-tip-side="bottom"
              onClick={() => {
                void deleteDrawing(chart, id, deleteObject(chart, id));
                onClose();
              }}
            >
              <Trash2 size={16} strokeWidth={1.75} />
            </button>
            <Menu.Root>
              <Menu.Trigger className="fb-btn" data-eid="pane.drawing.more" aria-label="More" data-tip="More" data-tip-side="bottom">
                <Ellipsis size={16} strokeWidth={1.75} />
              </Menu.Trigger>
              <Menu.Portal>
                <Menu.Positioner className="presets-layer" side="bottom" align="end" sideOffset={4}>
                  <Menu.Popup className="ctxmenu fb-menu" render={(props) => <Float {...props} />} data-eid="pane.drawing.more.menu">
                    <Sub name="Visual order" eid="pane.drawing.order" icon={LayersGlyph} side="right">
                      {VISUAL.map(([act, words]) => {
                        const posts = reorder(layers, id, act);
                        return (
                          <Item key={act} eid={`pane.drawing.order.${act}`} disabled={posts === null} onClick={() => void restackTo(act)}>
                            {words}
                          </Item>
                        );
                      })}
                    </Sub>
                    <Sub name="Visibility on intervals" eid="pane.drawing.intervals" side="right">
                      {["Current interval and above", "Current interval and below", "Current interval only"].map((words) => (
                        <Item key={words} disabled title={texted ? "Its Settings' Visibility tab sets the intervals it shows on" : "A drawing shows on every interval"} onClick={() => {}}>
                          {words}
                        </Item>
                      ))}
                      <Item on onClick={() => {}}>
                        All intervals
                      </Item>
                    </Sub>
                    <Sep />
                    <Item icon={CloneGlyph} keys="cloneDrag" onClick={onClone}>
                      Clone
                    </Item>
                    <Item keys="copy" onClick={onCopy}>
                      Copy
                    </Item>
                    <Sep />
                    {SYNCS.map(([kind, words]) => (
                      <Item
                        key={kind}
                        on={scope === kind}
                        disabled={scope !== kind}
                        title={scope === kind ? undefined : kind === "global" ? NO_GLOBAL : "A drawing keeps the sync it was drawn with; the strip's Sync drawings sets the next one's"}
                        onClick={() => {}}
                      >
                        {words}
                      </Item>
                    ))}
                    <Sep />
                    <Item
                      icon={EyeOff}
                      onClick={() => {
                        toggleOwn("hidden", id);
                        onClose();
                      }}
                    >
                      Hide
                    </Item>
                  </Menu.Popup>
                </Menu.Positioner>
              </Menu.Portal>
            </Menu.Root>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
      <SaveTemplate open={naming} onOpenChange={setNaming} taken={Object.keys(mine)} onSave={saveTemplate} />
      <Properties
        open={dialog}
        onOpenChange={(open) => {
          setDialog(open);
          if (!open) setOnText(false);
        }}
        onText={onText}
        object={object}
        style={style}
        stroked={stroked}
        texted={texted}
        digits={digits}
        tick={tick}
        onStyle={change}
        onWords={(text) => void relabelDrawing(chart, id, text)}
        onCoords={onCoords}
        templates={{ default: base, ...mine }}
      />
    </Popover.Root>
  );
}

/** A bar button opening the colour picker, its face the tool's glyph over the colour in use. */
function Swatches({ eid, label, icon: Icon, style, onPick }: { eid: string; label: string; icon: typeof Pencil; style: Style; onPick: (patch: Partial<Style>) => void }) {
  return (
    <Popover.Root>
      <PopoverTrigger className="fb-btn fb-colour" data-eid={eid} aria-label={label} data-tip={label} data-tip-side="bottom">
        <Icon size={16} strokeWidth={1.75} />
        <i style={{ background: style.color }} />
      </PopoverTrigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={2}>
          <Popover.Popup className="pk" render={(props) => <Float {...props} />} data-eid={`${eid}.menu`}>
            <Picker label={label} color={style.color} onChange={(color) => onPick({ color })} opacity={style.opacity} onOpacity={(opacity) => onPick({ opacity })} />
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** A bar button opening a menu of choices, the current one checked. */
function Pick({ eid, label, text, face, options }: { eid: string; label: string; text?: string; face: ReactNode; options: { id: string; on: boolean; body: ReactNode; pick: () => void }[] }) {
  return (
    <Menu.Root>
      <Menu.Trigger className="fb-btn" data-eid={eid} aria-label={text ? `${text} ${label}` : label} data-tip={label} data-tip-side="bottom">
        {face}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4}>
          <Menu.Popup className="ctxmenu fb-menu" render={(props) => <Float {...props} />} data-eid={`${eid}.menu`}>
            {options.map((option) => (
              <Menu.Item key={option.id} className="ctx" data-checked={option.on || undefined} onClick={option.pick}>
                <span className="lb fb-opt">{option.body}</span>
              </Menu.Item>
            ))}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );
}

type Tab = "style" | "text" | "coordinates" | "visibility";
/** What the drawing's menu or a double-click asks its bar to open. */
export type Ask = "save" | "settings" | "text";

/** `#RRGGBB[AA]` as the picker's colour and opacity. */
const opaque = (hex: string) => {
  const { color, alpha } = split(hex);
  return { color, opacity: alpha };
};

/** The Text tab font sizes (`TEXT_SIZES` in the kernel). */
const SIZES = [8, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32, 40].map((n) => ({ id: String(n), name: String(n) }));
/** The Visibility rows: each unit's bounds. */
const UNITS = [
  ["seconds", "Seconds", 59],
  ["minutes", "Minutes", 59],
  ["hours", "Hours", 24],
  ["days", "Days", 366],
  ["weeks", "Weeks", 52],
  ["months", "Months", 12],
] as const;
/** The row Taji's intervals never reach: kept as set, shown disabled with the reason. */
const NO_RANGES = "Taji has no range intervals";
const ALL: Visibility = { ticks: true, seconds: [1, 59], minutes: [1, 59], hours: [1, 24], days: [1, 366], weeks: [1, 52], months: [1, 12], ranges: true };

/**
 * The drawing settings: Style (colour, width, line), Text (a text
 * drawing's words; a note's and callout's colour, size, bold, italic, and a
 * callout's background, border and wrap), Coordinates (each point's bar and
 * price) and a note's and callout's Visibility and title; Ok posts what
 * changed, Cancel nothing.
 */
export function Properties({
  open,
  onOpenChange,
  onText,
  object,
  style,
  stroked,
  texted,
  digits,
  tick,
  onStyle,
  onWords,
  onCoords,
  templates,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Open on Text with the words selected, for a double-click on a note or callout. */
  onText: boolean;
  object: DrawnObject;
  style: Style;
  stroked: boolean;
  texted: boolean;
  digits: number;
  tick: number;
  onStyle: (patch: Partial<Style>) => void;
  onWords: (text: string) => void;
  onCoords: (points: Point[]) => void;
  /** The tool's default and its saved templates, by name: the footer's Template applies one to the dialog's style. */
  templates: Record<string, Style>;
}) {
  const points = object.kind === "drawing" ? object.points : object.kind === "text" ? [object.at] : object.kind === "trendline" || object.kind === "rectangle" || object.kind === "fib" ? [object.a, object.b] : [];
  const tool = object.kind === "drawing" ? object.tool : null;
  // A callout's colours sit on its Text tab: it has no Style tab.
  const merged = texted && tool === "callout";
  /** A note's or callout's Text tab rows, Visibility tab and title. */
  const rowed = tool !== null && TEXT_TOOLS.has(tool);
  const base = rowed ? textOf({ tool: tool!, color: style.color, text: style.text }) : null;
  const [tab, setTab] = useState<Tab>("style");
  const words = useRef<HTMLTextAreaElement>(null);
  const [look, setLook] = useState(style);
  const [width, pickWidth] = usePicked(look.width, (width) => setLook({ ...look, width }));
  const [lineStyle, pickLineStyle] = usePicked(look.line_style, (line_style) => setLook({ ...look, line_style }));
  const [text, setText] = useState(object.label ?? "");
  const [coords, setCoords] = useState<{ bar: string; price: string }[]>([]);
  useEffect(() => {
    if (!open) return;
    setTab(onText || merged ? "text" : "style");
    setLook(base ? { ...style, text: base } : style);
    setText(object.label ?? "");
    setCoords(points.map((p) => ({ bar: String(Math.round(p.i)), price: spinText(p.price, tick, digits) })));
  }, [open]);
  const rows = look.text ?? base;
  const setRows = (patch: Partial<TextStyle>) => rows && setLook({ ...look, text: { ...rows, ...patch } });
  const ok = () => {
    if (JSON.stringify(look) !== JSON.stringify(base ? { ...style, text: base } : style)) onStyle(look);
    if (texted && text.trim() && text !== (object.label ?? "")) onWords(text);
    // Moved: a field's text changed from what it opened on, so a price the digits round is not posted rounded untouched.
    const moved = coords.filter((c, k) => c.bar !== String(Math.round(points[k]!.i)) || c.price !== spinText(points[k]!.price, tick, digits));
    if (moved.length) onCoords(coords.map((c, k) => ({ i: Number.isFinite(Number(c.bar)) ? Number(c.bar) : points[k]!.i, price: Number.isFinite(Number(c.price)) ? Number(c.price) : points[k]!.price })));
    onOpenChange(false);
  };
  /** A colour row's well over a `#RRGGBB[AA]`. */
  const well = (label: string, hex: string, onHex: (hex: string) => void, more: Partial<Parameters<typeof Swatch>[0]> = {}) => (
    <Swatch label={label} {...opaque(hex)} onChange={(color) => onHex(withAlpha(color, split(hex).alpha))} onOpacity={(opacity) => onHex(withAlpha(hex, opacity))} {...more} />
  );
  const styled = rows && tool === "note" ? (
    <>
      <Row label={<Check label="Label background" on={rows.background !== null} onChange={(on) => setRows({ background: on ? (base!.background ?? NOTE_LABEL.background) : null })} />}>
        {well("Label background", rows.background ?? base!.background ?? NOTE_LABEL.background, (background) => setRows({ background }))}
      </Row>
      <Row label={<Check label="Label border" on={rows.border !== null} onChange={(on) => setRows({ border: on ? (base!.border ?? NOTE_LABEL.border) : null })} />}>
        {well("Label border", rows.border ?? base!.border ?? NOTE_LABEL.border, (border) => setRows({ border }))}
      </Row>
      <Row label="Line color">
        <Swatch label="Line color" color={look.color} onChange={(color) => setLook({ ...look, color })} opacity={look.opacity} onOpacity={(opacity) => setLook({ ...look, opacity })} />
      </Row>
    </>
  ) : rows ? null : (
    <>
      <Row label="Color">
        <Swatch label="Color" color={look.color} onChange={(color) => setLook({ ...look, color })} opacity={look.opacity} onOpacity={(opacity) => setLook({ ...look, opacity })} />
      </Row>
      {stroked && (
        <>
          <Row label="Width">
            <Segmented
              aria-label="Width"
              value={width}
              options={(Object.keys(WIDTHS) as Width[]).map((width) => ({ value: width, label: `${WIDTHS[width]}px` }))}
              onValueChange={pickWidth}
            />
          </Row>
          <Row label="Line">
            <Segmented
              aria-label="Line"
              value={lineStyle}
              options={LINES.map((line) => ({ value: line.id, label: line.name }))}
              onValueChange={pickLineStyle}
            />
          </Row>
        </>
      )}
    </>
  );
  const font = rows && (
    <>
      {well("Text color", rows.color, (color) => setRows({ color }))}
      <Choice narrow label="Font size" value={String(rows.size)} options={SIZES} onChange={(size) => setRows({ size: Number(size) })} />
      <button type="button" className="sh-tog" aria-label="Bold" data-tip="Bold" aria-pressed={rows.bold} onClick={() => setRows({ bold: !rows.bold })}>
        <Bold size={18} strokeWidth={1.75} />
      </button>
      <button type="button" className="sh-tog" aria-label="Italic" data-tip="Italic" aria-pressed={rows.italic} onClick={() => setRows({ italic: !rows.italic })}>
        <Italic size={18} strokeWidth={1.75} />
      </button>
    </>
  );
  const shown = rows?.visibility ?? ALL;
  const setShown = (patch: Partial<Visibility>) => setRows({ visibility: { ...shown, ...patch } });
  const tabs = [
    ...(merged ? [] : [{ id: "style" as const, name: "Style", body: styled }]),
    ...(texted
      ? [
          {
            id: "text" as const,
            name: "Text",
            body: (
              <>
                {merged && !rows && styled}
                {font && (tool === "note" ? <Row label="Text">{font}</Row> : <Row>{font}</Row>)}
                <textarea
                  ref={words}
                  className="tk-in sh-text"
                  aria-label="Text"
                  placeholder="Add text"
                  value={text}
                  rows={4}
                  onFocus={(event) => onText && event.currentTarget.select()}
                  onChange={(event) => setText(event.target.value)}
                />
                {merged && rows && (
                  <>
                    <Row label="Background">{well("Background", rows.background ?? base!.background!, (background) => setRows({ background }))}</Row>
                    <Row label="Border">
                      {well("Border", rows.border ?? style.color, (border) => setRows({ border }), { lined: true, thickness: rows.border_width, onThickness: (border_width) => setRows({ border_width }) })}
                    </Row>
                    <Row>
                      <Check label="Text wrap" on={rows.wrap} onChange={(wrap) => setRows({ wrap })} />
                    </Row>
                  </>
                )}
              </>
            ),
          },
        ]
      : []),
    ...(points.length
      ? [
          {
            id: "coordinates" as const,
            name: "Coordinates",
            body: coords.map((c, k) => (
              <Row key={k} label={`#${k + 1} (price, bar)`}>
                <PriceSpin label={`#${k + 1} price`} text={c.price} tick={tick} digits={digits} onText={(price) => setCoords(coords.map((one, j) => (j === k ? { ...one, price } : one)))} />
                <input className="sh-num sh-coord" aria-label={`#${k + 1} bar`} inputMode="numeric" value={c.bar} onChange={(event) => setCoords(coords.map((one, j) => (j === k ? { ...one, bar: event.target.value } : one)))} />
              </Row>
            )),
          },
        ]
      : []),
    ...(rows
      ? [
          {
            id: "visibility" as const,
            name: "Visibility",
            body: (
              <>
                <Row>
                  <Check label="Ticks" on={shown.ticks} onChange={(ticks) => setShown({ ticks })} disabled title={TICK_REASON} />
                </Row>
                {UNITS.map(([unit, name, most]) => (
                  <Row key={unit} label={<Check label={name} on={shown[unit] !== null} onChange={(on) => setShown({ [unit]: on ? [1, most] : null })} />}>
                    <Span span={shown[unit]} most={most} name={name} onSpan={(span) => setShown({ [unit]: span })} />
                  </Row>
                ))}
                <Row>
                  <Check label="Ranges" on={shown.ranges} onChange={(ranges) => setShown({ ranges })} disabled title={NO_RANGES} />
                </Row>
              </>
            ),
          },
        ]
      : []),
  ];
  const named = toolNamed(toolOfObject(object))?.name ?? "Settings";
  return (
    <SettingsShell
      open={open}
      onOpenChange={onOpenChange}
      eid="pane.drawing.props"
      className={tab === "visibility" ? "draw-props on-visibility" : "draw-props"}
      title={rows ? <Rename name={rows.title ?? named} onName={(title) => setRows({ title: title === named ? null : title })} /> : named}
      tabs={tabs}
      tab={tab}
      onTab={setTab}
      initialFocus={onText ? words : undefined}
      onOk={ok}
      foot={
        <Menu.Root>
          <Menu.Trigger className="select sh-left" data-eid="pane.drawing.props.template">
            <span className="select-v">Template</span>
            <Updown />
          </Menu.Trigger>
          <Menu.Portal>
            <Menu.Positioner className="presets-layer over-sheet" side="top" align="start" sideOffset={4}>
              <Menu.Popup className="ctxmenu fb-menu" render={(props) => <Float {...props} />}>
                {Object.entries(templates).map(([name, saved]) => (
                  <Menu.Item key={name} className="ctx" onClick={() => setLook({ ...look, ...saved })}>
                    <span className="lb">{name === "default" ? "Apply default drawing template" : name}</span>
                  </Menu.Item>
                ))}
              </Menu.Popup>
            </Menu.Positioner>
          </Menu.Portal>
        </Menu.Root>
      }
    />
  );
}

/** A Visibility row's span: from, its two-thumbed track over the unit's bounds, to; unticked, the bounds greyed. */
function Span({ span, most, name, onSpan }: { span: Span; most: number; name: string; onSpan: (span: [number, number]) => void }) {
  const [from, to] = span ?? [1, most];
  const at = (n: number) => `${((n - 1) / Math.max(most - 1, 1)) * 100}%`;
  const typed = (value: string, end: 0 | 1) => {
    const n = Math.min(Math.max(Math.round(Number(value)) || 1, 1), most);
    onSpan(end === 0 ? [n, Math.max(n, to)] : [Math.min(from, n), n]);
  };
  return (
    <span className="sh-span" inert={span === null}>
      <input className="sh-num" type="number" aria-label={`${name} from`} min={1} max={most} value={from} onChange={(event) => typed(event.target.value, 0)} />
      <span className="sh-track">
        <i style={{ left: at(from), right: `calc(100% - ${at(to)})` }} />
        <input type="range" aria-label={`${name} from, drag`} min={1} max={most} value={from} onChange={(event) => typed(event.target.value, 0)} />
        <input type="range" aria-label={`${name} to, drag`} min={1} max={most} value={to} onChange={(event) => typed(event.target.value, 1)} />
      </span>
      <input className="sh-num" type="number" aria-label={`${name} to`} min={1} max={most} value={to} onChange={(event) => typed(event.target.value, 1)} />
    </span>
  );
}

/**
 * The Save drawing template, and the plot menu's Save chart template on
 * the same dialog: a name of at most 64 characters, and a name already taken asks
 * before it replaces that template.
 */
export function SaveTemplate({
  what = "drawing",
  open,
  onOpenChange,
  taken,
  onSave,
}: {
  what?: "drawing" | "chart";
  open: boolean;
  onOpenChange: (open: boolean) => void;
  taken: string[];
  onSave: (name: string) => void;
}) {
  const [name, setName] = useState("");
  const [replacing, setReplacing] = useState(false);
  const trimmed = name.trim();
  const save = () => {
    if (!trimmed) return;
    if (!replacing && taken.includes(trimmed)) return setReplacing(true);
    onSave(trimmed);
    onOpenChange(false);
  };
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(now) => {
        if (now) {
          setName("");
          setReplacing(false);
        }
        onOpenChange(now);
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="sheet" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid={`pane.${what}.template.save`}>
          <Head title={`Save ${what} template`} />
          {replacing ? (
            <p className="sh-ask">{`${what === "chart" ? "Chart" : "Drawing"} template "${trimmed}" already exists. Do you really want to replace it?`}</p>
          ) : (
            <label className="sh-name">
              New template name
              <input
                className="tk-in"
                autoFocus
                maxLength={64}
                value={name}
                onChange={(event) => setName(event.target.value)}
                onKeyDown={(event) => enter(event) && save()}
              />
            </label>
          )}
          <div className="sh-foot">
            <Dialog.Close className="sh-btn">Cancel</Dialog.Close>
            <button type="button" className="sh-btn sh-ok" disabled={!trimmed} onClick={save}>
              {replacing ? "Yes" : "Save"}
            </button>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The Risk field: its unit, then the figure; a `%` with no equity to take a share of reads a dash. */
export function RiskField({
  eid,
  unit,
  onUnit,
  text,
  onText,
  noEquity,
  onEnter,
}: {
  eid: string;
  unit: RiskUnit;
  onUnit: () => void;
  text: string;
  onText: (text: string) => void;
  noEquity: boolean;
  onEnter?: () => void;
}) {
  return (
    <span className="risk">
      Risk
      <button type="button" className="unit" data-eid={`${eid}.unit`} data-tip="Dollars or percent of the account's equity" data-tip-side="bottom" onClick={onUnit}>
        {unit}
      </button>
      {noEquity ? (
        <span data-eid={eid}>—</span>
      ) : (
        <input
          className="tk-in"
          data-eid={eid}
          aria-label="Risk"
          inputMode="decimal"
          spellCheck={false}
          autoComplete="off"
          value={text}
          onChange={(event) => onText(event.target.value)}
          onKeyDown={(event) => {
            if (enter(event)) onEnter?.();
          }}
        />
      )}
    </span>
  );
}

/** The gear's form: the position's three prices and its Risk; Apply closes it on a 200. */
function Form({ position, risk, onApply }: { position: Staged; risk: ReactNode; onApply: (prices: Prices) => Promise<boolean> }) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState({ entry: "", stop: "", target: "" });
  const [error, sayError] = useSaid();
  const seed = () => {
    const at = (price: number) => price.toFixed(position.digits);
    setText({ entry: at(position.entry), stop: at(position.stop), target: at(position.target) });
    sayError(null);
  };
  const apply = async () => {
    const typed = [text.entry, text.stop, text.target];
    const [entry, stop, target] = typed.map((one) => Number(Number(one).toFixed(position.digits)));
    if (typed.some((one) => !one.trim()) || ![entry, stop, target].every((price) => Number.isFinite(price) && price! > 0))
      return sayError("Entry, Stop and Target are prices");
    if (await onApply({ entry: entry!, stop: stop!, target: target! })) setOpen(false);
  };
  const price = (name: "entry" | "stop" | "target", label: string) => (
    <label>
      {label}
      <input
        className="tk-in"
        data-eid={`pane.position.settings.${name}`}
        inputMode="decimal"
        spellCheck={false}
        autoComplete="off"
        value={text[name]}
        onChange={(event) => setText({ ...text, [name]: event.target.value })}
      />
    </label>
  );
  return (
    <Popover.Root
      open={open}
      onOpenChange={(next) => {
        if (next) seed();
        setOpen(next);
      }}
    >
      <PopoverTrigger className="gear" data-eid="pane.position.settings" data-tip="Position settings" data-tip-side="bottom">
        <Settings size={14} strokeWidth={1.75} />
        Edit
      </PopoverTrigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="end" sideOffset={6}>
          <Popover.Popup className="pos-settings" render={(props) => <Float {...props} />}>
            <form className="pos-form" data-eid="pane.position.settings.form" onSubmit={(event) => (event.preventDefault(), void apply())}>
              {price("entry", "Entry")}
              {price("stop", "Stop")}
              {price("target", "Target")}
              {risk}
              <button type="submit" className="stage" data-eid="pane.position.settings.apply">
                Apply
              </button>
              <Said className="said" said={error} />
            </form>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
