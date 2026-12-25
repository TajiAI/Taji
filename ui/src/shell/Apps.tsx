// The Plugins sheet, opened by the left bar's Plugins (`side.apps`): its head, which stays, over the body the store
// (`apps/store.ts`) names. Discover (`apps/Discover.tsx`) is what Taji can add, by category; Yours (`apps/Yours.tsx`) what
// it holds, each with its state and switch; the search filters both and ends in the ask of the user's agent; a tool's
// detail (`apps/Detail.tsx`) stands in place of either, Back over it.
// The page's token cannot post `plugins/*` (the link sheet's alone), so Turn off, Turn on, Remove, Install and Set budget
// open the link sheet (`ui/src/sheet/Install.tsx`), as each row's own Link does: this hides while that is open and shows
// again where it was.
import { Dialog } from "@base-ui/react/dialog";
import { Tabs } from "@base-ui/react/tabs";
import { ChevronLeft, Search } from "lucide-react";
import { Suspense, useEffect, useRef } from "react";
import { late } from "@taji/plugin";
import { useCompact } from "@taji/kit/shell/compact";
import { enter } from "@taji/kit/shell/keys";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import TabBar from "@taji/kit/ui/TabBar";
import { drawnComposer } from "../agent/composer";
import { useLinkOpen } from "../link/Sheet";
import { CATEGORIES, closeApps, go, keepFocus, lastFocus, search, stepBack, useShown, wasAsked, type Category, type Shown, type Tab } from "./apps/store";
import "./apps.css";

const Body = late(() => import("./apps/Body"));

const TABS = [
  { value: "discover", name: "Discover", eid: "apps.tab.discover" },
  { value: "yours", name: "Yours", eid: "apps.tab.yours" },
];
const KINDS = CATEGORIES.map((one) => ({ ...one, eid: `apps.cat.${one.value}` }));

/** The control that opens a tool's detail, by the store's `picked`. */
const openerOf = (picked: string) => `apps.${picked.replace("row:", "").replace("offer:", "offer.")}.open`;

/** Where Back leads: the list the detail was opened from. */
const from = ({ tab, category, searching }: Shown) =>
  searching ? "Results" : tab === "yours" ? "Yours" : category === "all" ? "Discover" : CATEGORIES.find((one) => one.value === category)!.name;

export default function Apps() {
  const shown = useShown();
  const linking = useLinkOpen();
  const compact = useCompact() !== null;
  const popup = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const { picked, searching, query } = shown;
  const tab: Tab = searching ? "discover" : shown.tab;
  const category: Category = searching ? "all" : shown.category;
  const find = (eid: string | null) => (eid ? (popup.current?.querySelector<HTMLElement>(`[data-eid="${eid}"]`) ?? null) : null);
  // Each list and each detail is a scroller of its own, opening at its top.
  const view = `${tab} ${category} ${searching} ${picked}`;
  const body = (
    <Suspense fallback={null}>
      <Body />
    </Suspense>
  );
  // A detail takes the focus on Back and gives it back to what opened it, a list whose act went with it on its category; the
  // field keeps it while its words change the list.
  const was = useRef({ view, picked });
  useEffect(() => {
    const before = was.current;
    was.current = { view, picked };
    const on = document.activeElement;
    if (!shown.open || before.view === view || (on === field.current && !picked)) return;
    const to = find(picked ? "apps.detail.back" : before.picked && openerOf(before.picked));
    if (to) to.focus();
    else if (on === popup.current || !popup.current?.contains(on)) (find(`apps.cat.${category}`) ?? field.current)?.focus();
  });
  return (
    <Dialog.Root open={shown.open && !linking} onOpenChange={(next, { reason }) => !next && (reason === "escape-key" ? stepBack() : closeApps())}>
      <Dialog.Portal>
        <Dialog.Backdrop className="pl-scrim" data-eid="apps.scrim" />
        <Dialog.Popup
          ref={popup}
          className="apps"
          data-eid="apps"
          initialFocus={() => find(lastFocus()) ?? (compact ? popup.current : field.current)}
          finalFocus={() => (wasAsked() && drawnComposer("field")) || true}
          onFocusCapture={(event) => keepFocus(event.target.closest("[data-eid]")?.getAttribute("data-eid") ?? null)}
          render={(props) => <Float {...props} corner="--r-glass-dialog" />}
        >
          <Tabs.Root className="pl-tabs" value={tab} onValueChange={(to: Tab) => go({ tab: to, query: "", searching: false, picked: null })}>
            <div className="pl-top">
              <Dialog.Title className="pl-title">Plugins</Dialog.Title>
              <TabBar tabs={TABS} value={tab} label="Plugins" eid="apps.tabs" />
              <label className="pl-find">
                <Search size={16} strokeWidth={1.75} aria-hidden="true" />
                <input
                  ref={field}
                  type="text"
                  role="searchbox"
                  enterKeyHint="search"
                  autoComplete="off"
                  spellCheck={false}
                  data-eid="apps.search"
                  aria-label="Search, or say what you want made"
                  placeholder="Search, or say what you want made"
                  value={query}
                  onChange={(event) => search(event.target.value)}
                  onKeyDown={(event) => {
                    if (!enter(event) || !query.trim()) return;
                    event.preventDefault();
                    // Words held while an agent was connected show their results again; else Return is the lone ask's.
                    if (!searching) search(query);
                    else popup.current?.querySelector<HTMLElement>('[data-eid="apps.ask.go"][data-lone]')?.click();
                  }}
                />
              </label>
              <Close eid="apps.close" />
            </div>
            {picked ? (
              <>
                <div className="pl-sub">
                  <button type="button" className="pl-back" data-eid="apps.detail.back" onClick={() => go({ picked: null })}>
                    <ChevronLeft size={16} strokeWidth={1.75} aria-hidden="true" />
                    {from(shown)}
                  </button>
                </div>
                <div className="pl-body" key={view}>
                  {body}
                </div>
              </>
            ) : tab === "discover" ? (
              <Tabs.Root className="pl-tabs" value={category} onValueChange={(to: Category) => go({ tab: "discover", category: to, query: "", searching: false })}>
                <div className="pl-sub pl-cats">
                  <TabBar tabs={KINDS} value={category} label="Categories" eid="apps.cats" />
                </div>
                <Tabs.Panel className="pl-body" key={view} value={category} tabIndex={-1}>
                  {body}
                </Tabs.Panel>
              </Tabs.Root>
            ) : (
              <Tabs.Panel className="pl-body" key={view} value="yours" tabIndex={-1}>
                {body}
              </Tabs.Panel>
            )}
          </Tabs.Root>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
