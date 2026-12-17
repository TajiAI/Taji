// Connections: the user's providers, channels, phone and agent apps, and beside them the right column: a linked
// provider's page, or the coverage matrix (`Compare`, Matrix.tsx) behind its Compare coverage act. This device's settings
// are Settings' (ui/src/settings). Every figure is `data/coverage` and `link`; the page holds only the pick, the class
// and the lens, and takes no secret.
import { createColumnHelper } from "@tanstack/react-table";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import Agent from "../data/Agent";
import type { Coverage } from "../data/model";
import type { FreshRow } from "@taji/kit/connections/fresh";
import { isFree, type FormsNode } from "../link/forms";
import Mark from "@taji/kit/shell/Mark";
import { openLink, useLinkOpen } from "../link/Sheet";
import Ask, { useAgents } from "../link/Ask";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Button } from "@taji/kit/liquikit/button";
import { useNode, type AccountRow, type LinkNode } from "@taji/plugin";
import { rowsState } from "@taji/plugin/window";
import { onPhone } from "@taji/plugin/host";
import Table, { features } from "@taji/kit/table/Table";
import Card from "@taji/kit/ui/Card";
import { useMorph } from "@taji/kit/ui/morph";
import { markOf } from "@taji/kit/book/AccountFace";
import {
  accountsOf,
  caps as capsOf,
  CLASSES,
  formFor,
  paperOnly,
  stagesOf,
  keylessOn,
  linkedByUser,
  providers,
  type CoverageNode,
  type PanelsNode,
  type Picked,
  type PluginKind,
  type ProviderRow,
} from "./model";
import Channels, { LIST_LOGO } from "./Channels";
import AgentApps from "./AgentApps";
import Remote from "./Remote";
import ProviderPage from "./Provider";
import ProviderSwitch from "./ProviderSwitch";
import ProviderTip from "./ProviderTip";
import { Compare, tipLines } from "./Matrix";
import { handedOf, type FlowsNode, type Hand } from "../link/flows";
import RowState, { HandRow } from "./RowState";
import TermsLink from "./Terms";
import { useSheetClear } from "./clear";
import "./page.css";
import { openedQuery } from "../shell/asked";

const OPENED = openedQuery();
/** An ask for a provider opens on its page, never on the first link's cards. */
const ASKED = OPENED.has("provider");

// ── what the right column shows: the page's own pick, or the address's; `class=` alone, or `compare=1`, is the matrix ──
let shown: Picked = OPENED.get("provider")
  ? { kind: "provider", key: OPENED.get("provider")! }
  : OPENED.get("compare") === "1" || OPENED.has("class")
    ? { kind: "compare" }
    : null;
const heard = new Set<() => void>();
/** Shows `next` in the right column; the module's, so a test or a later opener can set it before the page mounts. */
export const pick = (next: Picked) => {
  shown = next;
  for (const wake of heard) wake();
};
const listen = (wake: () => void) => {
  heard.add(wake);
  return () => void heard.delete(wake);
};

/** `onAgent`: the host's act that shows the Agent's chat, the one the sheet's Ask ends in. */
export default function Connections({ link, onAgent }: { link: LinkNode | undefined; onAgent: () => void }) {
  const node = useNode<CoverageNode>("data/coverage");
  const panels = useNode<PanelsNode>("data/panels");
  const fresh = useNode<{ rows: FreshRow[] }>("data/freshness");
  const main = useRef<HTMLDivElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const stageContent = useRef<HTMLDivElement>(null);
  const stageCanvas = useRef<HTMLCanvasElement>(null);

  const asked = OPENED.get("class");
  const [cls, setCls] = useState<string>(CLASSES.some((c) => c.id === asked) ? asked! : "equity");
  const chosen = useSyncExternalStore(listen, () => shown, () => shown);
  const [agent, setAgent] = useState(OPENED.get("agent") === "1");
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
  const page = chosenRow?.linked ? chosenRow.key : null;
  const comparing = chosen?.kind === "compare";
  const prevPage = useRef<string | null>(page);
  const prevComparing = useRef(comparing);
  useEffect(() => {
    const was = prevPage.current;
    prevPage.current = page;
    if (was && page === null) document.querySelector<HTMLElement>(`[data-eid="prov.${was}"]`)?.focus();
  }, [page]);
  // Leaving the matrix returns focus to the act that opened it.
  useEffect(() => {
    if (prevComparing.current && !comparing && page === null) document.querySelector<HTMLElement>('[data-eid="prov.compare"]')?.focus();
    prevComparing.current = comparing;
  }, [comparing, page]);
  // The intro forms the panel once its sheet has the class's dates. Until then each class panel is its empty frame,
  // shown.
  const ready = !!offered && (classCov.data !== undefined || !!classCov.error);
  // Latched at the first `ready`: a tab's later wait on its sheet keeps the panel, as it always has.
  const [opened, setOpened] = useState(false);
  if (ready && !opened) setOpened(true);
  const morph = useMorph(stage, stageContent, stageCanvas, ready, page === null);
  const columns = useMemo(() => providerColumns(link, node.data, panels.data), [link, node.data, panels.data]);

  const sheet = useLinkOpen() && !onPhone();
  const clear = useSheetClear(main);

  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.metaKey && event.shiftKey && event.key.toLowerCase() === "a") {
        event.preventDefault();
        setAgent((on) => !on);
      }
      // An open sheet takes Escape first; a pick takes it before the window's keymap, bound earlier, leaves for the desk.
      if (event.key === "Escape" && !sheet && chosen !== null) {
        event.preventDefault();
        morph(() => pick(null));
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [sheet, chosen]);

  if (node.error) {
    return (
      <div className="center ground" data-eid="connections">
        <div className="t-title">Taji could not read what your providers offer.</div>
        <span className="num ink2">{node.error.message}</span>
      </div>
    );
  }

  const back = () => morph(() => pick(null));
  // The user's links; the keyless providers every device reads are counted apart, so a fresh install says 0 linked.
  const linkedCount = linkedByUser(rows);
  const freeOn = keylessOn(rows);
  // `providers` answers in the kernel's order; the sort keeps it within each group.
  const listed = rows.toSorted((a, b) => Number(b.linked) - Number(a.linked));
  const first = !!offered && linkedByUser(rows) === 0 && chosen === null && !ASKED;
  const remote = (
    <Card>
      <Remote />
    </Card>
  );

  return (
    <div className="connections" data-eid="connections" data-caps={all.length} data-agent={agent ? "on" : "off"}>
      <div className="connections-main" ref={main} style={clear !== null ? { paddingRight: clear } : undefined}>
        <div className="connections-page">
          <div className="connections-head" data-eid="connections.head">
            <h1 tabIndex={-1} data-eid="page.title">Connections</h1>
            {offered && (
              <span className="sum" data-eid="connections.sum">
                {[linkedCount > 0 && `${linkedCount} linked`, freeOn > 0 && `${freeOn} free data ${freeOn === 1 ? "source" : "sources"} on`].filter(Boolean).join(" · ")}
              </span>
            )}
            <TermsLink eid="connections.terms" />
          </div>
          {!first && (
            <p className="purpose" data-eid="page.purpose">
              Link a provider and what it unlocks turns green. Every mark is something your agent can read.
            </p>
          )}
          {first ? (
            <FirstLink node={offered!} panels={panels.data} link={link} rows={rows} remote={remote} onAgent={onAgent} onCompare={() => pick({ kind: "compare" })} />
          ) : (
          <div className="grid">
            <section className="providers">
              {remote}
              {linkedByUser(rows) === 0 && offered && (
                <p className="none-linked" data-eid="prov.none">
                  Nothing linked yet. Link one below, ask your agent to, or run <code className="code">taji-link</code> in a terminal.
                </p>
              )}
              <Card>
                <div id="prov" data-eid="prov.list">
                  <Table
                    columns={columns}
                    rows={listed}
                    rowKey={(row) => row.key}
                    empty=""
                    selected={page}
                    group={(row) => (row.linked ? "Linked" : "Available")}
                    // An unlinked provider has no page yet.
                    onRow={(row) => row.linked && morph(() => pick({ kind: "provider", key: row.key }))}
                    rowProps={(row) => ({ className: "prov", "data-eid": `prov.${row.key}`, "data-linked": String(row.linked), "data-off": String(row.linked && !row.on) })}
                  />
                </div>
              </Card>
              <div className="hint" data-eid="prov.hint">
                Taji's own simulator is always yours.
              </div>
              <Channels />
              <AgentApps />
            </section>
            <section className="classes">
              <Card className="classes-card">
                {/* The act is the column's frame, not data the intro forms: outside the stage, never veiled. */}
                {page === null && !comparing && (
                  <div className="compare-open">
                    <p className="compare-say">Which provider trades and serves each instrument class, side by side.</p>
                    <Button variant="glass" size="small" data-eid="prov.compare" onClick={() => morph(() => pick({ kind: "compare" }))}>
                      Compare coverage
                    </Button>
                  </div>
                )}
                <div className="morph" ref={stage}>
                  <div className="morph-content" ref={stageContent}>
                    {page !== null && offered && panels.data && (
                      <ProviderPage
                        key={page}
                        provider={page}
                        kind={rows.find((row) => row.key === page)!.kind}
                        link={link}
                        node={offered}
                        panels={panels.data}
                        onBack={back}
                        onMatrix={() => morph(() => pick({ kind: "compare" }))}
                      />
                    )}
                    {page === null && comparing && (
                        <Compare
                          node={offered || undefined}
                          all={all}
                          rows={rows}
                          panels={panels.data}
                          fresh={fresh.data?.rows ?? []}
                          cls={cls}
                          onCls={(next) => morph(() => setCls(next))}
                          cov={{ data: classCov.data, error: classCov.error }}
                          ready={opened || ready}
                          formsRefused={formsRefused}
                          onLens={() => setAgent(true)}
                          onBack={back}
                        />
                    )}
                  </div>
                  <canvas className="morph-gl" ref={stageCanvas} hidden />
                </div>
              </Card>
            </section>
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
 * says what it trades and serves) and one Link, none on a keyless one; then the routes besides the window. Compare shows
 * the page's list and matrix. The title row ends in
 * the agent's act on the kernel's `first` flow: Ask while it serves a prompt and nothing is handed, its pill once handed.
 */
function FirstLink(props: { node: CoverageNode; panels: PanelsNode | undefined; link: LinkNode | undefined; rows: ProviderRow[]; remote: ReactNode; onAgent: () => void; onCompare: () => void }) {
  const { node, panels, link, rows, remote, onAgent, onCompare } = props;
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
  // One pill: a hand-off on any form's flow stands on its card, so the head draws nothing.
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
  const groups = [
    { eid: "first.brokerages", title: "Brokerages", say: "Trade through one. Its market data comes with it.", some: rows.filter((row) => row.form && row.kind === "venue") },
    { eid: "first.data", title: "Data only", say: undefined, some: rows.filter((row) => row.form && row.kind === "data") },
    { eid: "first.on", title: "Already on", say: "No key needed.", some: rows.filter((row) => !row.form && row.linked) },
  ].filter((group) => group.some.length > 0);
  return (
    <div className="first-link" data-eid="first.link">
      <div className="fl-vault">{remote}</div>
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
        <Channels />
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
