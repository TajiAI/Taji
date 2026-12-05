// The link sheet's page side: which form is open, reachable from Connections and the window's asks. A form a plugin
// owns (`Plugin.forms`) draws here. In Taji's window any other is the
// sheet, a view of its own over the empty pane drawn here (`window/src/sheet.ts`, `ui/src/sheet/`), which the page
// cannot script, cover or call into: what it did comes back on `/ws/live` as every client hears it. On a phone there
// is no view: the page draws the sheet's forms itself (`PhoneForms`, the one `import()` of `ui/src/sheet/Forms.tsx`),
// guarded by the device token's Face ID, not by a realm. A loopback browser tab draws only the note in `Slot`.
import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type ComponentType, type RefObject } from "react";
import { type LinkNode, useNode } from "@taji/plugin";
import { formOf, onPhone } from "@taji/plugin/host";
import { Button } from "@taji/kit/liquikit/button";
import { GlassPane } from "@taji/kit/liquikit/glass";
import { Close } from "@taji/kit/ui/IconAct";
import { useSheetMark } from "@taji/kit/ui/Sheet";
import { useDrag } from "@taji/kit/ui/drag";
import { openedForm, openedTarget } from "../shell/asked";
import { showHandChat } from "../agent/place";
import { vaultOf } from "./forms";
import type { FlowsNode } from "./flows";
import type { Form } from "@taji/kit/link/forms";
import { SHEET_GLASS } from "@taji/kit/ui/Float";
import "./sheet.css";
// The phone's forms' sheets, linked with the page so their `import()` loads none (why: `boundaries.test.ts`).
import "./steps.css";
import "./wipe.css";
import "../sheet/install.css";

// ── which form is open: page state, reachable from Connections ──
let open: Form | null | undefined;
const waiting = new Set<() => void>();
/** `openedForm()` is only known once `readOpening()` has run, so it is read on first use. */
const current = (): Form | null => (open === undefined ? (open = openedForm()) : open);
/** The vault form opened to unlock an open vault again, which restarts its clocks; kept through the close's exit. */
let again = false;
/**
 * What held focus when the sheet opened. It is blurred before the open, as the modal hides the rest of the page from
 * assistive tech at once but takes focus only a frame later, and gets focus back on the close (`Pane`'s `finalFocus`).
 */
const opener: RefObject<HTMLElement | null> = { current: null };
const moved = (next: Form | null, unlock = false) => {
  if (next !== null && current() === null) {
    const had = document.activeElement;
    opener.current = had instanceof HTMLElement && had !== document.body ? had : null;
    opener.current?.blur();
  }
  open = next;
  if (next !== null) again = unlock;
  for (const wake of waiting) wake();
};
const subscribe = (wake: () => void) => {
  waiting.add(wake);
  return () => void waiting.delete(wake);
};
/** A `target` (`<desk_id>/<word>`) arrives as `taji ui --target` does: `#form=…&target=…`, heard by the shell. */
export const openLink = (form: Form, target?: string) => {
  if (target === undefined) return moved(form);
  location.hash = new URLSearchParams({ form, target }).toString();
};
export const unlockAgain = () => moved("vault", true);
export const closeLink = () => moved(null);
/** The first run's welcome view is up (`first/First.tsx`). */
let welcome = false;
export const welcomeUp = (up: boolean) => {
  welcome = up;
  for (const wake of waiting) wake();
};
/** Width in px of the first run's docked Agent beside the sheet (0 when none). */
let beside = 0;
export const standBeside = (px: number) => {
  if (beside === px) return;
  beside = px;
  for (const wake of waiting) wake();
};
export const useBeside = (): number => useSyncExternalStore(subscribe, () => beside, () => beside);
/** Whether the welcome's view holds the first run's stage: while the vault is locked or unread, and until the view has closed itself. */
export const welcoming = (link: LinkNode | undefined, up: boolean) => link === undefined || vaultOf(link) === "locked" || up;
/** Whether the sheet covers the right of the window, for what draws under it. */
export const useLinkOpen = (): boolean => useOpenForm() !== null;
function useOpenForm(): Form | null {
  return useSyncExternalStore(subscribe, current, current);
}

type Rect = { x: number; y: number; width: number; height: number };
type Ask = { form: string; target?: string; again?: true };
type Bridge = {
  open(ask: Ask): Promise<void>;
  place(rect: Rect | null): Promise<void>;
  close(): Promise<void>;
  on(heard: (open: boolean) => void): () => void;
};
/** The window's sheet (`window/src/preload.ts`); absent in a browser tab. */
export const bridge = (): Bridge | undefined => (window as unknown as { taji?: { sheet?: Bridge } }).taji?.sheet;

/** `first` is null until the shell knows whether this is a first run. */
export default function LinkSheet({ link, first }: { link: LinkNode | undefined; first: boolean | null }) {
  const asked = useOpenForm();
  const up = useSyncExternalStore(subscribe, () => welcome);
  const besidePx = useBeside();
  // The window opens nothing over the welcome (`window/src/sheet.ts`): an ask heard while it holds the stage waits, the
  // last one only, and no pane is drawn for it that the welcome's close would close.
  const held = first === true && bridge() !== undefined && welcoming(link, up);
  const form = held ? null : asked;
  useSheetMark(form !== null);
  const flows = useNode<FlowsNode>(form === null ? null : "flows").data;
  const handed = form !== null && flows?.[form]?.hand != null;
  const unlocking = useSyncExternalStore(subscribe, () => again);
  const target = openedTarget();
  // A used device wants its keys back: a locked vault opens the sheet once, on
  // the first `link` read. An unsealed one never does — declaring needs no
  // secret — and a first run's welcome asks for the password itself.
  const decided = useRef(false);
  useEffect(() => {
    if (decided.current || link === undefined || first === null) return;
    decided.current = true;
    if (!first && vaultOf(link) === "locked" && current() === null) openLink("vault");
  }, [link, first]);

  // The popup stays through its exit: the dialog unmounts the portal, backdrop
  // and all, only once the popup's own ending animation has run.
  const last = useRef<Form | null>(null);
  if (form !== null) last.current = form;
  const shown = last.current;
  const Plugin = shown === null ? undefined : formOf(shown)?.Body;

  if (form !== null && !formOf(form) && bridge() === undefined && onPhone()) {
    const ask = { form, target, again: unlocking };
    return <PhoneForms key={`${ask.form}:${ask.target}`} ask={ask} />;
  }

  return (
    // Beside a docked Agent the sheet is used with it, so the page stays unhidden and a press outside closes nothing; while a hand-off runs, an outside press likewise leaves the sheet open.
    <Dialog.Root open={form !== null} onOpenChange={(now) => !now && closeLink()} modal={besidePx === 0} disablePointerDismissal={besidePx > 0 || handed}>
      <Dialog.Portal>
        <Dialog.Backdrop
          className="sheet-scrim"
          style={besidePx > 0 ? { right: `calc(${besidePx}px + 420px + 3 * var(--frame-gap))` } : undefined}
        />
        {Plugin ? <Plugin key={`${shown}:${target}`} target={target} close={closeLink} /> : shown !== null && <Slot form={form} again={unlocking} />}
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type Loaded = typeof import("../sheet/Forms");
type Asked = Parameters<Loaded["default"]>[0]["asked"];
const realLoad = (): Promise<Loaded> => import("../sheet/Forms");
let loadForms: () => Promise<Loaded> = realLoad;
export const setFormsLoader = (load: ((real: () => Promise<Loaded>) => Promise<Loaded>) | null): void =>
  void (loadForms = load ? () => load(realLoad) : realLoad);

/** A phone's page draws the sheet's forms itself, once their chunk is in and their first reads are in hand. */
function PhoneForms({ ask }: { ask: Asked }) {
  const [Forms, setForms] = useState<{ draw: ComponentType<{ asked: Asked }> } | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [failedAt, setFailedAt] = useState<number | null>(null);
  useEffect(() => {
    let live = true;
    void loadForms()
      .then(async (loaded) => {
        loaded.drawnByPage({
          close: closeLink,
          focus: opener,
          chat: (hand) => {
            closeLink();
            showHandChat(hand);
          },
        });
        await loaded.ready(ask.form);
        if (live) setForms({ draw: loaded.default });
      })
      .catch(() => {
        if (live) setFailedAt(attempt);
      });
    return () => void (live = false);
  }, [attempt]);
  const asked = useMemo(() => ask, [ask.form, ask.target, ask.again]);
  if (Forms) return <Forms.draw asked={asked} />;
  if (failedAt !== attempt) return null;
  const reload = attempt > 0;
  return (
    <Dialog.Root open onOpenChange={(now) => !now && closeLink()} disablePointerDismissal>
      <Dialog.Portal>
        <Pane initialFocus data-eid="link.sheet" data-form={ask.form} data-state="failed">
          <div className="ls-pad">
            <div className="ls-head">
              <Dialog.Title className="t-title">Link</Dialog.Title>
              <Close eid="link.sheet.close" />
            </div>
            <p className="ph-err" role="alert" data-eid="link.sheet.said">
              {reload ? "Taji still didn't answer. Reload the page." : "Taji didn't answer. Try again."}
            </p>
            <div className="ls-foot">
              <Button variant="prominent" type="button" className="ls-go" onClick={() => (reload ? location.reload() : setAttempt((n) => n + 1))} data-eid="link.sheet.retry">
                {reload ? "Reload" : "Try again"}
              </Button>
            </div>
          </div>
        </Pane>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/**
 * The window's view on `ask` over `pane`, its padding box sent to the window on every change of size or place; `ask`
 * null is the close of what it opened and the window has not closed: the window's answer to a close, heard by every
 * listener, would close the next open's view. `closed` hears the view's own close; a view that fails to open closes too.
 */
export function useView(ask: Ask | null, pane: RefObject<HTMLElement | null>, closed: () => void) {
  const sheet = bridge();
  // `asked` is the whole of what is opened: one object while its content holds.
  const key = ask === null ? null : JSON.stringify(ask);
  const asked = useMemo(() => (key === null ? null : (JSON.parse(key) as Ask)), [key]);
  const opened = useRef(false);
  useEffect(() => {
    if (!sheet || asked === null) return;
    opened.current = true;
    // The open itself answers nothing.
    void sheet.open(asked);
    return sheet.on((open) => {
      if (open) return;
      // Closed already: the null ask that follows closes nothing.
      opened.current = false;
      closed();
    });
  }, [asked]);
  useEffect(() => {
    if (!sheet) return;
    if (asked === null) return void (opened.current && sheet.close());
    const el = pane.current;
    if (!el) return;
    const place = () => {
      const box = el.getBoundingClientRect();
      void sheet.place({ x: box.left + el.clientLeft, y: box.top + el.clientTop, width: el.clientWidth, height: el.clientHeight });
    };
    const sized = new ResizeObserver(place);
    sized.observe(el);
    // A move without a resize: the window's size crossing the narrow width, and the pane's opening transition.
    addEventListener("resize", place);
    el.addEventListener("transitionend", place);
    el.addEventListener("animationend", place);
    place();
    return () => {
      sized.disconnect();
      removeEventListener("resize", place);
      el.removeEventListener("transitionend", place);
      el.removeEventListener("animationend", place);
    };
  }, [asked]);
}

/** The pane the sheet's view sits over: the glass, its place and its size, no content; `form` null is the close, the
 * pane still running its exit. */
function Slot({ form, again }: { form: Form | null; again: boolean }) {
  const pane = useRef<HTMLDivElement | null>(null);
  const sheet = bridge();
  const target = openedTarget();
  useView(form === null ? null : { form, ...(target && { target }), ...(again && { again: true as const }) }, pane, closeLink);
  return (
    // The view is its own document, its title in it; no `aria-labelledby` reaches across, so the slot names itself.
    <Pane initialFocus={false} held={pane} aria-label="Link sheet" data-eid="link.sheet" data-form={form ?? undefined} data-slot="true">
      {!sheet && form !== null && (
        <div className="ls-pad">
          <div className="ls-head">
            <Dialog.Title className="t-title">Link in Taji's window</Dialog.Title>
            <Close eid="link.sheet.close" />
          </div>
          <p className="t-body ls-lede" data-eid="link.sheet.said">
            Linking happens in Taji's window. Run <code>taji ui --form {form}</code>, or <code>taji-link {form}</code> in a terminal.
          </p>
        </div>
      )}
    </Pane>
  );
}

/** Every form's container: Taji glass (`SHEET_GLASS`) at `--r-glass-dialog`, rendered as liquikit's sheet renders its popup. */
function Pane({ children, held, ...props }: Omit<Dialog.Popup.Props, "className" | "render"> & { held?: RefObject<HTMLDivElement | null> }) {
  const drag = useDrag();
  return (
    <Dialog.Popup
      {...props}
      finalFocus={opener}
      ref={(el: HTMLDivElement | null) => {
        drag.ref(el);
        if (held) held.current = el;
      }}
      className="lsheet"
      render={(given) => <GlassPane {...given} {...SHEET_GLASS} radius={parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--r-glass-dialog"))} />}
    >
      {children}
    </Dialog.Popup>
  );
}
