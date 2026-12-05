// The chart pane's head tools (`Pane.Tools`, drawn after the head's title, the host's link key before them): Compare, the interval,
// the bar style, Indicators with its favourites, Alert, undo and redo, and Settings, each acting on this pane's chart
// (`desk/<desk>/chart/<pane>`, its `PaneApi`), eids `w.<pane>.<tool>`. Undo and redo are the desk's. The head folds by
// the pane's width (chart.css, `@container pane`): words first, then tools from the end; the interval never. A refusal
// hangs under the head (`w.<pane>.said`). The plot's right-click menu reaches the folded Compare and bar style (`PlotRows`).
import { Menu } from "@base-ui/react/menu";
import { Toolbar } from "@base-ui/react/toolbar";
import { Check, CirclePlus } from "lucide-react";
import { useSyncExternalStore, type ReactElement } from "react";
import { keep, onSettings, setting, useNode, type LinkNode, type PaneProps } from "@taji/plugin";
import { needSentence, notFor, readyOn, turnedOff } from "@taji/kit/connections/readiness";
import { classOf } from "@taji/kit/state/item";
import { offered, send, SymbolSearch, undoChart, type Undoable } from "@taji/plugin/window";
import type { Style, TickStyle } from "@taji/kit/shell/tbglyphs";
import * as G from "@taji/kit/shell/tbglyphs";
import { ICON } from "@taji/kit/ui/lucide";
import { Item as Row, Sep, Sub } from "@taji/kit/chart/ctxmenu";
import Float from "@taji/kit/ui/Float";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { ActRow, Gap, Item } from "@taji/kit/ui/bar";
import { acted } from "@taji/kit/chart/perf";
import { addIndicator, removeIndicator } from "./acts";
import { apiOf } from "./apis";
import { askCompare, useComparing } from "./toolbar";
import Catalog, { catalogOf, type CatalogRow } from "./Catalog";
import { openSettings } from "./ChartSettings";
import IndicatorMenus from "./IndicatorMenus";
import Intervals from "./Intervals";
import type { PluginRow } from "./layers";
import { FOOTPRINT_REASON, footprintLayer, STYLE_GROUPS, STYLES, TICK_REASON, TICK_STYLES } from "./marks";
import type { Bound } from "./templates";
import { tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import type { ShortcutId } from "@taji/kit/shell/shortcuts";

type ViewNode = { symbol?: string | null; timeframe?: string | null; style?: Style };

const PINS = "taji.styles.pinned";
const styleName = (id: Style | TickStyle) => [...STYLES, ...TICK_STYLES].find((one) => one.id === id)!.name;
const ticked = (id: Style | TickStyle): id is TickStyle => TICK_STYLES.some((one) => one.id === id);
/** Why a tick style is off: the footprint needs a layer, one that draws on the chart's class, the rest tick data. */
const reasonOf = (id: TickStyle, footprint: { layer: string | null; notFor: string | null }) =>
  id !== "volume_footprint" ? TICK_REASON : footprint.layer === null ? FOOTPRINT_REASON : (footprint.notFor ?? TICK_REASON);

/**
 * The Volume footprint entry: the first installed footprint layer (null with none), whether this chart binds it, and its toggle;
 * `notFor` why its layer reads nothing on the chart's class, `needs` what a link would ready it with.
 */
function useFootprint(chart: string) {
  const plugins = useNode<(PluginRow & { enabled?: boolean })[]>("plugins").data;
  const catalog = useNode<CatalogRow[]>(catalogOf(chart)).data;
  const bound = useNode<Bound[]>(`${chart}/indicators`).data;
  const symbol = useNode<ViewNode>(`${chart}/view`).data?.symbol;
  const link = useNode<LinkNode>("link").data;
  const layer = footprintLayer(plugins);
  const readiness = plugins?.flatMap((plugin) => plugin.layers ?? []).find((one) => one.id === layer)?.readiness;
  const ready = symbol ? readyOn(readiness, classOf(symbol)) : null;
  const notForClass = readiness && ready?.state === "none" ? notFor(styleName("volume_footprint"), readiness, classOf(symbol!)) : null;
  const needs = ready?.state === "link" ? needSentence(ready.missing, turnedOff(link)) : undefined;
  const binding = layer === null ? undefined : bound?.find((one) => one.definition.id === layer);
  const toggle = () => {
    if (layer === null) return;
    if (binding) {
      acted("indicator_remove");
      void send(removeIndicator(chart, binding.id));
    } else {
      acted("indicator_add");
      void send(addIndicator(chart, layer, catalog?.find((row) => row.definition === layer)?.defaults ?? {}));
    }
  };
  return { layer, on: binding !== undefined, toggle, notFor: notForClass, needs };
}

export default function Head({ deskId, paneId, active }: PaneProps) {
  useKeymap();
  const chart = deskId === null ? null : `desk/${deskId}/chart/${paneId}`;
  const view = useNode<ViewNode>(chart && `${chart}/view`).data;
  const undoable = useNode<Undoable>(deskId && `desk/${deskId}/undo`).data;
  const comparing = useComparing() === chart;
  const [said, say] = useSaid();
  if (deskId === null || chart === null) return null;
  const at = `w.${paneId}`;
  const item = view?.symbol ?? null;
  const timeframe = view?.timeframe ?? null;
  return (
    <>
      <Toolbar.Root className="ch-head" aria-label="Chart tools" data-eid={`${at}.tools`}>
        <Item className="tb-btn" data-eid={`${at}.compare`} aria-label="Compare symbol" data-tip="Compare symbol" data-tip-side="bottom" onClick={() => askCompare(chart)}>
          <CirclePlus {...ICON} />
        </Item>
        <SymbolSearch chart={chart} item={null} compare open={comparing ? { key: "", n: 1 } : null} onClose={() => askCompare(null)} />
        <Intervals eid={`${at}.interval`} chart={chart} timeframe={timeframe} disabled={false} onRefusal={say} />
        <StyleMenu eid={`${at}.style`} chart={chart} style={view?.style ?? null} />
        <Catalog chart={chart} trigger={<Labelled eid={`${at}.indicators`} icon={<G.Indicators />} label="Indicators" tip="Indicators, metrics, and strategies" keys="indicators" here={active} />} />
        <IndicatorMenus eid={`${at}.favorites`} chart={chart} symbol={item} timeframe={timeframe} onRefusal={say} />
        <Labelled eid={`${at}.alert`} icon={<G.Alert />} label="Alert" tip="Create alert" keys="alert" here={active} onClick={() => apiOf(chart)?.alert()} />
        <Item className="tb-btn" data-eid={`${at}.undo`} aria-label="Undo" data-tip="Undo" data-tip-side="bottom" {...tipKeys("undo")} disabled={!offered(undoable, false)} onClick={() => void undoChart(deskId, false)}>
          <G.Undo />
        </Item>
        <Item className="tb-btn" data-eid={`${at}.redo`} aria-label="Redo" data-tip="Redo" data-tip-side="bottom" {...tipKeys("redo")} disabled={!offered(undoable, true)} onClick={() => void undoChart(deskId, true)}>
          <G.Redo />
        </Item>
        <Item className="tb-btn" data-eid={`${at}.settings`} aria-label="Settings" data-tip="Settings" data-tip-side="bottom" onClick={() => openSettings(chart)}>
          <G.Gear />
        </Item>
      </Toolbar.Root>
      <Said className="ch-said" data-eid={`${at}.said`} said={said} />
    </>
  );
}

/** The plot menu's rows for what the head folds last and nothing else reaches: Compare opens the head's dialog, the
 *  bar style its styles as a submenu. */
export function PlotRows({ chart, style }: { chart: string; style: Style }) {
  const footprint = useFootprint(chart);
  return (
    <>
      <Row icon={CompareGlyph} eid="pane.menu.compare" onClick={() => askCompare(chart)}>
        Compare symbol…
      </Row>
      <Sub name="Bar's style" eid="pane.menu.style" icon={G.STYLE_GLYPHS[style]} side="right">
        <Menu.RadioGroup value={style}>
          {STYLE_GROUPS.map((group, n) => (
            <Menu.Group key={group[0]}>
              {n > 0 && <Sep />}
              {group.map((id) => {
                const Glyph = G.STYLE_GLYPHS[id];
                if (id === "volume_footprint" && footprint.layer !== null && footprint.notFor === null)
                  return (
                    <Menu.CheckboxItem key={id} className="ctx" data-eid={`pane.menu.style.${id}`} data-tip={footprint.needs} checked={footprint.on} closeOnClick onCheckedChange={footprint.toggle}>
                      <span className="ic">{footprint.on ? <Check size={20} strokeWidth={1.5} /> : <Glyph />}</span>
                      <span className="lb">{styleName(id)}</span>
                    </Menu.CheckboxItem>
                  );
                const tick = ticked(id);
                return (
                  <Menu.RadioItem
                    key={id}
                    value={id}
                    className="ctx"
                    data-eid={`pane.menu.style.${id}`}
                    disabled={tick}
                    data-tip={tick ? reasonOf(id, footprint) : undefined}
                    closeOnClick
                    onClick={tick ? undefined : () => apiOf(chart)?.setStyle(id)}
                  >
                    <span className="ic">{id === style ? <Check size={20} strokeWidth={1.5} /> : <Glyph />}</span>
                    <span className="lb">{styleName(id)}</span>
                  </Menu.RadioItem>
                );
              })}
            </Menu.Group>
          ))}
        </Menu.RadioGroup>
      </Sub>
    </>
  );
}

const CompareGlyph = () => <CirclePlus {...ICON} />;

/** A head button with its word, Indicators and Alert; the fold drops the word (`.tb-word`). */
/** `here`: the pane is the focused one, where `keys` acts, so the button names it. */
function Labelled({ eid, icon, label, tip, keys, here, ...rest }: { eid: string; icon: ReactElement; label: string; tip: string; keys: ShortcutId; here: boolean; onClick?: () => void }) {
  useKeymap();
  return (
    <Item className="tb-btn tb-labelled" data-eid={eid} aria-label={label} data-tip={tip} data-tip-side="bottom" {...tipKeys(keys, { here })} {...rest}>
      {icon}
      <span className="tb-word">{label}</span>
    </Item>
  );
}

const NONE: unknown[] = [];

/** The bar style button: the chart's style as its glyph, its menu on a press, the style starred last there pinned after
 *  it (the others stay starred in the menu). Posted through the pane, which holds the style. */
export function StyleMenu({ eid, chart, style }: { eid: string; chart: string; style: Style | null }) {
  const held = useSyncExternalStore(onSettings, () => setting<unknown>(PINS, NONE));
  const pins = Array.isArray(held) ? held.filter((id): id is Style => STYLES.some((one) => one.id === id)) : [];
  const pin = (id: Style) => keep(PINS, pins.includes(id) ? pins.filter((one) => one !== id) : [...pins, id]);
  const setStyle = (id: Style) => apiOf(chart)?.setStyle(id);
  const footprint = useFootprint(chart);
  const Shown = G.STYLE_GLYPHS[style ?? "candles"];
  return (
    <>
      <Menu.Root>
        <Item render={<Menu.Trigger />} className="select icon" data-eid={eid} aria-label="Bar's style" data-tip={styleName(style ?? "candles")} data-tip-side="bottom">
          <Shown />
        </Item>
        <Menu.Portal>
          <Menu.Positioner className="presets-layer" side="bottom" align="start" sideOffset={({ anchor }) => -anchor.height} collisionAvoidance={{ side: "none", align: "none" }}>
            <Menu.Popup className="tb-menu tb-list st-menu" render={(props) => <Float {...props} />} data-eid={`${eid}.menu`}>
              <div className="tb-scroll">
                <Menu.RadioGroup value={style}>
                  {STYLE_GROUPS.map((group, n) => (
                    <Menu.Group key={group[0]}>
                      {n > 0 && <Gap />}
                      {group.map((id) => {
                        const Glyph = G.STYLE_GLYPHS[id];
                        if (id === "volume_footprint" && footprint.layer !== null && footprint.notFor === null)
                          return (
                            <Menu.CheckboxItem key={id} className="tb-item tb-ic" data-style={id} aria-label={styleName(id)} data-tip={footprint.needs} checked={footprint.on} closeOnClick onCheckedChange={footprint.toggle}>
                              <span className="tb-ico">
                                <Glyph />
                              </span>
                              <span className="tb-label">{styleName(id)}</span>
                            </Menu.CheckboxItem>
                          );
                        if (ticked(id))
                          return (
                            <Menu.RadioItem key={id} value={id} className="tb-item tb-ic" data-style={id} aria-label={styleName(id)} data-tip={reasonOf(id, footprint)} disabled>
                              <span className="tb-ico">
                                <Glyph />
                              </span>
                              <span className="tb-label">{styleName(id)}</span>
                            </Menu.RadioItem>
                          );
                        const pinned = pins.includes(id);
                        return (
                          <ActRow
                            key={id}
                            pick={
                              <Menu.RadioItem value={id} className="tb-item tb-ic" data-style={id} aria-label={styleName(id)} closeOnClick onClick={() => setStyle(id)}>
                                <span className="tb-ico">
                                  <Glyph />
                                </span>
                                <span className="tb-label">{styleName(id)}</span>
                              </Menu.RadioItem>
                            }
                          >
                            <Menu.CheckboxItem className="tb-act" data-slim aria-label={`Favorite ${styleName(id)}`} checked={pinned} closeOnClick={false} onCheckedChange={() => pin(id)}>
                              {pinned ? <G.StarOn size={24} /> : <G.Star size={24} />}
                            </Menu.CheckboxItem>
                          </ActRow>
                        );
                      })}
                    </Menu.Group>
                  ))}
                </Menu.RadioGroup>
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      {pins.slice(-1).map((id) => {
        const Glyph = G.STYLE_GLYPHS[id];
        return (
          <Item key={id} className="tb-btn" data-eid={`${eid}.${id}`} data-style={id} aria-label={styleName(id)} data-tip={styleName(id)} data-tip-side="bottom" aria-pressed={style === id} onClick={() => setStyle(id)}>
            <Glyph />
          </Item>
        );
      })}
    </>
  );
}
