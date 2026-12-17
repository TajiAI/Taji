// Connections: per instrument class, which of the user's providers trades it
// and which serves its data, what linking another would add, and the node the
// agent reads for every mark; beside it, the vault's page and each linked
// provider's. Every cell is `data/coverage` and `link`; the page holds only the
// tab, the pick, the provider filter and the lens, and takes no secret.
import { Tabs } from "@base-ui/react/tabs";
import { createColumnHelper } from "@tanstack/react-table";
import { X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import Agent from "../data/Agent";
import type { Coverage } from "../data/model";
import type { FreshRow } from "@taji/kit/connections/fresh";
import { isFree, type FormsNode } from "../link/forms";
import { named } from "@taji/kit/link/forms";
import Mark from "@taji/kit/shell/Mark";
import { openLink, useBeside, useLinkOpen } from "../link/Sheet";
import Ask, { useAgents } from "../link/Ask";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Button } from "@taji/kit/liquikit/button";
import { Refused, useNode, type AccountRow, type LinkNode } from "@taji/plugin";
import { rowsState } from "@taji/plugin/window";
import { onPhone } from "@taji/plugin/host";
import { refusalLine } from "@taji/kit/trade/refusal";
import Table, { features } from "@taji/kit/table/Table";
import Flip from "@taji/kit/ui/Flip";
import Card from "@taji/kit/ui/Card";
import TabBar from "@taji/kit/ui/TabBar";
import { useMorph } from "@taji/kit/ui/morph";
import { dataSheet, type DataCell } from "./data";
import { markOf } from "@taji/kit/book/AccountFace";
import {
  aboutOf,
  accountsOf,
  caps as capsOf,
  CLASSES,
  formFor,
  paperOnly,
  stagesOf,
  could,
  covered,
  drawn,
  FACETS,
  keylessOn,
  LABEL,
  linkedByUser,
  offerLine,
  providers,
  readies,
  venuesOf,
  type Cap,
  type CoverageNode,
  type PanelsNode,
  type Picked,
  type PluginKind,
  type ProviderRow,
} from "./model";
import Channels, { LIST_LOGO } from "./Channels";
import Voice from "./Voice";
import AgentApps from "./AgentApps";
import Remote from "./Remote";
import { RecorderPage, RecorderRow } from "./Recorder";
import OpenAtLogin from "./OpenAtLogin";
import ProviderPage from "./Provider";
import ProviderSwitch from "./ProviderSwitch";
import ProviderTip from "./ProviderTip";
import { handedOf, type FlowsNode, type Hand } from "../link/flows";
import RowState, { HandRow } from "./RowState";
import VaultPage, { useVaultLine } from "./VaultPage";
import TermsLink from "./Terms";
import "./page.css";
import Act from "@taji/kit/ui/Act";
import { openedQuery } from "../shell/asked";

const OPENED = openedQuery();
const TIER_LABEL: Record<string, string> = { usage: "Usage", plan: "Plan" };
/** The link sheet's 420 px and 32 px of air before it: nothing sits under it. */
const SHEET_CLEAR = 420 + 32;
type View = "orders" | "data";
const VIEWS = [{ id: "orders", label: "Orders" }, { id: "data", label: "Data" }] as const;

// ── what the right column shows besides the matrix: the page's own pick, or the address's ──
let shown: Picked = OPENED.get("vault") === "1" ? { kind: "vault" } : OPENED.get("recorder") === "1" ? { kind: "recorder" } : OPENED.get("provider") ? { kind: "provider", key: OPENED.get("provider")! } : null;
const heard = new Set<() => void>();
const pick = (next: Picked) => {
  shown = next;
  for (const wake of heard) wake();
};
const listen = (wake: () => void) => {
  heard.add(wake);
  return () => void heard.delete(wake);
};

/** The board's agent step, the first run's ask before any provider. */
const AGENT_STEP = { title: "Connect your AI app", say: "It reads Taji and asks before it places an order." };
/** The board's link step's title, over its few picks or, after See all, the list. */
const LINK_STEP = "Link a data source or broker";
/** The board's picks, the first of these a form links; then the other brokerages, up to `PICKS`. */
const PICKED = ["alpaca", "ibkr", "robinhood-agentic"];
const PICKS = 3;

/**
 * `board`: the first run's stage, where the agent is what the welcome just connected and no terminal is named; `step`,
 * which of its two it shows: the agent apps, or the providers with nothing the full page keeps besides (the vault, Remote
 * Control, the Recorder, channels, voice).
 * `onAgent`: the host's act that shows the Agent's chat, the one the sheet's Ask ends in.
 */
export default function Connections({ link, board = false, step = "link", onAgent }: { link: LinkNode | undefined; board?: boolean; step?: "agent" | "link"; onAgent: () => void }) {
  const node = useNode<CoverageNode>("data/coverage");
  const panels = useNode<PanelsNode>("data/panels");
  const fresh = useNode<{ rows: FreshRow[] }>("data/freshness");
  const vaultLine = useVaultLine(link, true);
  const main = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const stageContent = useRef<HTMLDivElement>(null);
  const stageCanvas = useRef<HTMLCanvasElement>(null);

  const asked = OPENED.get("class");
  const [cls, setCls] = useState<string>(CLASSES.some((c) => c.id === asked) ? asked! : "equity");
  // A class shows its orders or its data, never both: `viewTab` is where the flip goes at once; `view` is the panel, committed by the morph.
  const [viewTab, setViewTab] = useState<View>("data");
  const [view, setView] = useState<View>("data");
  const chosen = useSyncExternalStore(listen, () => shown, () => shown);
  // The matrix's filter on one provider: an unlinked pick, or a provider page's Show on the matrix.
  const [filter, setFilter] = useState<string | null>(null);
  const [agent, setAgent] = useState(OPENED.get("agent") === "1");
  // With nothing linked the page is the first link's pick until the user asks to compare.
  // An ask for a class, a provider, the vault or the recorder opens on what it names, never on the cards.
  const [compare, setCompare] = useState(["class", "provider", "vault", "recorder"].some((key) => OPENED.has(key)));
  const [bar, setBar] = useState<HTMLDivElement | null>(null);
  const classCov = useNode<Coverage>(`data/coverage/${cls}`);
  const all = useMemo(() => (node.data ? capsOf(node.data) : []), [node.data]);
  const formsRead = useNode<FormsNode>("link/forms");
  const forms = formsRead.data?.forms;
  const plugins = useNode<PluginKind[]>("plugins").data;
  // A refused forms read leaves no row a door: each class panel says why, never its frame.
  const formsRefused = formsRead.error && !forms ? formsRead.error : null;
  // The rows are in hand once the offer, the link forms (each row's door) and the plugin rows (their order and kind) all are.
  const offered = forms && plugins && node.data;
  const rows = useMemo(() => (offered ? providers(offered, link, forms, plugins) : []), [offered, link, forms, plugins]);
  const chosenRow = chosen?.kind === "provider" ? rows.find((row) => row.key === chosen.key) : undefined;
  const page = chosen?.kind === "vault" || chosen?.kind === "recorder" ? chosen.kind : chosenRow?.linked ? chosenRow.key : null;
  const prevPage = useRef<string | null>(page);
  // The grid mounts once the offer is in; a deep link's page waits for it.
  const shownGrid = !!offered;
  useEffect(() => {
    const was = prevPage.current;
    prevPage.current = page;
    if (was && page === null) {
      const row = was === "vault" || was === "recorder" ? `${was}.row` : `prov.${was}`;
      document.querySelector<HTMLElement>(`[data-eid="${row}"]`)?.focus();
    }
    // At one column the stage sits under the cards: bring the Vault's or Recorder's page into view and put focus on its Back.
    if (shownGrid && (page === "vault" || page === "recorder")) {
      const columns = main.current?.querySelector(".grid");
      if (columns && getComputedStyle(columns).gridTemplateColumns.split(/\s+/).filter(Boolean).length === 1) {
        stage.current?.scrollIntoView?.({ block: "start" });
        document.querySelector<HTMLElement>(`[data-eid="${page}.page.back"]`)?.focus({ preventScroll: true });
      }
    }
  }, [page, shownGrid]);
  // A pick of an unlinked provider is the matrix filtered on it.
  const provider = filter ?? (chosenRow && !chosenRow.linked ? chosenRow.key : null);
  const picked = rows.find((row) => row.key === provider);
  // The intro forms the panel once its sheet has the class's dates. Until then each class panel is its empty frame,
  // shown; what draws before its data (the vault's page, the filter chip) is hidden until the intro, as before.
  const ready = !!offered && (classCov.data !== undefined || !!classCov.error);
  // Latched at the first `ready`: a tab's later wait on its sheet keeps the panel, as it always has.
  const [opened, setOpened] = useState(false);
  if (ready && !opened) setOpened(true);
  const morph = useMorph(stage, stageContent, stageCanvas, ready, page === null && !picked);
  const columns = useMemo(() => providerColumns(link, node.data, panels.data), [link, node.data, panels.data]);

  // The sheet's (and docked Agent's) clearance comes off the page's content; a phone's sheet docks to the foot instead.
  const sheet = useLinkOpen() && !onPhone();
  const beside = useBeside();
  const [clear, setClear] = useState<number | null>(null);
  useLayoutEffect(() => {
    const box = main.current;
    if (!box) return;
    const occupied = beside > 0 ? (sheet ? SHEET_CLEAR : 32) + beside + 6 : sheet ? SHEET_CLEAR : null;
    const measure = () => {
      setClear(occupied !== null ? Math.max(32, box.getBoundingClientRect().right - (window.innerWidth - occupied)) : null);
    };
    measure();
    // `clear` moves the observed box: a frame later, not inside the delivery.
    let frame = 0;
    const watch = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    });
    watch.observe(box);
    window.addEventListener("resize", measure);
    return () => {
      watch.disconnect();
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", measure);
    };
  }, [sheet, beside]);

  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.metaKey && event.shiftKey && event.key.toLowerCase() === "a") {
        event.preventDefault();
        setAgent((on) => !on);
      }
      // An open sheet takes Escape first; a pick or filter takes it before the window's keymap, bound earlier, leaves for the desk.
      if (event.key === "Escape" && !sheet && (filter !== null || chosen !== null)) {
        event.preventDefault();
        morph(() => (setFilter(null), pick(null)));
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [sheet, filter, chosen]);

  // The class bar scrolls sideways only while its tabs overflow the column (`data-over`); then the picked tab scrolls
  // whole into it, the page never moving. Measured again on any resize of the column or the tabs.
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
    // `fit` writes layout the observed column and track depend on (`data-over`, the bar's scroll): a frame later, not inside the delivery.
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

  if (board && step === "agent") {
    return (
      <div className="connections" data-eid="connections">
        <div className="connections-main">
          <div className="connections-page agent-step" data-eid="agentapps.step">
            <h1 tabIndex={-1} data-eid="page.title">
              {AGENT_STEP.title}
            </h1>
            <p className="purpose" data-eid="page.purpose">
              {AGENT_STEP.say}
            </p>
            <AgentApps few={4} />
          </div>
        </div>
      </div>
    );
  }

  if (node.error) {
    return (
      <div className="center ground" data-eid="connections">
        <div className="t-title">Taji could not read what your providers offer.</div>
        <span className="num ink2">{node.error.message}</span>
      </div>
    );
  }

  const lens = () => setAgent(true);
  const back = () => morph(() => pick(null));
  const pickTab = (next: string) => morph(() => setCls(next));
  const pickView = (next: View) => {
    setViewTab(next);
    morph(() => setView(next));
  };
  // The user's links; the keyless providers every device reads are counted apart, so a fresh install says 0 linked.
  const linkedCount = linkedByUser(rows);
  const freeOn = keylessOn(rows);
  // `providers` answers in the kernel's order; the sort keeps it within each group.
  const listed = rows.toSorted((a, b) => Number(b.linked) - Number(a.linked));
  const vaultState = link?.vault?.state;
  const here = all.filter((cap) => cap.cls === cls);
  const offers = picked ? here.filter((cap) => could(cap, picked)) : [];
  const missing = offers.filter((cap) => !covered(cap, rows)).length;
  const features = picked && plugins ? readies(plugins, picked.key, cls) : [];
  const first = !!offered && linkedByUser(rows) === 0 && page === null && provider === null && !compare;
  const vaultList = (
    <Card>
      <div data-eid="vault.list">
        <Table
          columns={vaultColumns}
          rows={[{ line: vaultLine, state: vaultState }]}
          rowKey={() => "vault"}
          empty=""
          selected={page === "vault" ? "vault" : null}
          onRow={() => morph(() => (setFilter(null), pick({ kind: "vault" })))}
          rowProps={() => ({ "data-eid": "vault.row" })}
        />
      </div>
      <Remote />
      <RecorderRow selected={page === "recorder"} onPick={() => morph(() => (setFilter(null), pick({ kind: "recorder" })))} />
      <OpenAtLogin />
    </Card>
  );

  return (
    <div className="connections" data-eid="connections" data-caps={all.length} data-agent={agent ? "on" : "off"}>
      <div className="connections-main" ref={main} style={clear !== null ? { paddingRight: clear } : undefined}>
        <div className="connections-page">
          <div className="connections-head" data-eid="connections.head">
            <h1 tabIndex={-1} data-eid="page.title">{board ? LINK_STEP : "Connections"}</h1>
            {!board && offered && (
              <span className="sum" data-eid="connections.sum">
                {[linkedCount > 0 && `${linkedCount} linked`, freeOn > 0 && `${freeOn} free data ${freeOn === 1 ? "source" : "sources"} on`].filter(Boolean).join(" · ")}
              </span>
            )}
            {!board && <TermsLink eid="connections.terms" />}
          </div>
          {!first && !board && (
            <p className="purpose" data-eid="page.purpose">
              Link a provider and what it unlocks turns green. Every mark is something your agent can read.
            </p>
          )}
          {first ? (
            <FirstLink node={offered!} panels={panels.data} link={link} rows={rows} vault={vaultList} board={board} onAgent={onAgent} onCompare={() => setCompare(true)} />
          ) : (
          <div className="grid">
            <section className="providers">
              {!board && vaultList}
              {linkedByUser(rows) === 0 && offered && (
                <p className="none-linked" data-eid="prov.none">
                  {board ? (
                    "Nothing linked yet. Link one below, or ask your agent to."
                  ) : (
                    <>
                      Nothing linked yet. Link one below, ask your agent to, or run <code className="code">taji-link</code> in a terminal.
                    </>
                  )}
                </p>
              )}
              <Card>
                <div id="prov" data-eid="prov.list">
                  <Table
                    columns={columns}
                    rows={listed}
                    rowKey={(row) => row.key}
                    empty=""
                    selected={page ?? provider}
                    group={(row) => (row.linked ? "Linked" : "Available")}
                    onRow={(row) =>
                      morph(() => {
                        pick(row.linked ? { kind: "provider", key: row.key } : null);
                        setFilter(row.linked || provider === row.key ? null : row.key);
                      })
                    }
                    rowProps={(row) => ({ className: "prov", "data-eid": `prov.${row.key}`, "data-linked": String(row.linked), "data-off": String(row.linked && !row.on) })}
                  />
                </div>
              </Card>
              {!board && (
                <>
                  <div className="hint" data-eid="prov.hint">
                    Taji's own simulator is always yours.
                  </div>
                  <Channels board={board} />
                  <Voice board={board} />
                  <AgentApps />
                </>
              )}
            </section>
            <Tabs.Root
              id="classes"
              className="classes"
              value={cls}
              onValueChange={pickTab}
            >
              <Card className="classes-card">
                {page === null && (
                  <div className="class-bar" ref={setBar}>
                    <TabBar
                      value={cls}
                      label="Instrument classes"
                      eid="tabs"
                      tabs={CLASSES.map((c) => ({ value: c.id, name: c.name, eid: `tab.${c.id}` }))}
                    />
                  </div>
                )}
                {page === null && (
                  <div className="sec-head">
                    <h2 className="flip-title">
                      <Flip faces={VIEWS} value={viewTab} onValueChange={pickView} eid="view.flip" />
                    </h2>
                    <button type="button" className="node" onClick={lens} data-eid={`connections.${cls}.${view}.node`}>
                      As your agent reads it
                    </button>
                  </div>
                )}
                <div className="morph" ref={stage}>
                  <div className="morph-content" ref={stageContent}>
                    {page === "vault" && <VaultPage link={link} onBack={back} />}
                    {page === "recorder" && <RecorderPage onBack={back} />}
                    {page !== null && page !== "vault" && page !== "recorder" && offered && panels.data && (
                      <ProviderPage
                        key={page}
                        provider={page}
                        kind={rows.find((row) => row.key === page)!.kind}
                        link={link}
                        node={offered}
                        panels={panels.data}
                        onBack={back}
                        onMatrix={(key) => morph(() => (pick(null), setFilter(key)))}
                      />
                    )}
                    {page === null && picked && (
                      <Button size="small" aria-pressed onClick={() => morph(() => (pick(null), setFilter(null)))} className="filter-chip" data-eid="connections.filter">
                        {`${picked.label}: offers ${offers.length} here`}
                        {missing > 0 && `, ${missing} you don't have yet`}
                        <X size={16} strokeWidth={1.75} aria-hidden />
                      </Button>
                    )}
                    {page === null && features.length > 0 && (
                      <p className="features" data-eid="connections.features">
                        {`Plugin features it adds: ${features.join(", ")}`}
                      </p>
                    )}
                    <div className="panels" hidden={page !== null}>
                      {CLASSES.map((c) => (
                        <Tabs.Panel
                          key={c.id}
                          value={c.id}
                          keepMounted
                          className={`panel${cls === c.id ? " on" : ""}`}
                          data-cls={c.id}
                          data-eid={`cap.${c.id}`}
                        >
                          {offered && (opened || ready) ? (
                            <ClassPanel
                              node={offered}
                              cls={c.id}
                              all={all}
                              rows={rows}
                              provider={provider}
                              cov={cls === c.id ? classCov.data : undefined}
                              refused={cls === c.id && classCov.data === undefined ? classCov.error : null}
                              fresh={fresh.data?.rows ?? []}
                              view={view}
                              panels={panels.data}
                            />
                          ) : formsRefused ? (
                            <p className="class-none" data-eid={`cap.${c.id}.refused`}>
                              {`Taji could not read its link forms: ${formsRefused instanceof Refused ? refusalLine(formsRefused.status, formsRefused.body) : formsRefused.message}`}
                            </p>
                          ) : (
                            <div className="class-frame" data-eid={`cap.${c.id}.frame`} aria-busy="true" />
                          )}
                        </Tabs.Panel>
                      ))}
                    </div>
                  </div>
                  <canvas className="morph-gl" ref={stageCanvas} hidden />
                </div>
              </Card>
            </Tabs.Root>
          </div>
          )}
        </div>
      </div>
      {agent && (
        <Agent
          onClose={() => setAgent(false)}
          reads={[
            { call: "read read/link", body: link },
            { call: `read read/data/coverage/${cls}`, body: classCov.data },
            { call: "read read/data/freshness", body: fresh.data },
            { call: "read read/data/coverage", body: node.data },
            { call: "read read/data/panels", body: panels.data },
          ]}
        />
      )}
    </div>
  );
}

function ClassPanel(props: {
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

  // A picked provider is the only column on the page.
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
        <Act className="vr-act more" eid={eid} onClick={() => {
          const el = tbl();
          if (!el) return;
          // The chip leaves once nothing hides, so focus goes to the first head it brings in (its tip's trigger) before it does.
          past(el)[0]?.querySelector<HTMLElement>("[tabindex]")?.focus({ preventScroll: true });
          el.scrollTo({ left: el.scrollWidth, behavior: "smooth" });
        }}>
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

/** A provider's column head: its mark alone, its tip (the list's) for the reader, the agent and the hover. */
function Head({ row, node, panels }: { row: ProviderRow; node: CoverageNode; panels: PanelsNode | undefined }) {
  const logo = markOf(row.key);
  return (
    <th scope="col" className="c" aria-label={row.label} data-eid={`head.${row.key}`}>
      <ProviderTip label={row.label} lines={tipLines(row, node, panels)} side="bottom">
        <span className="prov-head">
          {logo ? (
            <img className="prov-logo" src={logo.src} style={{ height: logo.height }} alt={row.label} />
          ) : (
            // A provider with no mark of its own wears Taji's, as in the provider list.
            <span role="img" aria-label={row.label} className="prov-mark">
              <Mark size={20} />
            </span>
          )}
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

type VaultRow = { line: string; state: string | undefined };
const vaultCol = createColumnHelper<typeof features, VaultRow>();
/** The vault's one row: its state, then Settings (the row's own pick) or Seal. */
const vaultColumns = vaultCol.columns([
  vaultCol.display({
    id: "name",
    header: "",
    cell: (c) => (
      <span className="prov-id">
        <span className="prov-name">Vault</span>
        <span className="prov-cap" data-eid="vault.row.state">
          {c.row.original.line}
        </span>
      </span>
    ),
  }),
  vaultCol.display({
    id: "act",
    header: "",
    meta: { width: "120px" },
    cell: (c) =>
      c.row.original.state === "unlocked" || c.row.original.state === "locked" ? (
        <Button variant="glass" size="small" data-eid="vault.settings">
          Settings
        </Button>
      ) : (
        <Button
          variant="glass"
          size="small"
          data-eid="vault.settings"
          onClick={(event) => {
            event.stopPropagation();
            openLink("vault");
          }}
        >
          Seal
        </Button>
      ),
  }),
]);

const provider = createColumnHelper<typeof features, ProviderRow>();
/** The providers as records: the logo and the name, then Link, Linked, or its rows' state while none is bound. */
const providerColumns = (link: LinkNode | undefined, node: CoverageNode | undefined, panels: PanelsNode | undefined) =>
  provider.columns([
    provider.display({ id: "name", header: "Provider", cell: (c) => <ProviderName row={c.row.original} node={node} panels={panels} /> }),
    provider.display({
      id: "link",
      header: "",
      cell: (c) => <ProviderLink row={c.row.original} state={rowsState(accountsOf(link, c.row.original.key))} env={link?.venues?.[c.row.original.key]?.source === "env"} />,
    }),
  ]);

/** A provider's tip, in the list and over its matrix head: its plan, what it is, what it does. */
function tipLines(row: ProviderRow, node: CoverageNode | undefined, panels: PanelsNode | undefined) {
  const detail = isFree(row.key)
    ? "Free"
    : row.linked && row.tier
      ? TIER_LABEL[row.tier]
      : undefined;
  return [detail, panels && aboutOf(panels, row.key), node && offerLine(node, row.key)].filter((line): line is string => !!line);
}

function ProviderName({ row, node, panels }: { row: ProviderRow; node: CoverageNode | undefined; panels: PanelsNode | undefined }) {
  const logo = markOf(row.key);
  const lines = tipLines(row, node, panels);
  return (
    <span className="prov-id">
      <ProviderTip label={row.label} lines={lines}>
        <span className="prov-name">
          {logo ? (
            <img className="prov-logo" src={logo.src} style={{ height: logo.height * LIST_LOGO }} alt="" data-eid={`prov.${row.key}.logo`} />
          ) : (
            <span className="prov-mark">
              <Mark size={24} />
            </span>
          )}
          {row.label}
        </span>
      </ProviderTip>
      {row.linked && row.form && !row.on && <span className="prov-sub">Data off</span>}
      {row.unseated && (
        <span className="prov-sub" data-eid={`prov.${row.key}.reason`}>
          {row.unseated}
        </span>
      )}
    </span>
  );
}

function ProviderLink({ row, state, env }: { row: ProviderRow; state: AccountRow["state"] | null; env: boolean }) {
  const flows = useNode<FlowsNode>("flows").data;
  if (row.unseated) return <RowState state="not_running" />;
  const hand = handedOf(flows, row.key);
  if (hand) return <HandRow flow={hand} />;
  if (row.linked && (state === "connecting" || state === "locked" || state === "failed")) return <RowState state={state} />;
  return <ProviderSwitch row={row} env={env} />;
}

/**
 * With nothing linked: a glass tile per provider (Brokerages, Data only, Already on), each the logo, the name (its tip
 * says what it trades and serves) and one Link, none on a keyless one; then the routes besides the window. On the first
 * run's board, only its few picks and See all. Compare (See all) shows the page's list and matrix. The title row ends in
 * the agent's act on the kernel's `first` flow: Ask while it serves a prompt and nothing is handed, its pill once handed.
 */
function FirstLink(props: { node: CoverageNode; panels: PanelsNode | undefined; link: LinkNode | undefined; rows: ProviderRow[]; vault: ReactNode; board: boolean; onAgent: () => void; onCompare: () => void }) {
  const { node, panels, link, rows, vault, board, onAgent, onCompare } = props;
  const served = useNode<FormsNode>("link/forms").data?.forms ?? [];
  const flows = useNode<FlowsNode>("flows").data;
  const first = flows?.first;
  const agents = useAgents(first);
  const [said, say] = useSaid();
  // Ask's 200, held until the read serves a hand: a second press while `changed flows` is in flight would start a second chat.
  const [held, hold] = useState<Hand | null>(null);
  const anyHanded = flows !== undefined && Object.values(flows).some((flow) => flow.hand);
  useEffect(() => {
    if (anyHanded) hold(null);
  }, [anyHanded]);
  // One pill on the board: a hand-off on any form's flow stands on its card, so the head draws nothing.
  const act = first?.hand ? (
    <HandRow flow={first} onPress={onAgent} />
  ) : !first || anyHanded ? null : held ? (
    <HandRow flow={{ ...first, hand: held }} onPress={onAgent} />
  ) : agents?.length ? (
    <Ask
      flow={first}
      rows={agents}
      eid="first.agent"
      onRefused={say}
      onAsked={(hand) => {
        hold(hand);
        onAgent();
      }}
    />
  ) : null;
  const anyPaper = rows.some((row) => row.form && paperOnly(served, row.key));
  const card = (row: ProviderRow) => {
    const stages = stagesOf(link, row.key, served);
    const form = stages.length ? formFor(row.key, stages[0]!.env, served) : row.form;
    const hand = handedOf(flows, row.key);
    return (
      <li key={row.key}>
        <Card className="fl-card" data-eid={`first.${row.key}`}>
          <ProviderTip label={row.label} lines={tipLines(row, node, panels)} side="bottom" align="start">
            <span className="prov-name" data-eid={`first.${row.key}.name`}>
              {markOf(row.key) && <img className="prov-logo" src={markOf(row.key)!.src} style={{ height: markOf(row.key)!.height }} alt="" />}
              {row.label}
              {form && isFree(row.key) && <span className="tier">(Free)</span>}
            </span>
          </ProviderTip>
          {hand ? (
            <span className="fl-hand">
              <HandRow flow={hand} />
            </span>
          ) : form ? (
            <span className="fl-acts">
              <Button
                variant="glass"
                size="small"
                data-eid={`first.${row.key}.${form}`}
                data-form={form}
                aria-label={`Link ${row.label}`}
                onClick={() => openLink(form)}
              >
                Link
              </Button>
            </span>
          ) : null}
        </Card>
      </li>
    );
  };
  const linkable = rows.filter((row) => row.form && row.kind === "venue");
  const picks = [...PICKED.flatMap((key) => linkable.filter((row) => row.key === key)), ...linkable.filter((row) => !PICKED.includes(row.key))].slice(0, PICKS);
  if (board) {
    return (
      <div className="first-link" data-eid="first.link">
        {act && <div className="fl-head">{act}</div>}
        <Said as="p" className="fl-sub" said={said}>
          {anyPaper && "Start on paper where you can. "}Your keys stay sealed on this device.
        </Said>
        <ul className="fl-grid" data-eid="first.picks">
          {picks.map(card)}
        </ul>
        <Button variant="glass" size="small" className="fl-compare" data-eid="first.compare" onClick={onCompare}>
          See all
        </Button>
        {!act && (
          <p className="hint" data-eid="first.route">
            Or ask your agent to link one.
          </p>
        )}
      </div>
    );
  }
  const groups = [
    { eid: "first.brokerages", title: "Brokerages", say: "Trade through one. Its market data comes with it.", some: rows.filter((row) => row.form && row.kind === "venue") },
    { eid: "first.data", title: "Data only", say: undefined, some: rows.filter((row) => row.form && row.kind === "data") },
    { eid: "first.on", title: "Already on", say: "No key needed.", some: rows.filter((row) => !row.form && row.linked) },
  ].filter((group) => group.some.length > 0);
  return (
    <div className="first-link" data-eid="first.link">
      <div className="fl-vault">{vault}</div>
      <div className="fl-head">
        <h2 className="fl-title">Link your first provider</h2>
        {act}
      </div>
      <Said as="p" className="fl-sub" said={said}>
        {anyPaper && "Start on paper where you can. "}Your keys stay sealed in your vault on this device.
      </Said>
      {groups.map(({ eid, title, say, some }) => (
        <section key={eid} data-eid={eid}>
          <h3 className="fl-group">
            {title}
            {say && <span className="fl-group-say">{say}</span>}
          </h3>
          <ul className="fl-grid">{some.map(card)}</ul>
        </section>
      ))}
      <Button variant="glass" size="small" className="fl-compare" data-eid="first.compare" onClick={onCompare}>
        Compare what each offers
      </Button>
      <div className="fl-chan">
        <Channels board={board} />
        <Voice board={board} />
        <AgentApps />
      </div>
      <p className="hint" data-eid="first.route">
        {act ? (
          "Taji's own simulator is always yours."
        ) : (
          <>
            Or ask your agent to link one, or run <code className="code">taji-link</code> in a terminal. Taji's own simulator is always yours.
          </>
        )}
      </p>
    </div>
  );
}
