// The link sheet: a second web contents in the main window, over the empty pane the page draws, holding the `sheet`
// token on a nonce only this process can buy (`ui/sheet`). The page cannot script, cover or call into it; its own
// preload exposes `taji.close`, `taji.ready` and when it last moved alone (`sheet-preload.ts`). One view at a time. It
// shows and takes the keys only once its page says it has drawn (`taji.ready`); until then, and whenever it hides, the
// page holds them. The first run's welcome closes and hides itself alone: closed, hidden or replaced by the page
// mid-typing, it would hand the rest of the backup password's keys to the page. The window's title reads `ASKING`
// ("Taji is asking") only while the view shows and holds focus, else `IDLE` ("Taji").
import { join } from "node:path";
import type { BrowserWindow } from "electron";
import type { Answer } from "../../agent/src/mcp/wire";

export const IDLE = "Taji";
export const ASKING = "Taji is asking";

export type Ask = { form: string; target?: string; again?: true };
/** CSS px of the page; multiplied by its zoom factor here. */
export type Rect = { x: number; y: number; width: number; height: number };
type Wire = { verb(node: string, verb: string, body: unknown): Promise<Answer> };

const WORD = /^[A-Za-z0-9_/-]{1,128}$/;

/** The page's ask, each word held to `WORD`, else dropped; no form, no ask. */
export function asked(value: unknown): Ask | null {
  const { form, target, again } = (value ?? {}) as Record<string, unknown>;
  if (typeof form !== "string" || !WORD.test(form)) return null;
  return { form, ...(typeof target === "string" && WORD.test(target) && { target }), ...(again === true && { again }) };
}

/** The page's rect, held to four finite numbers, else null (hidden). */
export function rectOf(value: unknown): Rect | null {
  const { x, y, width, height } = (value ?? {}) as Record<string, unknown>;
  const all = [x, y, width, height];
  return all.every((n) => typeof n === "number" && Number.isFinite(n)) ? { x: x as number, y: y as number, width: width as number, height: height as number } : null;
}

/** A snapshot's ask: `rect` null is the whole page, else a rect of some area (a malformed one is refused, not read as the whole page); `maxEdge` is a positive finite number or absent. Null refuses. */
export function snapshotAsk(rect: unknown, opts: unknown): { rect: Rect | null; maxEdge?: number } | null {
  const whole = rect === null || rect === undefined;
  const r = whole ? null : rectOf(rect);
  if (!whole && (!r || r.width <= 0 || r.height <= 0)) return null;
  const maxEdge = (opts as { maxEdge?: unknown } | null | undefined)?.maxEdge;
  if (maxEdge === undefined) return { rect: r };
  return typeof maxEdge === "number" && Number.isFinite(maxEdge) && maxEdge > 0 ? { rect: r, maxEdge } : null;
}

/** `rect` in the window's px at the page's `zoom`, each edge rounded, so a right edge is where the page drew it. */
export function scaleRect(rect: Rect, zoom: number): Rect {
  const x = Math.round(rect.x * zoom);
  const y = Math.round(rect.y * zoom);
  return {
    x,
    y,
    width: Math.round((rect.x + rect.width) * zoom) - x,
    height: Math.round((rect.y + rect.height) * zoom) - y,
  };
}

/** `rect` in the window's px, or null where it has no area or is not wholly inside `content`: a page cannot push the
 * sheet's own heading off the window and draw one of its own around the fields. */
function boundsOf(rect: Rect, zoom: number, content: { width: number; height: number }): Rect | null {
  const b = scaleRect(rect, zoom);
  const inside = b.x >= 0 && b.y >= 0 && b.width > 0 && b.height > 0 && b.x + b.width <= content.width && b.y + b.height <= content.height;
  return inside ? b : null;
}

/** Electron's makers of the view and its session, handed in by `main.ts`: this file imports none of Electron's values, so
 * its test mocks no module (bun re-links a mocked module's cached importers in every later test file). */
export type Makers = Pick<typeof import("electron"), "session" | "WebContentsView">;

/** `gl`: whether the page draws on WebGL (`taji ui --gl`), which the view's page then does too. */
export function sheets({ session, WebContentsView }: Makers, win: BrowserWindow, wire: Wire, leave: (url: string) => void, gl: () => boolean, key?: string) {
  let view: Electron.WebContentsView | null = null;
  let form: string | null = null;
  let rect: Rect | null = null;
  // Its page has drawn: `taji.ready`.
  let drawn = false;
  // The view's bounds and zoom as last shown, null hidden.
  let placed: string | null = null;
  // Each open and close takes a turn; an open whose turn has passed opens nothing.
  let turn = 0;
  // `ui/sheet` mints in the order asked, so a close's replacing mint lands after the open it undoes.
  let mints: Promise<unknown> = Promise.resolve();
  const mint = () => {
    const next = mints.then(() => wire.verb("ui", "sheet", { ...(key ? { key } : {}) }));
    mints = next.then(
      () => undefined,
      () => undefined,
    );
    return next;
  };

  // No permission but the copy of a backup password the sheet shows (`Vault.tsx` `Saved`), and that to the view alone.
  const own = (contents: Electron.WebContents | null) => contents !== null && view !== null && contents === view.webContents;
  const sheetSession = session.fromPartition("sheet");
  sheetSession.setPermissionRequestHandler((contents, permission, grant) => grant(permission === "clipboard-sanitized-write" && own(contents)));
  sheetSession.setPermissionCheckHandler((contents, permission) => permission === "clipboard-sanitized-write" && own(contents));

  // Off the view's own focus and blur: `isFocused()` reads false for any contents while the window is not the OS's key window.
  let focused = false;
  const retitle = () => {
    if (win.isDestroyed()) return;
    win.setTitle(view !== null && view.getVisible() && focused ? ASKING : IDLE);
  };

  const show = () => {
    if (!view) return;
    const zoom = win.webContents.getZoomFactor();
    const bounds = drawn && rect !== null ? boundsOf(rect, zoom, win.getContentBounds()) : null;
    if (bounds === null && form === "welcome" && view.getVisible()) return;
    const where = bounds && `${bounds.x} ${bounds.y} ${bounds.width} ${bounds.height} ${zoom}`;
    if (where === placed) return;
    placed = where;
    if (bounds) {
      view.setBounds(bounds);
      view.webContents.setZoomFactor(zoom);
    }
    // What moved, showed or hid under the pointer takes no destructive click until it has stood (`ui/src/sheet/Link.tsx`).
    view.webContents.send("sheet.placed");
    if (view.getVisible() === (bounds !== null)) return;
    view.setVisible(bounds !== null);
    // A hidden view keeps Chromium's focus, so the page takes it back.
    (bounds ? view.webContents : win.webContents).focus();
    retitle();
  };

  /** Takes the view down, telling no one: a replaced view's going is not the user's close. */
  const drop = () => {
    if (!view) return;
    const gone = view;
    view = null;
    form = null;
    drawn = false;
    focused = false;
    placed = null;
    win.contentView.removeChildView(gone);
    gone.webContents.close();
    if (gone.getVisible() && !win.isDestroyed()) win.webContents.focus();
    retitle();
  };

  /** The user's close, or a failed open: the page hears it, and the view's nonce, if its page has not spent it, is
   * replaced by one nobody holds (`wire/app.rs`: one per scope). The page's own close leaves the welcome. */
  const close = (by?: "page") => {
    if (by === "page" && form === "welcome") return;
    turn++;
    rect = null;
    drop();
    mint().catch((e: unknown) => console.error(`the sheet's nonce was not replaced: ${e instanceof Error ? e.name : "error"}`));
    if (!win.isDestroyed()) win.webContents.send("sheet", false);
  };

  /** Never rejects: what went wrong, the nonce's URL among it, stays in this process; the page hears the close. */
  async function open(ask: Ask): Promise<void> {
    if (form === "welcome") return;
    const mine = ++turn;
    drop();
    const answer = await mint().catch(() => null);
    if (mine !== turn) return;
    const url = (answer?.body as { url?: string } | null)?.url;
    if (answer?.status !== 200 || !url) {
      console.error(`ui/sheet refused: ${answer?.status ?? "no kernel"}`);
      return close();
    }
    const made = new WebContentsView({
      webPreferences: {
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        // No `persist:`: in memory, no storage, worker or channel shared with the page.
        partition: "sheet",
        preload: join(import.meta.dirname, "sheet-preload.cjs"),
      },
    });
    made.setBackgroundColor("#00000000");
    made.setVisible(false);
    const home = new URL(url);
    home.search = "";
    const prefix = `${home}`;
    made.webContents.on("will-navigate", (e, to) => {
      if (!to.startsWith(prefix)) {
        e.preventDefault();
        leave(to);
      }
    });
    made.webContents.setWindowOpenHandler(({ url }) => {
      leave(url);
      return { action: "deny" };
    });
    made.webContents.on("render-process-gone", () => view === made && close());
    made.webContents.on("did-fail-load", (_e, code, _words, _url, mainFrame) => mainFrame && code !== -3 && view === made && close());
    const holds = (to: boolean) => () => {
      if (view !== made) return;
      focused = to;
      retitle();
    };
    made.webContents.on("focus", holds(true));
    made.webContents.on("blur", holds(false));
    view = made;
    form = ask.form;
    win.contentView.addChildView(made);
    const q = new URLSearchParams({ form: ask.form });
    if (ask.target) q.set("target", ask.target);
    if (ask.again) q.set("again", "1");
    if (gl()) q.set("gl", "1");
    await made.webContents.loadURL(`${url}&${q}`).catch((e: unknown) => {
      if (view !== made) return;
      console.error(`the sheet did not load: ${(e as { code?: string } | null)?.code ?? "error"}`);
      close();
    });
  }

  return {
    open,
    place(next: Rect | null) {
      rect = next;
      show();
    },
    close,
    /** The view's page has drawn: it shows where the pane is, and takes the keys. */
    ready() {
      drawn = true;
      show();
    },
    /** Whether `sender` is the view's own contents. */
    holds: (sender: Electron.WebContents) => view !== null && sender === view.webContents,
  };
}
