// The window: the first run, else the frame (Frame.tsx) holding the
// panes, Connections or a plugin's page. Every fact here is the kernel's; the page holds
// only what is ephemeral (the open view, the open menu, a drag in flight).
import { useEffect, useRef, useState } from "react";
import First from "../first/First";
import LinkSheet, { closeLink, openLink, unlockAgain } from "../link/Sheet";
import { vaultOf } from "../link/forms";
import { onAsked, openedForm, openedReads } from "./asked";
import Plan from "../catalog/Plan";
import { bindShell, useRegistry } from "@taji/plugin/host";
import { setting, useNode, type LinkNode, type View } from "@taji/plugin";
import { sayRefused, SymbolSearch } from "@taji/plugin/window";
import { continueWelcome, decide, opening, UNDECIDED, WELCOMED } from "./first";
import { answerCaptures } from "./capture";
import Approvals from "./Approvals";
import Frame from "./Frame";
import { useArrival } from "./heading";
import Installed from "./installed";
import Apps from "./Apps";
import Notices from "./Notices";
import { CloseOnce } from "./Quit";
import { askPrompt } from "../agent/composer";
import "./shell.css";
import type { DeskRow } from "@taji/kit/shell/layout";

/** Read at import: `open()` drops the query from the address bar before the page renders. */
const OPENED = new URLSearchParams(location.search);

export default function Shell() {
  // The installed set moving draws every list of contributions again.
  useRegistry();
  const desks = useNode<DeskRow[]>("desks");
  const link = useNode<LinkNode>("link");
  const [chosen, setChosen] = useState<View | null>(null);
  const [reading, setReading] = useState<string | null>(openedReads);

  // A first run is nothing of the user's own (`firstRun`): a second desk is
  // something the user or an agent made, so a kernel holding one has been used
  // before. Decided once, so a link landing mid-session does not flip the view.
  // A refusal decides the view too, and once decided it stays so: a reader the decided view mounts reads again.
  const [held, hold] = useState(UNDECIDED);
  const seen = decide(held, desks, link, setting<unknown>(WELCOMED, false) === true);
  if (seen !== held) hold(seen);
  // `?view=first` is the walk's door onto a used kernel and `?view=desk`, `?view=connections`, `?view=settings`, `?view=accounts`, or `?view=catalog` its door past a first run; a real first run needs no query.
  const first =
    OPENED.get("view") !== "desk" &&
    OPENED.get("view") !== "connections" &&
    OPENED.get("view") !== "settings" &&
    OPENED.get("view") !== "accounts" &&
    OPENED.get("view") !== "catalog" &&
    (seen.first === true || OPENED.get("view") === "first");
  // A link door opens over Connections: it is what the key is for.
  const view =
    chosen ??
    opening({
      first,
      connections: OPENED.get("view") === "connections" || openedForm() !== null,
      settings: OPENED.get("view") === "settings",
      accounts: OPENED.get("view") === "accounts",
      catalog: OPENED.get("view") === "catalog",
    });
  const arrive = useArrival(view);
  // On a first run with a locked vault the vault form is the welcome itself; an unsealed one has no welcome, so its form opens.
  useEffect(() => {
    if (view === "first" && vaultOf(link.data) === "locked" && openedForm() === "vault") closeLink();
  }, [view, link.data]);
  // `pickSymbol`'s search, open while `picking` is its n, and the caller waiting on its answer.
  const [picking, setPicking] = useState(0);
  const asking = useRef<((item: string | null) => void) | null>(null);
  const answer = (item: string | null) => {
    asking.current?.(item);
    asking.current = null;
    setPicking(0);
  };
  useEffect(answerCaptures, []);
  // The plugins' own components open the link sheet, the vault unlock and the symbol search, and say a note, through these.
  useEffect(
    () =>
      bindShell({
        openLink,
        unlockAgain,
        // A second ask takes the search over: the first answers null, as if dismissed.
        pickSymbol: () =>
          new Promise((done) => {
            asking.current?.(null);
            asking.current = done;
            setPicking((n) => n + 1);
          }),
        say: (note) => sayRefused({ error: note }),
      }),
    [],
  );
  // Leaving the first run shows the composer once, Hiding on or not; asked in an effect, as `Prompt` hears asks only once it is mounted.
  const leftFirst = useRef(false);
  useEffect(() => {
    if (view === "first" || !leftFirst.current) return;
    leftFirst.current = false;
    askPrompt();
  }, [view]);
  // A later ask opens its sheet over whatever is on screen.
  useEffect(
    () =>
      onAsked(() => {
        const form = openedForm();
        if (form !== null) openLink(form);
        const reads = openedReads();
        if (reads !== null) setReading(reads);
      }),
    [],
  );

  // Until both reads land the view is undecided: the frame's chrome alone, so a first run never flashes the desk.
  // A read that fails decides it, and the frame says so.
  const reader = (desks.data ?? []).find((one) => one.id === reading);
  const undecided = chosen === null && !seen.decided;

  return (
    <div className="win">
      {view === "first" ? (
        <>
          <First link={link.data} onContinue={() => ((leftFirst.current = true), setChosen(continueWelcome()))} />
          <LinkSheet link={link.data} first />
          <CloseOnce />
        </>
      ) : (
        <div className="app">
          <Notices>
            <Frame
              desks={undecided ? [] : (desks.data ?? [])}
              link={link.data}
              linkRefused={seen.link}
              view={view}
              onView={(next) => {
                if (next !== view) arrive();
                setChosen(next);
              }}
              undecided={undecided}
              refused={seen.desks}
            />
            {/* No sheet while undecided: a first run's welcome is the vault form, so one opened here would be pulled away. */}
            {!undecided && <LinkSheet link={link.data} first={seen.first === null ? null : false} />}
            {reader && <Plan of={{ desk: reader.id }} title={reader.name ?? "Untitled desk"} onClose={() => setReading(null)} />}
            <CloseOnce />
            <Apps />
            <Approvals />
            <Installed />
            <SymbolSearch chart="" item={null} open={picking ? { key: "", n: picking } : null} onClose={() => answer(null)} onPick={async (item) => (answer(item), { status: 200, body: null })} />
          </Notices>
        </div>
      )}
    </div>
  );
}
