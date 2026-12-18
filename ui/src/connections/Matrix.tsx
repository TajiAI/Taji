// The coverage matrix: per instrument class, which provider trades it (Orders) and which serves its data (Data), a
// column a provider, each head its mark over its name. `Compare` is the matrix as its own view, with its class bar,
// the flip, the agent lens's act and Back; `ClassPanel` is one class's sheet. Every cell is `data/coverage` and `link`.
import { Tabs } from "@base-ui/react/tabs";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { Coverage } from "../data/model";
import type { FreshRow } from "@taji/kit/connections/fresh";
import { isFree } from "../link/forms";
import { named } from "@taji/kit/link/forms";
import Mark from "@taji/kit/shell/Mark";
import { tipKeys } from "@taji/kit/shell/keymap";
import { openLink } from "../link/Sheet";
import { Refused, useNode } from "@taji/plugin";
import { refusalLine } from "@taji/kit/trade/refusal";
import Flip from "@taji/kit/ui/Flip";
import TabBar from "@taji/kit/ui/TabBar";
import Act from "@taji/kit/ui/Act";
import { useMarks } from "@taji/kit/book/AccountFace";
import { dataSheet, type DataCell } from "./data";
import { aboutOf, CLASSES, drawn, FACETS, LABEL, offerLine, venuesOf, type Cap, type CoverageNode, type PanelsNode, type ProviderRow } from "./model";
import { handedOf, type FlowsNode } from "../link/flows";
import RowState, { HandRow } from "./RowState";
import ProviderTip from "./ProviderTip";
import { Back } from "./Back";

/** A refused read's line: the kernel's refusal in words, or the error's own message. */
export const refusedLine = (error: Error): string => (error instanceof Refused ? refusalLine(error.status, error.body) : error.message);
/** The view's heading takes focus as it mounts, as a provider page's does. */
const focusIn = (el: HTMLElement | null) => void el?.focus();
const TIER_LABEL: Record<string, string> = { usage: "Usage", plan: "Plan" };
export type View = "orders" | "data";
export const VIEWS = [{ id: "orders", label: "Orders" }, { id: "data", label: "Data" }] as const;

/**
 * The matrix, full width: the class bar, Orders | Data, the lens's act, then each class's panel. Before the offer, the
 * link forms and the plugin rows are all in hand (`node` unset) or the class's sheet has landed (`ready` false), each
 * panel is its empty frame, or says why the forms were refused.
 */
export function Compare(props: {
  node: CoverageNode | undefined;
  all: Cap[];
  rows: ProviderRow[];
  panels: PanelsNode | undefined;
  fresh: FreshRow[];
  cls: string;
  onCls: (next: string) => void;
  cov: { data: Coverage | undefined; error: Error | null };
  ready: boolean;
  formsRefused: Error | null;
  onLens: () => void;
  onBack: () => void;
}) {
  const { node, all, rows, panels, fresh, cls, onCls, cov, ready, formsRefused, onLens, onBack } = props;
  const [view, setView] = useState<View>("data");
  const [bar, setBar] = useState<HTMLDivElement | null>(null);

  // The class bar scrolls sideways only while its tabs overflow the view (`data-over`); then the picked tab scrolls
  // whole into it, the page never moving. Measured again on any resize of the view or the tabs.
  useLayoutEffect(() => {
    const track = bar?.querySelector<HTMLElement>(".tabs");
    const column = bar?.parentElement;
    if (!bar || !track || !column) return;
    const fit = () => {
      const room = getComputedStyle(column);
      const over = track.scrollWidth > column.clientWidth - parseFloat(room.paddingLeft) - parseFloat(room.paddingRight);
      bar.toggleAttribute("data-over", over);
      const one = bar.querySelector<HTMLElement>(`[data-tab="${cls}"]`);
      if (!over || !one) return;
      const b = bar.getBoundingClientRect();
      const r = one.getBoundingClientRect();
      const pad = parseFloat(getComputedStyle(bar).paddingLeft);
      if (r.left < b.left + pad) bar.scrollLeft -= b.left + pad - r.left;
      else if (r.right > b.right - pad) bar.scrollLeft += r.right - (b.right - pad);
    };
    fit();
    // `fit` writes layout the observed view and track depend on (`data-over`, the bar's scroll): a frame later, not inside the delivery.
    let frame = 0;
    const watch = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(fit);
    });
    watch.observe(column);
    watch.observe(track);
    return () => {
      watch.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [cls, bar]);

  return (
    <Tabs.Root className="compare" value={cls} onValueChange={onCls} data-eid="compare">
      <Back onBack={onBack} eid="compare.back" />
      <h2 className="compare-title" tabIndex={-1} ref={focusIn} data-eid="compare.title">
        Compare coverage
      </h2>
      <div className="class-bar" ref={setBar}>
        <TabBar value={cls} label="Instrument classes" eid="tabs" tabs={CLASSES.map((c) => ({ value: c.id, name: c.name, eid: `tab.${c.id}` }))} />
      </div>
      <div className="sec-head">
        <h3 className="flip-title">
          <Flip faces={VIEWS} value={view} onValueChange={setView} eid="view.flip" />
        </h3>
        <button type="button" className="node" onClick={onLens} data-eid={`connections.${cls}.${view}.node`} {...tipKeys("agentLens")}>
          As your agent reads it
        </button>
      </div>
      {CLASSES.map((c) => (
        <Tabs.Panel key={c.id} value={c.id} keepMounted className={`panel${cls === c.id ? " on" : ""}`} data-cls={c.id} data-eid={`cap.${c.id}`}>
          {node && ready ? (
            <ClassPanel
              node={node}
              cls={c.id}
              all={all}
              rows={rows}
              provider={null}
              cov={cls === c.id ? cov.data : undefined}
              refused={cls === c.id && cov.data === undefined ? cov.error : null}
              fresh={fresh}
              view={view}
              panels={panels}
            />
          ) : formsRefused ? (
            <p className="class-none" data-eid={`cap.${c.id}.refused`}>
              {`Taji could not read its link forms: ${refusedLine(formsRefused)}`}
            </p>
          ) : (
            <div className="class-frame" data-eid={`cap.${c.id}.frame`} aria-busy="true" />
          )}
        </Tabs.Panel>
      ))}
    </Tabs.Root>
  );
}

/** One class's Orders or Data sheet; with `provider`, that provider's column alone. */
export function ClassPanel(props: {
  node: CoverageNode;
  cls: string;
  all: Cap[];
  rows: ProviderRow[];
  provider: string | null;
  cov: Coverage | undefined;
  /** The class's sheet refused: its dates are missing, and the panel says so. */
  refused: Error | null;
  fresh: FreshRow[];
  view: View;
  panels: PanelsNode | undefined;
}) {
  const { node, cls, all, rows, provider, cov, refused, fresh, view, panels } = props;
  const name = CLASSES.find((c) => c.id === cls)!.name;
  const traded = node.execution.some((row) => row.class === cls && row.offered === true);
  const venues = venuesOf(node, rows, cls);

  const shownVenues = provider ? venues.filter((row) => row.key === provider) : venues;
  const sheet = dataSheet(node.data, cov, fresh, cls, rows.map((row) => row.key), provider);
  const capOf = (type: string) => all.find((cap) => cap.id === `${cls}.${type}`)!;
  const shown = (cap: Cap) => drawn(cap, shownVenues);
  const groups = FACETS[cls]!.map(([group, types]) => [group, types.map(capOf).filter(shown)] as const).filter(([, caps]) => caps.length);
  const byKey = (key: string) => rows.find((row) => row.key === key)!;

  return (
    <>
      {view === "orders" && !(traded && shownVenues.length > 0) && <p className="class-none">{name}: no provider here takes orders.</p>}
      {view === "data" && sheet.providers.length === 0 && <p className="class-none">{name}: no provider here offers data.</p>}
      {view === "data" && refused && (
        <p className="class-none" data-eid={`data.${cls}.refused`}>
          {`Taji could not read how far back ${name.toLowerCase()} data goes: ${refused.message}`}
        </p>
      )}
      {view === "orders" && traded && shownVenues.length > 0 && (
        <section className="class-orders">
          <Wide eid={`cap.${cls}.more`}>
            <div className={`tbl fit${shownVenues.length === 1 ? " one" : ""}`} data-eid={`cap.${cls}.grid`}>
              <table aria-label={`${name} orders`}>
                <thead>
                  <tr>
                    <th scope="col" />
                    {shownVenues.map((row) => (
                      <Head key={row.key} row={row} node={node} panels={panels} />
                    ))}
                  </tr>
                </thead>
                {groups.map(([group, caps]) => (
                  <tbody key={group} data-eid={`cap.${cls}.${group.toLowerCase().replace(/\W+/g, "-")}`}>
                    <tr>
                      <th scope="colgroup" colSpan={shownVenues.length + 1}>
                        <span className="pin">{group}</span>
                      </th>
                    </tr>
                    {caps.map((cap) => (
                      <tr key={cap.id} className="row" data-type={cap.id}>
                        <td className="type">{LABEL[cap.type]}</td>
                        {shownVenues.map((row) => (
                          <Cell key={row.key} cap={cap} row={row} />
                        ))}
                      </tr>
                    ))}
                  </tbody>
                ))}
              </table>
            </div>
          </Wide>
        </section>
      )}
      {view === "data" && sheet.providers.length > 0 && (
        <section className="class-orders" data-eid={`data.${cls}`}>
          <Wide eid={`data.${cls}.more`}>
            <div className={`tbl fit sheet${sheet.providers.length === 1 ? " one" : ""}`} data-eid={`data.${cls}.grid`}>
              <table aria-label={`${name} data`}>
                <thead>
                  <tr>
                    <th scope="col" />
                    {sheet.providers.map((key) => (
                      <Head key={key} row={byKey(key)} node={node} panels={panels} />
                    ))}
                  </tr>
                </thead>
                {sheet.groups.map(([group, facets]) => (
                  <tbody key={group} data-eid={`data.${cls}.${group.toLowerCase()}`}>
                    <tr>
                      <th scope="colgroup" colSpan={sheet.providers.length + 1}>
                        <span className="pin">{group}</span>
                      </th>
                    </tr>
                    {facets.map((facet) => (
                      <tr key={facet.id} className="row" data-type={facet.id}>
                        <td className="type">{facet.label}</td>
                        {sheet.providers.map((key) => (
                          <DataCellEl key={key} cell={facet.cells[key] ?? null} label={`${facet.label} · ${named(key)}`} eid={`data.${cls}.${facet.id}.${key}`} />
                        ))}
                      </tr>
                    ))}
                  </tbody>
                ))}
              </table>
            </div>
          </Wide>
        </section>
      )}
      {view === "data" && (provider === null || provider === node.economic?.provider) && <Economic node={node} rows={rows} />}
    </>
  );
}

/**
 * A matrix wider than the page scrolls sideways under its row names. While columns hide past the right edge, the edge
 * fades and a chip says how many and scrolls to them: the table's own scrollbar sits under its last row, off screen.
 */
function Wide({ eid, children }: { eid: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [hidden, setHidden] = useState(0);
  const tbl = () => box.current?.querySelector<HTMLElement>(".tbl") ?? null;
  // A head past the box's right edge by more than a pixel; a hidden panel measures zero and counts none.
  const past = (el: HTMLElement) => {
    const right = el.getBoundingClientRect().right;
    return [...el.querySelectorAll<HTMLElement>("thead th.c")].filter((th) => th.getBoundingClientRect().right > right + 1);
  };
  useLayoutEffect(() => {
    const el = tbl();
    if (!el) return;
    const count = () => setHidden(past(el).length);
    count();
    const seen = new ResizeObserver(count);
    seen.observe(el);
    const table = el.querySelector("table");
    if (table) seen.observe(table);
    el.addEventListener("scrollend", count);
    return () => {
      seen.disconnect();
      el.removeEventListener("scrollend", count);
    };
  }, []);
  return (
    <div className="wide" ref={box} data-more={hidden > 0 ? hidden : undefined}>
      {hidden > 0 && (
        <Act
          className="vr-act more"
          eid={eid}
          onClick={() => {
            const el = tbl();
            if (!el) return;
            // The chip leaves once nothing hides, so focus goes to the first head it brings in (its tip's trigger) before it does.
            past(el)[0]?.querySelector<HTMLElement>("[tabindex]")?.focus({ preventScroll: true });
            el.scrollTo({ left: el.scrollWidth, behavior: "smooth" });
          }}
        >
          {`${hidden} more →`}
        </Act>
      )}
      {children}
    </div>
  );
}

/** The economic calendar serves no instrument class, so it sits under every class's sheet rather than in one. */
function Economic({ node, rows }: { node: CoverageNode; rows: ProviderRow[] }) {
  const row = rows.find((one) => one.key === node.economic?.provider);
  const flows = useNode<FlowsNode>("flows").data;
  const markOf = useMarks();
  if (!row) return null;
  const hand = handedOf(flows, row.key);
  const logo = markOf(row.key);
  return (
    <p className="every" data-eid="data.economic">
      <span className="every-k">Every class</span>
      <span className="every-what">Economic calendar</span>
      <span className="prov-name">
        {logo && <img className="prov-logo" src={logo.src} style={{ height: logo.height }} alt="" />}
        {row.label}
        {isFree(row.key) && <span className="tier">(Free)</span>}
      </span>
      {hand ? (
        <HandRow flow={hand} />
      ) : row.linked ? (
        <span className={`linked${row.on ? "" : " off"}`} data-eid="data.economic.link">
          <span className={row.on ? "dot" : "glyph ring"} />
          {row.on ? "Linked" : "Off"}
        </span>
      ) : row.unseated ? (
        <RowState state="not_running" />
      ) : (
        row.form && (
          <Act className="prov-link" eid="data.economic.link" onClick={() => openLink(row.form!)}>
            Link
          </Act>
        )
      )}
    </p>
  );
}

/** A provider's tip: its plan, what it is, what it does. */
export function tipLines(row: ProviderRow, node: CoverageNode | undefined, panels: PanelsNode | undefined) {
  const detail = isFree(row.key) ? "Free" : row.linked && row.tier ? TIER_LABEL[row.tier] : undefined;
  return [detail, panels && aboutOf(panels, row.key), node && offerLine(node, row.key)].filter((line): line is string => !!line);
}

/** A provider's column head: its mark over its name, its tip for the reader, the agent and the hover. */
function Head({ row, node, panels }: { row: ProviderRow; node: CoverageNode; panels: PanelsNode | undefined }) {
  const logo = useMarks()(row.key);
  return (
    <th scope="col" className="c" data-eid={`head.${row.key}`}>
      <ProviderTip label={row.label} lines={tipLines(row, node, panels)} side="bottom">
        <span className="prov-head">
          {logo ? (
            <img className="prov-logo" src={logo.src} style={{ height: logo.height }} alt="" />
          ) : (
            // A provider with no mark of its own wears Taji's, as in the provider list.
            <span className="prov-mark">
              <Mark size={20} />
            </span>
          )}
          <span className="prov-head-name">{row.label}</span>
        </span>
      </ProviderTip>
    </th>
  );
}

function DataCellEl({ cell, label, eid }: { cell: DataCell; label: string; eid: string }) {
  const state = cell === null ? "no" : cell.linked ? "covered" : "offered";
  return (
    <td className="c" data-eid={eid} data-state={state} aria-label={`${label}: ${cell === null ? "not offered" : cell.text || "offered"}${cell && !cell.linked ? ", not linked" : ""}`}>
      {cell === null ? null : cell.text ? <span className="v">{cell.text}</span> : <span className={`glyph ${cell.linked ? "dot" : "ring"}`} />}
    </td>
  );
}

function Cell({ cap, row }: { cap: Cap; row: ProviderRow }) {
  const mark = cap.marks[row.key];
  const state = mark === "yes" ? (row.linked ? "covered" : "offered") : mark === "unmeasured" ? "unmeasured" : "no";
  const said = { covered: "offered, linked", offered: "offered, not linked", unmeasured: "not measured", no: "not offered" }[state];
  const label = `${LABEL[cap.type]} · ${row.label}: ${said}`;
  const glyph =
    state === "covered" ? (
      <span className="glyph dot" />
    ) : state === "offered" ? (
      <span className="glyph ring" />
    ) : state === "unmeasured" ? (
      <span className="glyph unmeasured" />
    ) : null;
  return (
    <td className="c" data-eid={`cap.${cap.id}.${row.key}`} data-state={state} aria-label={label}>
      {state === "offered" && row.form ? (
        <button type="button" className="cell-link" aria-label={label} onClick={() => openLink(row.form!)}>
          {glyph}
        </button>
      ) : (
        glyph
      )}
    </td>
  );
}
