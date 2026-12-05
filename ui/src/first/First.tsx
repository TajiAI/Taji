// A first run's whole window: the welcome, then Connections with no shell around it (where the Agent may dock beside
// the link sheet), until the user continues to the charts. On an unsealed vault the welcome is the page's hero and Get
// started: it asks nothing, so it is not the sheet's view, and the vault is sealed at the first Link. On a locked one it
// is the sheet's view, `form=welcome` (`ui/src/sheet/Welcome.tsx`), unlocking over the empty stage drawn here; a view
// that failed to open or closed with the vault still locked leaves one line here and Retry. A browser tab, which has no
// view, draws the hero and, locked, says where to unlock.
import { ArrowRight } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState, type CSSProperties } from "react";
import Agent from "../agent/Agent";
import Chat from "../agent/Chat";
import { agentWindow, onAskedOut } from "../agent/popout";
import { providers, type CoverageNode, type PluginKind } from "../connections/model";
import { vaultOf, type FormsNode } from "../link/forms";
import { bridge, standBeside, useLinkOpen, useView, welcomeUp, welcoming } from "../link/Sheet";
import { Button } from "@taji/kit/liquikit/button";
import type { DeskRow } from "@taji/kit/shell/layout";
import Tip from "@taji/kit/shell/Tip";
import { QuitButton } from "../shell/Quit";
import { boardFoot } from "../shell/first";
import { keep, type LinkNode, useNode } from "@taji/plugin";
import { Art, Lead } from "./Hero";

// Loaded when the board first shows: the welcome draws without it.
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
  const on = (coverage.data && forms && plugins ? providers(coverage.data, link, forms, plugins) : []).filter((row) => row.form === null && row.linked && row.on);
  const terms = on.flatMap((row) => plugins?.find((one) => one.id === row.key)?.terms ?? []);
  const real = link?.accounts.find((row) => row.brokerage !== "sim")?.brokerage ?? Object.keys(link?.venues ?? {})[0];
  const foot = boardFoot(real, on.map((row) => row.label), terms);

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
          <svg className="mark" aria-hidden="true" viewBox="70 70 160 160" xmlns="http://www.w3.org/2000/svg">
            <circle cx="150" cy="150" r="78" fill="none" stroke="#C9A961" strokeWidth="1.5" vectorEffect="non-scaling-stroke" />
            <g transform="translate(90, 93.2) scale(5)">
              <path
                d="M12 4C10.5 4 9.5 5 9 6C8.5 5.5 7.5 5 6 5C5.5 5 5 5.5 5 6C5 7 5.5 8 6.5 8.5C5.5 9.5 5 11 5 13C5 17 8 20 12 20C16 20 19 17 19 13C19 11 18.5 9.5 17.5 8.5C18.5 8 19 7 19 6C19 5.5 18.5 5 18 5C16.5 5 15.5 5.5 15 6C14.5 5 13.5 4 12 4Z"
                fill="#C9A961"
              />
            </g>
          </svg>
          Taji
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
            <Lead />
            <div className="entry" data-eid="first.entry">
              {vault === "locked" ? (
                <div className="field">
                  <div className="seg-note">{UNAVAILABLE}</div>
                </div>
              ) : (
                ready && (
                  <div className="foot">
                    <Button block className="auth" data-eid="first.enter" autoFocus onClick={() => setEntered(true)}>
                      <ArrowRight aria-hidden />
                      Get started
                    </Button>
                  </div>
                )
              )}
            </div>
            <Art on={stage === "welcome"} />
          </div>
        )}
        <div className="first-stage first-board">
          <Suspense fallback={null}>
            <Connections link={link} board onAgent={popOut} />
          </Suspense>
          {/* Nothing on at all, the board's cards say what to do; the foot speaks once a link or a keyless provider is on. */}
          {foot !== null && (
            <div className="first-next">
              <span className="first-status" data-eid="first.status">
                {foot}
              </span>
              <Button variant="prominent" data-eid="first.continue" onClick={onContinue}>
                Continue to Taji
              </Button>
            </div>
          )}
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
