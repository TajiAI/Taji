// A first run's whole window: the welcome, then Connections with no shell around it (where the Agent may dock beside
// the link sheet) in two steps, the agent apps then a few providers, until the user continues to the charts. On an unsealed vault the welcome is the page's hero and Get
// started: it asks nothing, so it is not the sheet's view, and the vault is sealed at the first Link. On a locked one it
// is the sheet's view, `form=welcome` (`ui/src/sheet/Welcome.tsx`), unlocking over the empty stage drawn here; a view
// that failed to open or closed with the vault still locked leaves one line here and Retry. A browser tab, which has no
// view, draws the hero and, locked, says where to unlock.
import { lazy, Suspense, useEffect, useRef, useState, type CSSProperties } from "react";
import Agent from "../agent/Agent";
import Chat from "../agent/Chat";
import { agentWindow, onAskedOut } from "../agent/popout";
import { linkedByUser, providers, type CoverageNode, type PluginKind } from "../connections/model";
import TermsLink from "../connections/Terms";
import { vaultOf, type FormsNode } from "../link/forms";
import { bridge, standBeside, useLinkOpen, useView, welcomeUp, welcoming } from "../link/Sheet";
import { Button } from "@taji/kit/liquikit/button";
import type { DeskRow } from "@taji/kit/shell/layout";
import Mark from "@taji/kit/shell/Mark";
import Tip from "@taji/kit/shell/Tip";
import { QuitButton } from "../shell/Quit";
import { boardFoot, boardGo } from "../shell/first";
import { keep, type LinkNode, useNode } from "@taji/plugin";
import { Art, Lead } from "./Hero";

// Loaded when the board first shows: the welcome draws without it.
// The name as outlines (TeX Gyre Pagella Bold Italic, tracked 0.04em), in thousandths of its em: the baseline is y = 0.
const WORD =
  "M56 -508H94L108 -566C113 -587 118 -599 123 -606C136 -620 160 -630 180 -630H304L219 -132C205 -53 193 -37 161 -35L108 -32L103 3C103 3 198 0 259 0C325 0 427 3 427 3L432 -32L373 -35C346 -36 337 -44 337 -65C337 -75 338 -83 341 -100L436 -630H553C594 -630 611 -618 610 -592L606 -508H644L674 -676L667 -681C667 -681 490 -678 377 -678C264 -678 87 -681 87 -681L81 -676ZM640 -58C640 -14 662 17 694 17C770 17 860 -71 953 -234L916 -83C911 -64 909 -45 909 -27C909 0 921 17 941 17C983 17 1039 -15 1115 -82L1103 -112L1083 -96C1061 -79 1039 -65 1028 -65C1019 -65 1016 -72 1014 -90L1024 -139L1069 -353C1076 -385 1083 -408 1101 -458L1085 -470L1040 -443C993 -463 971 -469 938 -469C897 -469 875 -463 844 -442C788 -405 726 -351 710 -326C675 -271 640 -137 640 -58ZM752 -102C752 -139 774 -240 799 -318C821 -388 849 -417 891 -417C918 -417 939 -411 973 -395C959 -305 926 -228 870 -153C829 -99 791 -65 769 -65C760 -65 752 -82 752 -102ZM1128 266C1144 270 1152 271 1162 271C1202 271 1240 245 1280 188C1325 126 1356 46 1390 -91L1457 -365C1463 -390 1466 -410 1466 -429C1466 -454 1456 -469 1440 -469C1412 -469 1353 -439 1291 -393L1228 -346L1241 -320L1263 -336C1283 -350 1323 -370 1332 -370C1339 -370 1342 -366 1342 -357C1342 -342 1338 -316 1328 -269L1242 139C1231 193 1216 217 1196 217C1180 217 1166 207 1152 184L1138 187C1136 219 1133 238 1128 266ZM1380 -601C1380 -566 1401 -544 1434 -544C1474 -544 1503 -574 1503 -615C1503 -650 1480 -675 1447 -675C1410 -675 1380 -642 1380 -601ZM1591 -346 1604 -320 1626 -336C1646 -350 1686 -370 1695 -370C1701 -370 1705 -366 1705 -360C1705 -353 1703 -344 1697 -319L1638 -78C1635 -64 1632 -42 1632 -26C1632 0 1645 17 1664 17C1702 17 1749 -6 1830 -64C1843 -74 1847 -76 1858 -84L1846 -112L1819 -95C1784 -73 1768 -65 1757 -65C1751 -65 1746 -70 1746 -76C1746 -89 1753 -123 1766 -169L1820 -365C1825 -384 1829 -413 1829 -432C1829 -454 1819 -469 1804 -469C1775 -469 1716 -439 1654 -393ZM1742 -601C1742 -566 1763 -544 1796 -544C1836 -544 1865 -574 1865 -615C1865 -650 1842 -675 1809 -675C1772 -675 1742 -642 1742 -601Z";
const Connections = lazy(() => import("../connections/Page"));

/** A browser tab has no view to unlock in. */
const UNAVAILABLE = "Unlock your vault in Taji's window.";

/** The narrowest window whose board takes the Agent back from its own window. */
const DOCK_LEAST = 800;

/** Width of the Agent on the board, 30% of the window's, clamped to 360–480 px. */
export const dockWidth = (windowWidth: number): number => Math.min(480, Math.max(360, Math.round(0.3 * windowWidth)));

export default function First({ link, onContinue }: { link: LinkNode | undefined; onContinue: () => void }) {
  const vault = vaultOf(link);
  const host = bridge() !== undefined;
  // The welcome's view is open: once the vault is known locked, until the view closes; null until it first opens. A tab
  // has none: the vault opened elsewhere (`link.ts`, Taji's window) brings its board.
  const [viewing, setViewing] = useState<boolean | null>(null);
  const [entered, setEntered] = useState(false);
  const ready = link !== undefined;
  useEffect(() => {
    if (host && ready && vault === "locked") setViewing(true);
  }, [ready, vault]);
  useEffect(() => {
    welcomeUp(viewing === true);
    return () => welcomeUp(false);
  }, [viewing]);
  const stage = welcoming(link, viewing === true) || (vault === "unsealed" && !entered) ? "welcome" : "board";
  const hero = !host || (ready && vault === "unsealed" && viewing !== true);
  const warm = stage === "welcome";
  const slot = useRef<HTMLDivElement>(null);
  useView(host && viewing ? { form: "welcome" } : null, slot, () => setViewing(false));
  const retry = host && viewing === false && vault === "locked";

  const coverage = useNode<CoverageNode>("data/coverage");
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const plugins = useNode<PluginKind[]>("plugins").data;
  const rows = coverage.data && forms && plugins ? providers(coverage.data, link, forms, plugins) : [];
  const real = link?.accounts.find((row) => row.brokerage !== "sim")?.brokerage ?? Object.keys(link?.venues ?? {})[0];
  const foot = boardFoot(real, rows.some((row) => row.form === null && row.linked && row.on));
  // The agent step, until passed; a build with no `taji-register` (`platforms` null) has none.
  const apps = useNode<{ platforms: { current: boolean }[] | null }>("agent").data;
  const [passed, setPassed] = useState(false);
  const step = passed || (apps !== undefined && apps.platforms === null) ? "link" : "agent";
  const connected = step === "agent" ? !!apps?.platforms?.some((row) => row.current) : !!real || linkedByUser(rows) > 0;
  const floor = useNode("ui").data?.floor ?? null;

  const deskId = useNode<DeskRow[]>("desks").data?.find((desk) => desk.active)?.id ?? null;
  const sheetOpen = useLinkOpen();
  useEffect(() => {
    if (sheetOpen) setEntered(true);
  }, [sheetOpen]);
  // A server render (the tests' renderToString) has no window to measure: 0, so nothing docks.
  const [width, setWidth] = useState(() => (typeof innerWidth === "number" ? innerWidth : 0));
  useEffect(() => {
    const sized = () => setWidth(innerWidth);
    addEventListener("resize", sized);
    return () => removeEventListener("resize", sized);
  }, []);
  const canDock = agentWindow() !== undefined && stage === "board" && width >= DOCK_LEAST;
  const [docked, setDocked] = useState(false);
  const dockedNow = useRef(docked);
  dockedNow.current = docked;

  useEffect(() => {
    const popout = agentWindow();
    if (!popout) return;
    void popout.docks(canDock ? "board" : null);
    return () => void popout.docks(null);
  }, [canDock]);

  // The sheet's Ask and the board's: the Agent's window, unless it is already docked here.
  const popOut = () => {
    if (!dockedNow.current) void agentWindow()?.open();
  };
  useEffect(() => {
    const popout = agentWindow();
    if (!popout) return;
    const offOn = popout.on((back) => {
      setDocked(back);
      keep("taji.agent", back ? "float" : "");
    });
    const offOut = onAskedOut(popout, popOut);
    return () => {
      offOn();
      offOut();
    };
  }, []);

  useEffect(() => {
    if (!docked || canDock) return;
    void agentWindow()?.open();
    setDocked(false);
    keep("taji.agent", "window");
  }, [docked, canDock]);

  const showingAgent = docked && canDock;
  const agentWidth = showingAgent ? dockWidth(width) : 0;
  useEffect(() => {
    standBeside(agentWidth);
    return () => standBeside(0);
  }, [agentWidth]);

  return (
    <div
      className={warm ? "first warm" : "first"}
      data-eid="first"
      data-stage={stage}
      data-agent={showingAgent ? "open" : undefined}
      style={showingAgent ? ({ "--first-agent-w": `${agentWidth}px` } as CSSProperties) : undefined}
    >
      <header className="first-top" data-eid="first.top">
        <span className="wordmark" data-eid="first.top.wordmark">
          <Mark size={33} color="var(--gold)" />
          <svg className="word" viewBox="52 -685 1817 960" role="img" aria-label="Taji">
            <path d={WORD} />
          </svg>
        </span>
        <QuitButton className="text-btn quit" eid="first.top.quit" />
      </header>
      <div className="first-stages">
        {!hero ? (
          <div className="first-stage" data-eid="first.welcome" data-slot="true" ref={slot}>
            {retry && (
              <div className="first-retry" data-eid="first.retry">
                <p data-eid="first.retry.said">Taji could not show your vault's form.</p>
                <Button data-eid="first.retry.go" onClick={() => setViewing(true)}>
                  Retry
                </Button>
              </div>
            )}
          </div>
        ) : (
          <div className="welcome first-stage" data-eid="first.welcome">
            <Lead>
              {ready && vault !== "locked" && (
                <Button variant="prominent" size="large" className="go" data-eid="first.enter" autoFocus onClick={() => setEntered(true)}>
                  Get started
                </Button>
              )}
            </Lead>
            <div className="entry" data-eid="first.entry">
              {vault === "locked" && (
                <div className="field">
                  <div className="seg-note">{UNAVAILABLE}</div>
                </div>
              )}
            </div>
            <Art on={stage === "welcome"} />
          </div>
        )}
        <div className="first-stage first-board">
          <Suspense fallback={null}>
            <Connections link={link} board step={step} onAgent={popOut} />
          </Suspense>
          {floor !== null && (
            <p className="first-floor" data-eid="first.floor">
              Windows needs update {floor.update} for Yahoo, EDGAR, GEX, Order flow and Dark pool. Open Settings › Windows Update, or read{" "}
              <a href={floor.url} target="_blank" rel="noreferrer">
                {floor.update}
              </a>
              . Until then Taji refuses those; nothing runs unconfined.
            </p>
          )}
          <div className="first-next">
            <span className="first-status">
              {foot !== null && <span data-eid="first.status">{foot}</span>}
              <TermsLink eid="first.terms" />
            </span>
            {step === "agent" && (
              <button type="button" className="text-btn first-skip" data-eid="first.skip" onClick={onContinue}>
                Skip for now
              </button>
            )}
            <Button variant="prominent" data-eid="first.continue" onClick={step === "agent" ? () => setPassed(true) : onContinue}>
              {boardGo(step, connected)}
            </Button>
          </div>
        </div>
      </div>
      {showingAgent && (
        <>
          <div className="first-agent" data-eid="first.agent" data-sheet={sheetOpen}>
            <Chat deskId={deskId}>
              <Agent at="board" />
            </Chat>
          </div>
          <Tip />
        </>
      )}
    </div>
  );
}
