// Connections: a showcase of everything Taji reaches. A headline, then a bento of cards (Cards.tsx): the Your agent hero,
// then Brokerages and Market data, their rows each a provider, Channels and Your phone. A provider's page, or
// the coverage matrix (`Compare`, Matrix.tsx) behind Market data's Compare coverage act, opens in place of the cards,
// with Back and Esc. This device's settings are Settings' (ui/src/settings). Every figure is `data/coverage` and `link`;
// the page holds only the pick, the class and the lens, and takes no secret.
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import Agent from "../data/Agent";
import type { Coverage } from "../data/model";
import type { Freshness } from "@taji/kit/connections/fresh";
import type { FormsNode } from "../link/forms";
import { useLinkOpen } from "../link/Sheet";
import { useNode, type LinkNode } from "@taji/plugin";
import { onPhone } from "@taji/plugin/host";
import { is } from "@taji/kit/shell/keymap";
import { caps as capsOf, CLASSES, providers, type CoverageNode, type DownProvider, type PanelsNode, type Picked } from "./model";
import ProviderPage from "./Provider";
import { Compare } from "./Matrix";
import { AgentCard, Brokerages, ChannelsCard, MarketData, PhoneCard, type Carded, type CardsData } from "./Cards";
import TermsLink from "./Terms";
import { useSheetClear } from "./clear";
import "./page.css";
import { openedQuery } from "../shell/asked";

const OPENED = openedQuery();

// ── what shows in place of the cards: the page's own pick, or the address's; `class=` alone, or `compare=1`, is the matrix ──
let shown: Picked = OPENED.get("provider")
  ? { kind: "provider", key: OPENED.get("provider")! }
  : OPENED.get("compare") === "1" || OPENED.has("class")
    ? { kind: "compare" }
    : null;
const heard = new Set<() => void>();
/** Shows `next` in place of the cards; the module's, so a test or a later opener can set it before the page mounts. */
export const pick = (next: Picked) => {
  shown = next;
  for (const wake of heard) wake();
};
const listen = (wake: () => void) => {
  heard.add(wake);
  return () => void heard.delete(wake);
};
/** A visit's pick ends with it: each entry lands on the cards, the address's page the opening one alone. */
let leaving: ReturnType<typeof setTimeout> | undefined;

/** `onAgent`: the host's act that shows the Agent's chat, the one the sheet's Ask ends in. */
export default function Connections({ link, onAgent }: { link: LinkNode | undefined; onAgent: () => void }) {
  const node = useNode<CoverageNode>("data/coverage");
  // Cleared on leaving, a tick late: StrictMode's dev unmount and remount, back to back, keeps the pick.
  useEffect(() => {
    clearTimeout(leaving);
    return () => {
      leaving = setTimeout(() => void (shown = null));
    };
  }, []);
  const panels = useNode<PanelsNode>("data/panels");
  const fresh = useNode<Freshness>("data/freshness");
  const main = useRef<HTMLDivElement>(null);

  const asked = OPENED.get("class");
  const [cls, setCls] = useState<string>(CLASSES.some((c) => c.id === asked) ? asked! : "equity");
  const chosen = useSyncExternalStore(listen, () => shown, () => shown);
  const [agent, setAgent] = useState(OPENED.get("agent") === "1");
  const all = useMemo(() => (node.data ? capsOf(node.data) : []), [node.data]);
  const formsRead = useNode<FormsNode>("link/forms");
  const forms = formsRead.data?.forms;
  const plugins = useNode<Carded[]>("plugins").data;
  const down = useNode<{ down: DownProvider[] }>("data/liveness").data?.down;
  // The hero is drawn unless this build lists no agent platform; then Brokerages takes its row.
  const hero = useNode<{ platforms: unknown[] | null }>("agent").data?.platforms !== null;
  // A refused forms read leaves no row a door: each card and class panel says why, never its frame.
  const formsRefused = formsRead.error && !forms ? formsRead.error : null;
  // The rows are in hand once the offer, the link forms (each row's door) and the plugin rows (their order and kind) all are.
  const offered = forms && plugins && node.data;
  const rows = useMemo(() => (offered ? providers(offered, link, forms, plugins, down) : null), [offered, link, forms, plugins, down]);
  const chosenRow = chosen?.kind === "provider" ? rows?.find((row) => row.key === chosen.key) : undefined;
  const page = chosenRow ? chosenRow.key : null;
  const comparing = page === null && chosen?.kind === "compare";
  // A class's sheet is Compare's and the lens's alone: the cards and a provider's page (its own read) never ask it.
  const classCov = useNode<Coverage>(comparing || agent ? `data/coverage/${cls}` : null);
  // Back returns focus to what opened the page: the row's open, or the Compare act.
  const opener = useRef<string | null>(null);
  if (page !== null) opener.current = `prov.${page}.open`;
  else if (comparing) opener.current = "prov.compare";
  const open = page !== null || comparing;
  useEffect(() => {
    if (open || opener.current === null) return;
    document.querySelector<HTMLElement>(`[data-eid="${opener.current}"]`)?.focus();
    opener.current = null;
  }, [open]);
  // The intro forms the panel once its sheet has the class's dates. Until then each class panel is its empty frame, shown.
  const ready = !!offered && (classCov.data !== undefined || !!classCov.error);
  // Latched at the first `ready`: a tab's later wait on its sheet keeps the panel, as it always has.
  const [opened, setOpened] = useState(false);
  if (ready && !opened) setOpened(true);

  const sheet = useLinkOpen() && !onPhone();
  const clear = useSheetClear(main);

  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (is(event, "agentLens")) {
        event.preventDefault();
        setAgent((on) => !on);
      }
      // An open sheet takes Escape first; a pick takes it before the window's keymap, bound earlier, leaves for the desk.
      if (event.key === "Escape" && !sheet && chosen !== null) {
        event.preventDefault();
        pick(null);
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

  const back = () => pick(null);
  const cards: CardsData = {
    rows,
    link,
    forms: forms ?? [],
    formsRefused,
    plugins,
    panels: panels.data,
    fresh: fresh.data?.rows ?? [],
    delays: fresh.data?.delays ?? {},
    onOpen: (key) => pick({ kind: "provider", key }),
  };

  return (
    <div className="connections" data-eid="connections" data-caps={all.length} data-agent={agent ? "on" : "off"}>
      <div className="connections-main" ref={main} style={clear !== null ? { paddingRight: clear } : undefined}>
        <div className="connections-page">
          {page !== null && offered && panels.data ? (
            <ProviderPage
              key={page}
              row={chosenRow!}
              link={link}
              node={offered}
              panels={panels.data}
              rows={rows ?? []}
              all={all}
              fresh={fresh.data?.rows ?? []}
              plugins={plugins ?? []}
              cls={cls}
              onBack={back}
            />
          ) : comparing ? (
            <Compare
              node={offered || undefined}
              all={all}
              rows={rows ?? []}
              panels={panels.data}
              fresh={fresh.data?.rows ?? []}
              cls={cls}
              onCls={setCls}
              cov={{ data: classCov.data, error: classCov.error }}
              ready={opened || ready}
              formsRefused={formsRefused}
              onLens={() => setAgent(true)}
              onBack={back}
            />
          ) : (
            <>
              <div className="connections-head" data-eid="connections.head">
                <h1 tabIndex={-1} data-eid="page.title">
                  Trade with your agent, everywhere you work
                </h1>
              </div>
              <div className="bento">
                <AgentCard />
                <Brokerages data={cards} onAgent={onAgent} wide={!hero} />
                <MarketData data={cards} onCompare={() => pick({ kind: "compare" })} />
                <ChannelsCard />
                <PhoneCard />
              </div>
              <p className="cx-foot" data-eid="connections.foot">
                Taji's own simulator is always yours. · <TermsLink eid="connections.terms" />
              </p>
            </>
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
