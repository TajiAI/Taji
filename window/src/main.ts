// Taji's window: the web UI (`/app/`) in one Electron window around a kernel
// that outlives it. It boots a headless kernel when nothing answers
// 127.0.0.1:$TAJI_WIRE (`TAJI_WIRE=0`: the port in `<state dir>/wire-port`; the bridge's own `boot`), mints the page's one-time URL
// over `ui/open`, shows `/app/` and nothing else, and hands links to the default browser: allow-listed ones
// (the served link forms') at once, any other https link after the user's yes. The link sheet is a view of its own over the
// page's pane, on the `sheet` token (`sheet.ts`); the main window's title ignores the page and reads "Taji is asking"
// only while that view shows and holds focus. One window per state dir: a second
// `taji ui [--gl] [--form <f>] [--target <t>]` (which asks the kernel to start this) fronts it and
// opens its form in place. `--background`, the launch at login (`login.ts`), starts as if the window were closed to the tray, and leaves a
// Taji already open as it is. On macOS, closing the window leaves the kernel and a
// menu-bar item (Open, About, Quit) for as long as the port answers; Quit, Cmd+Q and the
// Dock's Quit are `ui/quit`, confirmed while the kernel's `busy` names something running or held, and whenever the kernel
// refuses a quit over the exits it holds (`quit.ts`). A kernel that stops unasked says so, with Restart, naming the exits
// it held, as does one that listens but leaves every ask unanswered (`silent.ts`). The window opens where it was left
// (`place.ts`). The first close is held for the page to say so, once per state
// dir. A renderer crash or a failed load re-mints; so does Restart, for every page (`remint.ts`). A wake from sleep says the exits went unwatched and that a level crossed
// meanwhile is sent at market on the next live print (the kernel keeps the computer from idle sleep while it holds one);
// an exit the kernel suspended (a level crossed while Taji was closed), and an alert that fires or an act that waits for your
// approval with the window unfocused or closed to the tray, are OS notifications. Every sound cue is decided here (`cues.ts`) and played by the window's page, or, while the
// window is closed, by a page that never shows; a second such page draws one pane at a phone's width for `ui/capture`
// while the window is closed. On a Mac the page can tap the trackpad (`haptic.ts`). The Agent pops out
// into a window of its own on the main page's chat (`agent.ts`), and a pane into a small always-on-top one (`monitor.ts`);
// both close with the main window. An installed
// plugin's framed half reaches no host from it: every contents carries WebRTC with no UDP, the page's session proxies
// through the kernel, which refuses, and Chromium resolves no host name (`docs/architecture/security.md`). Started by the kernel
// (`ui/window`) it is `--keyed` and reads the window key from its stdin, which each `ui/open` and `ui/sheet` carries. A packaged
// one opened any other way hands off to `taji ui` and exits, once `taji ui` has where it starts the kernel, showing the starting
// page meanwhile; a keyed one's Restart hands off at once: its key died with its kernel. Until the page loads, the window shows
// the kernel's newest boot step (`starting.ts`).
// Any other is unkeyed.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { join } from "node:path";
import { app, BrowserWindow, clipboard, dialog, ipcMain, Menu, nativeImage, nativeTheme, Notification, powerMonitor, screen, session, shell, systemPreferences, Tray, WebContentsView } from "electron";
import { boot } from "../../agent/src/mcp/boot";
import { NotListening, Unauthorized, stateDir, wire, wirePort, wireToken } from "../../agent/src/mcp/wire";
import { formRows, granted, verdict } from "./allowed";
import { baseline, missed, parked, posts, watched, type Seen, type Watch } from "./alerts";
import { chatAskOf, MIN_WIDTH, placed, type ChatAsk } from "./agent";
import { MAX_OPEN, MIN_HEIGHT as MONITOR_HEIGHT, MIN_WIDTH as MONITOR_WIDTH, monitorAskOf, monitors, placed as monitorPlaced, type MonitorAsk } from "./monitor";
import { keepPlace, MIN_WIDTH as MAIN_WIDTH, readPlace } from "./place";
import { latest, remint } from "./remint";
import { cues } from "./cues";
import { haptic } from "./haptic";
import { crashedIfStillHung, stopFrames } from "./hung";
import { type Flags, handOffEnv, handsOff, keyOf, parse, stampsShortcut, uiArgs } from "./key";
import { KEY as AT_LOGIN, launched, openAtLogin } from "./login";
import { clean } from "./profile";
import { askedQuit, quitVerdict, seats, stopNow, suspensions, tail, type ExitsRow } from "./quit";
import { escape, LATE_MS, page, startingHtml, stepOf } from "./starting";
import { heldRefusal } from "../../ui/src/shell/running";
import { asked, IDLE, rectOf, scaleRect, sheets, snapshotAsk } from "./sheet";
import { ASK_MS, bootedPid, end, ended, PATIENT_MS, watchAnswers } from "./silent";
import { throttled } from "./throttle";
import { inTurn } from "./turn";

const USAGE = "usage: taji ui [--background] [--gl] [--form <form>] [--target <desk_id>/<name>]";

function quit(words: string): never {
  console.error(`taji ui: ${words}`);
  app.exit(1);
  process.exit(1);
}

// A shipped app holds the vault and the session: no debugger attaches to it.
const DEBUG = ["remote-debugging-port", "remote-debugging-pipe", "inspect", "inspect-brk", "inspect-port", "inspect-brk-node"];
if (app.isPackaged && DEBUG.some((s) => app.commandLine.hasSwitch(s))) quit("a packaged Taji refuses debugging switches");

// Playwright's launch puts its debugging switches before the app's path.
const argv = process.argv.slice(1).filter((a) => !/^--(inspect|remote-debugging)/.test(a));
if (process.defaultApp) argv.shift();
const flags = parse(launched(argv, () => process.platform === "darwin" && app.isPackaged && app.getLoginItemSettings().wasOpenedAtLogin)) ?? quit(USAGE);

const port = (() => {
  try {
    return wirePort();
  } catch (e) {
    return quit((e as Error).message);
  }
})();
if (!process.env.TAJI_BIN) {
  process.env.TAJI_BIN = app.isPackaged ? join(process.resourcesPath, "bin", process.platform === "win32" ? "taji.exe" : "taji") : quit("set TAJI_BIN to the taji binary");
}

// Chromium's profile: by `productName` it would land in `~/Library/Application
// Support/Taji`, the kernel's own default state dir.
app.setPath("userData", join(stateDir(), "electron"));
const CLOSED_ONCE = join(app.getPath("userData"), "closed-once");
/** The main window's place (`place.ts`). */
const PLACE = join(app.getPath("userData"), "place.json");

// Windows shows a notification only when the process's id is the Start menu shortcut's, set before any UI. The installer
// writes the shortcut without it; the window its kernel starts stamps it ("update" changes only the given properties).
const AUMID = "is.taji.app";
if (process.platform === "win32") app.setAppUserModelId(AUMID);

// The lock lives in `userData`, so it is one window per state dir, one per kernel.
if (!app.requestSingleInstanceLock({ flags })) {
  app.exit(0);
  process.exit(0);
}

/** `taji ui` with `args`, detached, its output in `window.log`: the lock released first, so the kernel's keyed window takes it. */
function uiProcess(args: string[]) {
  app.releaseSingleInstanceLock();
  mkdirSync(stateDir(), { recursive: true });
  const log = openSync(join(stateDir(), "window.log"), "a");
  return spawn(process.env.TAJI_BIN as string, ["ui", ...args], { detached: true, stdio: ["ignore", log, log], env: handOffEnv(process.env), windowsHide: true });
}
/** `uiProcess`, then this process gone. */
function handOff(args: string[]): never {
  uiProcess(args).unref();
  app.exit(0);
  process.exit(0);
}
const handing = handsOff(app.isPackaged, flags.keyed, process.env);
// A hand-off may show the starting page (`handOffStarting`): on a profile of its own, as the keyed window takes this one.
if (handing) {
  app.releaseSingleInstanceLock();
  app.setPath("userData", join(stateDir(), "electron", "starting"));
}
if (!handing && process.platform === "win32" && stampsShortcut(app.isPackaged, process.env)) {
  const lnk = join(app.getPath("appData"), "Microsoft", "Windows", "Start Menu", "Programs", "Taji.lnk");
  if (!shell.writeShortcutLink(lnk, "update", { target: process.execPath, appUserModelId: AUMID }))
    console.error(`taji ui: no AppUserModelID on ${lnk}: Windows will show no Taji notifications`);
}
// Read once, by the window that holds the lock: the kernel wrote it and closed the pipe.
const key = flags.keyed ? (keyOf(readFileSync(0, "utf8")) ?? quit("--keyed: no window key on stdin")) : undefined;

// Chromium resolves no name: a frame's DNS prefetch would otherwise ask one, which no content policy stops. It maps IP
// literals and `*.localhost` too, so the kernel's address and each plugin's frames host (`framesAt`) are excepted; every
// page loads from them, and the update's fetches are Node's.
app.commandLine.appendSwitch("host-resolver-rules", "MAP * ~NOTFOUND, EXCLUDE 127.0.0.1, EXCLUDE *.localhost");
// Before any contents exists, so the page, the sounder and the sheet's view all carry it; a subframe uses its embedder's.
app.on("web-contents-created", (_e, contents) => contents.setWebRTCIPHandlingPolicy("disable_non_proxied_udp"));
/** The keys the Mac's menu names but the page runs (`keys.ts`), each as its keydown. */
const MENU_KEYS = { ",": "Comma", "/": "Slash" } as const;
const menuKey = (key: keyof typeof MENU_KEYS): KeyboardEventInit => ({ key, code: MENU_KEYS[key], metaKey: true });
// Typed, a menu item's key is the page's alone, as it was before the menu named it (a held one acts once there); clicked,
// the item sends its key to the page (`preload.ts`).
if (process.platform === "darwin")
  app.on("web-contents-created", (_e, contents) =>
    contents.on("before-input-event", (_event, input) =>
      contents.setIgnoreMenuShortcuts(input.meta && !input.control && !input.alt && !input.shift && Object.hasOwn(MENU_KEYS, input.key)),
    ),
  );
/**
 * The proxy and a clean profile (`profile.ts`) before the first load: WebRTC over TCP then goes to the kernel, which is not
 * one. No bypass rule: Chromium sends loopback and link-local direct on its own, and `<local>` would send every name without
 * a period direct. Taji draws dark only, so the OS's title bar and menus are dark before the first window too.
 */
const proxied = app.whenReady().then(() => {
  nativeTheme.themeSource = "dark";
  return Promise.all([session.defaultSession.setProxy({ mode: "fixed_servers", proxyRules: `127.0.0.1:${port}` }), clean(session.defaultSession)]);
});

const APP = `http://127.0.0.1:${port}/app/`;
const ORIGIN = `http://127.0.0.1:${port}`;
const taji = wire(port, wireToken);
/** For what a quit or a restart asks: a hung kernel holds neither past `ASK_MS`. */
const brisk = wire(port, wireToken, undefined, undefined, () => ASK_MS);
const patient = wire(port, wireToken, undefined, undefined, () => PATIENT_MS);
let win: BrowserWindow | null = null;
/** Holds the window's page awake while hidden, or lets it be throttled again. */
let awake: ((on: boolean) => void) | null = null;
/** The window's starting page, then its own: a running kernel answers before the first has loaded. */
let load: ((url: string) => Promise<unknown>) | null = null;
/** The link sheet over the main page's pane (`sheet.ts`), made with the window. */
let sheet: ReturnType<typeof sheets> | null = null;
/** The window shows a failure in place of its page: asked open again, it tries again. */
let failed = false;
/** The newest `attach`, the one that says what became of the page. */
let attaches = 0;
/** The Agent's own window (`?view=agent`), and whether its closing docks the Agent back, else hides it (the chat runs on). */
let agentWin: BrowserWindow | null = null;
/** Where the main page can take the Agent (`"desk"`), or `null` when it has no place. */
let docks: "desk" | null = null;
const setDocks = (at: "desk" | null) => {
  docks = at;
  agentWin?.webContents.send("agent.docks", at);
};
let docking = true;
/** The main page's pending ask for the Agent window, returned once on `agent.asked`. */
let agentAsk: ChatAsk | null = null;
/** The panes popped out (`?view=monitor`), each in a window of its own. */
const mini = monitors<BrowserWindow>();
/** The page that plays cues while the window is closed: `?gate=sound`, never shown. */
let sounder: BrowserWindow | null = null;
/** The page that answers `ui/capture` while the window is closed: `?gate=capture`, never shown, one pane 390 px wide. */
let capturer: BrowserWindow | null = null;
let tray: Tray | null = null;
let kernelGone = false;
/** A refusal before the kernel was ever up is its boot, which `attach` reports. */
let seen = false;
let quitting = false;
/** The quit confirm is up: another Cmd+Q adds nothing. */
let asking = false;
let poweringOff = false;
/** Whether the page shown draws on WebGL (`--gl`), as its last mint asked. */
let pageGl = flags.gl;
/** A form asked before the page reads `/app/`: the next mint or page load carries it. */
let pending: { form: string; target?: string } | null = null;
const crashes: number[] = [];
let listening = false;

/** Hosts the user said not to be asked about again; forgotten at quit. */
const trusted = new Set<string>();
/** Windows showing a link's box: a second click there is dropped. */
const boxed = new WeakSet<BrowserWindow>();
const clipped = (to: string) => (to.length > 300 ? `${to.slice(0, 240)}…${to.slice(-40)}` : to);
const SOURCE = "https://github.com/TajiAI/Taji";
const NOTICE = "Open source under Apache-2.0, with no warranty.";
async function about() {
  const { response } = await dialog.showMessageBox({ message: "Taji", detail: `${NOTICE}\nSource: ${SOURCE}`, buttons: ["Open the source page", "Close"], defaultId: 1, cancelId: 1 });
  if (response === 0) void shell.openExternal(SOURCE);
}
// `openExternal` only on `verdict` (`allowed.ts`): Taji's and the served forms' pages
// open, any other https link asks in a box on the window clicked, the rest are refused. A page that never shows opens nothing.
const leave = async (to: string, from: BrowserWindow | null) => {
  if (!from) return console.error(`link to ${URL.parse(to)?.hostname ?? "an unparseable URL"} from a page that never shows: not opened`);
  const said = verdict(to, formRows((await taji.read("link/forms").catch(() => null))?.body));
  // What opens, shows and is copied is the parsed URL, the one `verdict` judged and the box names.
  const url = URL.parse(to);
  const host = url?.hostname ?? "";
  const href = url?.href ?? to;
  if (said === "open" || (said === "ask" && trusted.has(host))) return void shell.openExternal(href);
  if (boxed.has(from) || from.isDestroyed()) return;
  boxed.add(from);
  try {
    if (said === "ask") {
      const { response, checkboxChecked } = await dialog.showMessageBox(from, {
        type: "question",
        message: `Open ${host} in your browser?`,
        detail: clipped(href),
        buttons: ["Open", "Copy link", "Cancel"],
        defaultId: 0,
        cancelId: 2,
        checkboxLabel: `Don't ask again for ${host} until Taji quits`,
      });
      if (response === 0) {
        if (checkboxChecked) trusted.add(host);
        void shell.openExternal(href);
      }
      if (response === 1) clipboard.writeText(href);
    } else {
      const { response } = await dialog.showMessageBox(from, {
        type: "warning",
        message: "Taji did not open this link",
        detail: `${said.refused}\n\n${clipped(to)}`,
        buttons: ["OK", "Copy link"],
        defaultId: 0,
        cancelId: 0,
      });
      if (response === 1) clipboard.writeText(to);
    }
  } finally {
    boxed.delete(from);
  }
};
const said = (words: string) => page(escape(words));
const STARTING = page(startingHtml(undefined, false, ""));
/** The main window's frame and place, which the hand-off's starting page takes too, so the one window replaces the other in place. */
const startWith = {
  minWidth: MAIN_WIDTH,
  autoHideMenuBar: true,
  backgroundColor: "#0f0f0f", // `--surface-1`, the page's own `html` background
} as const;

const kept = () => readPlace(PLACE, (r) => screen.getDisplayMatching(r).workArea, screen.getPrimaryDisplay().workArea);

/** The starting page through `show`, kept to the kernel's newest boot step since `since` and, past `LATE_MS`, the log's path, until the returned stop. */
function starting(show: (url: string) => Promise<unknown> | undefined, since = Date.now()): () => void {
  const log = join(stateDir(), "taji.log");
  let shown = startingHtml(undefined, false, log);
  const ticking = setInterval(() => {
    const html = startingHtml(stepOf(tail(log), since), Date.now() - since >= LATE_MS, log);
    if (html === shown) return;
    shown = html;
    show(page(html))?.catch(() => {});
  }, 500);
  return () => clearInterval(ticking);
}

/** Whether something listens on the wire's port. */
const listens = () =>
  new Promise<boolean>((done) => {
    const probe = connect(port, "127.0.0.1", () => {
      probe.destroy();
      done(true);
    });
    probe.on("error", () => done(false));
  });

/**
 * The first hand-off of a packaged window opened the normal way: where no kernel listens yet, this process shows the
 * starting page while the kernel `taji ui` starts boots, and leaves once `taji ui` has (the kernel's keyed window then
 * shows the page), saying why where it failed, and trying again when the Dock's icon asks. `--background`, or a kernel already listening, hands off at once.
 */
async function handOffStarting(args: string[]) {
  if (flags.background || (await listens())) handOff(args);
  const first = { since: Date.now(), ui: uiProcess(args) };
  await app.whenReady();
  nativeTheme.themeSource = "dark";
  const at = kept();
  const shown = new BrowserWindow({
    ...startWith,
    ...at.bounds,
    title: "Taji",
    webPreferences: { sandbox: true, contextIsolation: true, javascript: false },
  });
  // Not full screen: on a Mac that is a Space of its own, which the window replacing this one would leave.
  if (at.maximized) shown.maximize();
  shown.webContents.on("will-navigate", (e) => e.preventDefault());
  const watch = ({ since, ui }: typeof first) => {
    shown.loadURL(STARTING).catch(() => {});
    const stop = starting((url) => (shown.isDestroyed() ? undefined : shown.loadURL(url)), since);
    const failed = (why: string) => {
      stop();
      if (shown.isDestroyed()) return;
      shown.loadURL(said(`Taji did not open: ${why}`)).catch(() => {});
      app.once("activate", () => shown.isDestroyed() || watch({ since: Date.now(), ui: uiProcess(args) }));
    };
    ui.once("error", (err) => failed(err.message));
    ui.once("exit", (code) => {
      if (code === 0) return app.exit(0);
      const lines = tail(join(stateDir(), "window.log")).split(/\r?\n/);
      failed(lines.findLast((line) => line.startsWith("taji ui: "))?.slice("taji ui: ".length) ?? `taji ui exited ${code ?? "on a signal"}`);
    });
  };
  watch(first);
}
const sleep = (ms: number) => new Promise((wake) => setTimeout(wake, ms));
const cue = cues(
  (path) => taji.read(path),
  (sound, volume, file) => (win ?? sounder)?.webContents.send("cue", { sound, volume, file }),
  (title) => parked(title, win?.isFocused() ?? false).forEach((one) => notify(one.title, one.body)),
);
/** The kept `taji.open_at_login` and the OS's own registration of it, brought together. */
const atLogin = openAtLogin(app, {
  read: async () => {
    const { status, body } = await taji.read("ui/settings");
    if (status !== 200) throw new Error(`ui/settings answered ${status}`);
    return (body as Record<string, unknown>)[AT_LOGIN] === true;
  },
  write: async (value) => {
    const { status } = await taji.verb("ui/settings", "set", { key: AT_LOGIN, value });
    if (status !== 200) throw new Error(`ui/settings/set answered ${status}`);
  },
});
/** Both pages play a cue unasked: no gesture comes first. */
const PAGE = {
  sandbox: true,
  contextIsolation: true,
  nodeIntegration: false,
  preload: join(import.meta.dirname, "preload.cjs"),
  autoplayPolicy: "no-user-gesture-required",
  // Only a packaged app registers with the OS: its page alone offers the setting (`preload.ts`).
  additionalArguments: app.isPackaged ? ["--open-at-login"] : [],
} satisfies Electron.WebPreferences;

/** The window closed to the tray: its cues play on in a page that never shows, its timers unthrottled. */
function sounding() {
  if (sounder || quitting || kernelGone) return;
  const made = new BrowserWindow({ show: false, webPreferences: { ...PAGE, backgroundThrottling: false } });
  sounder = made;
  made.on("closed", () => void (sounder === made && (sounder = null)));
  guard(made, null, () => made.destroy());
  made.loadURL(`${APP}?gate=sound`);
}

/** A Restart: the sound page made anew, on the new kernel run. */
function resound() {
  const old = sounder;
  if (!old) return;
  sounder = null;
  old.destroy();
  sounding();
}

/** The window closed to the tray: `ui/capture` is answered by a page on a nonce of its own that never shows. */
function capturing() {
  if (capturer || quitting || kernelGone) return;
  // A capture is that display's pixels (1x or 2x): the sharpest one reads best on a phone.
  const sharpest = screen.getAllDisplays().reduce((a, b) => (b.scaleFactor > a.scaleFactor ? b : a));
  const made = new BrowserWindow({
    show: false,
    useContentSize: true,
    width: 390,
    height: 600,
    x: sharpest.bounds.x,
    y: sharpest.bounds.y,
    backgroundColor: "#0f0f0f",
    webPreferences: { ...PAGE, backgroundThrottling: false },
  });
  // The page's zoom is per host, the user's; a capture is drawn at none, whatever the window is zoomed to.
  made.webContents.setZoomMode("isolated");
  capturer = made;
  made.on("closed", () => void (capturer === made && (capturer = null)));
  guard(made, null, () => made.destroy());
  // The window reopened first destroys it: nothing left to load.
  pageUrl(flags.gl)
    .then((url) => made.loadURL(`${url}&gate=capture`))
    .catch(() => made.isDestroyed() || made.destroy());
}

/** A Restart: the capture page made anew, on the new kernel run. */
function recapture() {
  const old = capturer;
  if (!old) return;
  capturer = null;
  old.destroy();
  capturing();
}

/** Asked for by the user (the item's Open), their agent (`ui_open`) or a link step done in the browser (`front`), so it takes the front from whatever has it. */
function front(w: BrowserWindow) {
  app.focus({ steal: true });
  w.focus();
}

/** A page navigates nowhere but `/app/`, its links going to `leave` from `from`; a crash or a failed load is `gone`'s. */
function guard(made: BrowserWindow, from: BrowserWindow | null, gone: (why: string) => void) {
  made.webContents.on("will-navigate", (e, to) => {
    if (!to.startsWith(APP)) {
      e.preventDefault();
      void leave(to, from);
    }
  });
  made.webContents.setWindowOpenHandler(({ url }) => {
    void leave(url, from);
    return { action: "deny" };
  });
  made.webContents.on("render-process-gone", (_e, details) => gone(`renderer ${details.reason}`));
  crashedIfStillHung(made.webContents);
  made.webContents.on("did-fail-load", (_e, code, words, _url, mainFrame) => {
    if (mainFrame && code !== -3) gone(words);
  });
}

/** The window, fronted or made; whether it now wants `attach`: a new one, or one that showed a failure. */
function open() {
  const again = failed;
  failed = false;
  if (win) {
    win.show();
    front(win);
    if (again) void load?.(STARTING).catch(() => {});
    return again;
  }
  sounder?.destroy();
  capturer?.destroy();
  const at = kept();
  const made = new BrowserWindow({ ...startWith, ...at.bounds, title: IDLE, webPreferences: PAGE });
  if (at.maximized) made.maximize();
  if (at.fullScreen) made.setFullScreen(true);
  keepPlace(PLACE, made, at);
  awake = throttled(made.webContents);
  made.on("page-title-updated", (e) => e.preventDefault());
  guard(made, made, (why) => void recover(why));
  sheet = sheets({ session, WebContentsView }, made, taji, (to) => void leave(to, made), () => pageGl, key);
  made.webContents.on("did-finish-load", () => {
    if (pending) ask(pending.form, pending.target);
  });
  // A new page has drawn no place for the Agent yet: it says so as it mounts. Only the page itself: `did-start-loading`
  // also fires for a frame inside it, which cleared what the mounted page had said.
  made.webContents.on("did-start-navigation", ({ isMainFrame, isSameDocument }) => void (isMainFrame && !isSameDocument && setDocks(null)));
  // The page's `close.once` closes it again with `window.close()`, which the mark lets through.
  made.on("close", (e) => {
    if (quitting || kernelGone || existsSync(CLOSED_ONCE) || !made.webContents.getURL().startsWith(APP)) return;
    e.preventDefault();
    writeFileSync(CLOSED_ONCE, "");
    made.loadURL(`${APP}#close=once`);
  });
  made.on("closed", () => {
    win = null;
    awake = null;
    load = null;
    sheet = null;
    // The popped-out Agent closes too, with no dock; the kernel stops its agent unless a turn runs.
    if (agentWin) {
      agentWin.close();
      void taji.verb("agent", "stop", {}).catch(() => {});
    }
    mini.closeAll();
    if (!tray) return app.quit();
    app.dock?.hide();
    sounding();
    capturing();
  });
  win = made;
  // A window made while the Dock tile is hidden opens behind the frontmost app.
  void app.dock?.show().then(() => front(made));
  load = inTurn((url) => made.loadURL(url));
  void load(STARTING).catch(() => {});
  return true;
}

/** The Agent in its own window, at its kept bounds while they lie on a display; a second ask fronts it. */
async function openAgent() {
  if (agentWin) return front(agentWin);
  const read = await taji.read("ui/settings").catch(() => null);
  if (agentWin) return front(agentWin);
  if (!win) return;
  const kept = read?.status === 200 ? (read.body as Record<string, unknown>)["taji.agent.window"] : null;
  const home = screen.getDisplayMatching(win.getBounds()).workArea;
  const made = new BrowserWindow({
    ...placed(kept, (r) => screen.getDisplayMatching(r).workArea, home),
    minWidth: MIN_WIDTH,
    title: "Taji Agent",
    autoHideMenuBar: true,
    backgroundColor: "#0f0f0f",
    webPreferences: PAGE,
  });
  throttled(made.webContents);
  guard(made, made, (why) => void loadAgent(why));
  made.on("page-title-updated", (e) => e.preventDefault());
  made.on("close", () => void keepAgentBounds());
  made.on("closed", () => {
    agentWin = null;
    agentAsk = null;
    win?.webContents.send("agent.back", docking);
  });
  agentWin = made;
  docking = true;
  await loadAgent();
}

/** Its page on a nonce of its own: `ui/open`'s replaces the main page's, which that page has spent. */
async function loadAgent(why?: string) {
  if (why && crashLoop()) {
    agentWin?.loadURL(said(`The Agent's page stopped: ${why}. Close this window to dock it back.`));
    return;
  }
  try {
    const url = await pageUrl(flags.gl);
    await agentWin?.loadURL(`${url}&view=agent`);
  } catch (err) {
    agentWin?.loadURL(said((err as Error).message));
  }
}

const keepAgentBounds = () =>
  agentWin ? brisk.verb("ui/settings", "set", { key: "taji.agent.window", value: agentWin.getNormalBounds() }).then(() => {}, () => {}) : Promise.resolve();

/** `ask`'s pane in a mini-monitor, at the kept bounds while they lie on a display, clear of the others open; a second ask fronts it. Why not, when it is one too many. */
async function openMonitor(ask: MonitorAsk): Promise<string | null> {
  const read = await taji.read("ui/settings").catch(() => null);
  if (!win) return null;
  const kept = read?.status === 200 ? (read.body as Record<string, unknown>)["taji.monitor.window"] : null;
  const home = screen.getDisplayMatching(win.getBounds()).workArea;
  const one = mini.open(
    ask,
    () =>
      new BrowserWindow({
        ...monitorPlaced(kept, (r) => screen.getDisplayMatching(r).workArea, home, mini.list().map(({ pane }) => mini.get(pane)!.getBounds())),
        minWidth: MONITOR_WIDTH,
        minHeight: MONITOR_HEIGHT,
        alwaysOnTop: true,
        title: ask.title,
        autoHideMenuBar: true,
        backgroundColor: "#0f0f0f",
        webPreferences: PAGE,
      }),
  );
  if (!one) return `${MAX_OPEN} mini-monitors are open: close one first.`;
  const { window: made, opened } = one;
  if (!opened) {
    front(made);
    return null;
  }
  guard(made, made, (why) => void loadMonitor(ask, why));
  made.on("page-title-updated", (e) => e.preventDefault());
  made.on("close", () => void keepMonitorBounds(made));
  void loadMonitor(ask);
  return null;
}

/** One mint and load at a time: each `ui/open` kills the nonce before it. */
const monitorTurn = inTurn(async (query) => {
  const url = await pageUrl(flags.gl);
  const pane = Number(new URLSearchParams(query).get("pane"));
  await mini.get(pane)?.loadURL(`${url}&${query}`);
});

async function loadMonitor({ desk, pane }: MonitorAsk, why?: string) {
  if (why && crashLoop()) {
    mini.get(pane)?.loadURL(said(`This mini-monitor's page stopped: ${why}. Close this window.`));
    return;
  }
  await monitorTurn(`view=monitor&desk=${encodeURIComponent(desk)}&pane=${pane}&top=${mini.get(pane)?.isAlwaysOnTop() ? 1 : 0}`).catch((err: Error) => mini.get(pane)?.loadURL(said(err.message)));
}

const keepMonitorBounds = (made: BrowserWindow) =>
  brisk.verb("ui/settings", "set", { key: "taji.monitor.window", value: made.getNormalBounds() }).then(() => {}, () => {});

/** The kernel, booted if nothing answers, and this process listening to it. */
async function reach() {
  try {
    await taji.root();
  } catch (err) {
    if (!(err instanceof NotListening || err instanceof Unauthorized)) throw err;
    await boot(wireToken);
  }
  // The kernel answered: a quit before the probe's next tick is its going, not its boot.
  seen = true;
  if (listening) return;
  listening = true;
  // Before any frame is heard: the first is the start's, where the OS's switch wins.
  void atLogin();
  void hear();
  void lookAtExits();
  setInterval(() => void lookAtExits(), 30_000);
}

/** `--background`: the kernel and the pages a window closed to the tray leaves, no window. One opened meanwhile has its own. */
async function background() {
  app.dock?.hide();
  try {
    await reach();
  } catch (err) {
    return console.error(`taji ui: ${(err as Error).message}`);
  }
  if (win) return;
  sounding();
  capturing();
}

/** The kernel, then this window's page. */
async function attach(form?: string, target?: string, gl = flags.gl) {
  const mine = ++attaches;
  const stop = starting((url) => load?.(url));
  try {
    await reach().finally(stop);
    // A Restart began another meanwhile.
    if (mine !== attaches) return;
    load?.(page(startingHtml("opening the window", false, ""))).catch(() => {});
    await mint(form, target, gl);
  } catch (err) {
    if (mine === attaches) fail((err as Error).message);
  }
}

/** The window's page is `words`, a failure, until it is asked open again. */
function fail(words: string) {
  failed = true;
  load?.(said(words)).catch(() => {});
}

/** A page URL on a fresh nonce. */
async function pageUrl(gl: boolean): Promise<string> {
  // The token file is rewritten at each launch; a read between its unlink and write is stale.
  let answer: Awaited<ReturnType<typeof taji.verb>> | undefined;
  for (const deadline = Date.now() + 5000; !answer; ) {
    try {
      answer = await taji.verb("ui", "open", { ...(gl ? { gl: true } : {}), ...(key ? { key } : {}) });
    } catch (err) {
      if (!(err instanceof Unauthorized) || Date.now() > deadline) throw err;
      await sleep(250);
    }
  }
  const url = (answer.body as { url?: string }).url;
  if (answer.status !== 200 || !url) throw new Error(`ui/open refused: ${answer.status} ${JSON.stringify(answer.body)}`);
  return url;
}

async function mint(form?: string, target?: string, gl = flags.gl) {
  // A new page draws no pane for the old one's sheet.
  sheet?.close();
  const url = await pageUrl(gl);
  pageGl = gl;
  if (pending) ({ form, target } = pending);
  pending = null;
  await load?.(
    url + (form ? `&form=${form}` : "") + (target ? `&target=${target.replaceAll("/", "%2F")}` : ""),
  );
}

/** A form for the open window: a fragment change, so the page keeps its state and spends no nonce. */
function ask(form: string, target?: string) {
  // `boot()` has replaced the nonce query with `/app/`; before that a fragment would load anew.
  if (win?.webContents.getURL() !== APP) {
    pending = { form, target };
    return;
  }
  pending = null;
  win.loadURL(`${APP}#form=${form}${target ? `&target=${encodeURIComponent(target)}` : ""}`);
}

/** A fourth crash in a minute: a loop would otherwise spin the kernel's nonce. */
function crashLoop() {
  const now = Date.now();
  while (crashes.length > 0 && (crashes[0] as number) < now - 60_000) crashes.shift();
  crashes.push(now);
  return crashes.length > 3;
}

async function recover(why: string) {
  if (crashLoop()) {
    failed = true;
    win?.loadURL(said(`Taji's page stopped: ${why}. Open Taji from the ${process.platform === "darwin" ? "menu bar" : "system tray"} to try again.`));
    return;
  }
  console.error(`taji ui: ${why}, reopening`);
  await mint().catch((err: Error) => fail(err.message));
}

/** Stops the kernel, `stopExits` the exits it holds too, then quits; the kernel's held exits instead when it refused over them. */
async function quitTaji(stopExits: boolean): Promise<string[] | null> {
  if (quitting) return null;
  quitting = true;
  const gone = () => {
    kernelGone = true;
    app.quit();
  };
  // The Agent window's and the mini-monitors' bounds before the kernel goes: their own close comes after.
  await Promise.all([keepAgentBounds(), ...mini.list().map(({ pane }) => keepMonitorBounds(mini.get(pane)!))]);
  const answer = await brisk.verb("ui", "quit", stopExits ? { stop_exits: true } : {}).catch(() => null);
  const refused = answer && heldRefusal(answer.status, answer.body);
  if (refused) {
    quitting = false;
    return refused;
  }
  // The probe ends this once the port closes; a kernel slow to stop does not keep the window.
  if (answer) setTimeout(gone, 5000);
  else gone();
  return null;
}

/** What Taji held at the last look (`busy`'s `held`). */
let held: string[] = [];
let slept: { at: number; held: number } | null = null;
const shown = new Set<Notification>();
/** The suspensions of the last look, each told by an OS notification. */
const told = new Set<string>();

/** An OS notification, kept until it is clicked or closed; its click opens or fronts the window. */
function notify(title: string, body: string) {
  if (!Notification.isSupported()) return;
  const note = new Notification({ title, body });
  shown.add(note);
  note.on("click", () => open() && void attach());
  note.on("close", () => shown.delete(note));
  note.show();
}

async function lookAtExits() {
  if (quitting || kernelGone) return;
  const busy = await seats(taji);
  if (busy) held = busy.held;
  const exits = await taji.read("trading/exits").catch(() => null);
  if (exits?.status !== 200) return;
  for (const said of suspensions((exits.body as { rows: ExitsRow[] }).rows, told)) notify("Taji did not send an exit", said);
}

/**
 * Each fire the kernel frames, told to the OS when the page is not showing it, and each frame's sound cue
 * (`cues.ts`); the socket reopens when it ends, with the last `seq` heard as `since`, and tells what fired while it was
 * down: the alerts its `hello` names, or every Desk's on a resync or a `lagged`.
 */
const hear = latest(listen);
async function listen(signal: AbortSignal) {
  const seen: Seen = new Map();
  let based: Promise<void> | null = null;
  let since: number | undefined;
  const fired = async (desk: string, id: string) => {
    await based;
    const read = await taji.read(`desk/${desk}/watches/${id}`);
    if (read.status !== 200) return;
    for (const { title, body } of posts(read.body as Watch, seen, win?.isFocused() ?? false)) notify(title, body);
  };
  const eachDesk = async (take: (rows: Watch[]) => void) => {
    const desks = await taji.read("desks");
    if (desks.status !== 200) return;
    for (const { id } of desks.body as { id: string }[]) {
      const rows = await taji.read(`desk/${id}/watches`);
      if (rows.status === 200) take(rows.body as Watch[]);
    }
  };
  const told = (rows: Watch[]) => {
    for (const row of rows) for (const { title, body } of posts(row, seen, win?.isFocused() ?? false)) notify(title, body);
  };
  while (!signal.aborted && !quitting && !kernelGone) {
    await taji
      .changes(
        (event, frame) => {
          if (typeof frame.seq === "number") since = frame.seq;
          const hit = event === "changed" ? watched(frame.path ?? "") : null;
          if (hit) void fired(...hit).catch(() => {});
          if (event === "changed" && (frame.path === "ui/settings" || frame.path === "ui/sounds")) cue.forget();
          if (event === "changed" && frame.path === "ui/settings") void atLogin();
          cue.frame(event, frame);
        },
        signal,
        (hello) => {
          since = hello.seq;
          void cue.start();
          if (based === null) {
            based = eachDesk((rows) => baseline(rows, seen)).catch(() => {});
            return;
          }
          const lost = missed(hello);
          if (lost === "all") void based.then(() => eachDesk(told)).catch(() => {});
          else for (const hit of lost) void fired(...hit).catch(() => {});
          if (hello.reread || hello.paths?.some((path) => path === "ui/settings" || path === "ui/sounds")) cue.forget();
          if (hello.reread || hello.paths?.includes("ui/settings")) void atLogin();
        },
        since,
      )
      .catch(() => {});
    await sleep(5000);
  }
}

/** The user's own quit: asked first while something runs or Taji holds an exit, when the wire cannot say, and when the kernel refuses over held exits. */
async function confirmQuit() {
  if (quitting || asking) return;
  asking = true;
  try {
    const agreed = async (said: string) => {
      const { response } = await dialog.showMessageBox({
        type: "warning",
        message: "Quit Taji?",
        detail: said,
        buttons: ["Quit Taji", "Cancel"],
        defaultId: 1,
        cancelId: 1,
      });
      return response === 0;
    };
    await askedQuit(await seats(brisk), agreed, quitTaji);
  } finally {
    asking = false;
  }
}

/** The kernel went without this window's quit: a `ui/quit` from elsewhere ends the app; anything else asks. */
async function stopped() {
  const log = join(stateDir(), "taji.log");
  // The exit line can land just after the listener closes.
  await sleep(1000);
  const verdict = quitVerdict(tail(log));
  console.error(`taji ui: stopped: asked=${verdict.asked} line=${JSON.stringify(verdict.line)}`);
  // `exit`, not `quit`: a packaged app's quit seconds after its page loaded hangs in Electron's teardown,
  // and with the kernel gone there is nothing left to close.
  if (verdict.asked) return app.exit(0);
  void cue.stopped();
  app.focus({ steal: true });
  const { response } = await dialog.showMessageBox({
    type: "error",
    message: "Taji stopped unexpectedly.",
    detail: `Its log is ${log}.${unwatched()}`,
    buttons: ["Restart Taji", "Quit"],
    defaultId: 0,
    cancelId: 1,
  });
  if (response !== 0) return app.quit();
  await restart();
}

/** The held exits the kernel no longer watches, as a sentence after another; none held, nothing. */
const unwatched = () =>
  held.length === 0 ? "" : ` ${held.length === 1 ? "1 exit Taji held is" : `${held.length} exits Taji held are`} not watched until Taji is open again: ${held.join(", ")}.`;

/** The kernel listens and has left every ask unanswered: the user is offered its Restart. */
async function silent() {
  const log = join(stateDir(), "taji.log");
  // A kernel still booting takes the connect and answers once it is up.
  if (quitting || asking || kernelGone || stepOf(tail(log), Date.now() - LATE_MS)) return;
  app.focus({ steal: true });
  const { response } = await dialog.showMessageBox({
    type: "warning",
    message: "Taji is not answering.",
    detail: `Restart stops it and opens it again. Its log is ${log}.${unwatched()}`,
    buttons: ["Restart Taji", "Keep waiting"],
    defaultId: 1,
    cancelId: 1,
  });
  if (response !== 0 || quitting || kernelGone) return;
  // The stop is the user's: the probe says nothing of it.
  kernelGone = true;
  const answer = await brisk.verb("ui", "quit", {}).catch(() => null);
  if (answer && answer.status !== 200) {
    // It answers after all, and refuses to stop over the exits it holds.
    kernelGone = false;
    return void dialog.showMessageBox({ message: "Taji is answering again, so it was not restarted." });
  }
  // A keyed window's parent is the kernel that started it, and 1 once that has gone.
  const pid = key && process.ppid > 1 ? process.ppid : (bootedPid(whole(log)) ?? bootedPid(whole(`${log}.1`)));
  const stopped = pid !== undefined && ((answer !== null && (await ended(pid, PATIENT_MS))) || (await end(pid)));
  if (!stopped) {
    kernelGone = false;
    return fail(`Taji did not stop${pid === undefined ? "" : ` (process ${pid})`}. Its log is ${log}`);
  }
  await restart();
}

const whole = (path: string) => {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return "";
  }
};

/** A new kernel after one that has gone, and every page on it. */
async function restart() {
  if (key) handOff(uiArgs({ gl: flags.gl }));
  seen = false;
  kernelGone = false;
  open();
  await remint({
    main: () => attach(),
    agent: async () => {
      if (agentWin) await loadAgent();
      for (const one of mini.list()) await loadMonitor(one);
    },
    sounder: resound,
    capturer: recapture,
    hear,
  });
}

// Electron emits `ready` only once this module's top-level awaits settle, so
// nothing here awaits it.
if (handing) void handOffStarting(uiArgs(flags));
else proxied.then(() => {
  powerMonitor.on("shutdown", () => void (poweringOff = true));
  // Windows emits neither `shutdown` nor `before-quit` at logoff, and ends this process when the last `session-end` handler
  // returns (`native_window_views_win.cc`, WM_ENDSESSION): the kernel's stop, with no confirm, must finish inside it.
  if (process.platform === "win32")
    app.on("browser-window-created", (_e, w) => w.on("session-end", () => void (quitting || stopNow(port, wireToken()))));
  powerMonitor.on("suspend", () => void (slept = { at: Date.now(), held: held.length }));
  powerMonitor.on("resume", () => {
    if (slept && slept.held > 0) {
      const minutes = Math.max(1, Math.round((Date.now() - slept.at) / 60_000));
      notify(
        "Taji was asleep",
        `Taji was asleep ${minutes} min; ${slept.held} held exit${slept.held === 1 ? " was" : "s were"} not watched. A level crossed meanwhile is sent at market on the next live print.`,
      );
    }
    slept = null;
    void lookAtExits();
  });
  // `commit` is stage.sh's: the checkout's HEAD, `-dirty` when it had edits. macOS's About shows `Version <v> (<this>)`.
  const commitFile = join(process.resourcesPath, "commit");
  let version: string | undefined;
  if (app.isPackaged && existsSync(commitFile)) {
    const commit = readFileSync(commitFile, "utf8").trim();
    version = commit.slice(0, 12) + (commit.endsWith("-dirty") ? "-dirty" : "");
  }
  app.setAboutPanelOptions({
    ...(version && { version }),
    copyright: NOTICE,
    website: SOURCE,
  });
  // The role's own Zoom In key is Cmd+Plus, which macOS matches only with Shift held.
  const view: Electron.MenuItemConstructorOptions = {
    label: "View",
    submenu: [{ role: "resetZoom" }, { role: "zoomIn", accelerator: "CommandOrControl+=" }, { role: "zoomOut" }],
  };
  // A menu item clicked: its key, to the window in front.
  const pressed = (w: Electron.BaseWindow | undefined, key: keyof typeof MENU_KEYS) => (w instanceof BrowserWindow ? w : win)?.webContents.send("key", menuKey(key));
  Menu.setApplicationMenu(
    Menu.buildFromTemplate(
      process.platform === "darwin"
        ? [
            {
              role: "appMenu",
              submenu: [
                { role: "about" },
                { type: "separator" },
                { label: "Settings…", accelerator: "CommandOrControl+,", click: (_item, w) => pressed(w, ",") },
                { type: "separator" },
                { role: "services" },
                { type: "separator" },
                { role: "hide" },
                { role: "hideOthers" },
                { role: "unhide" },
                { type: "separator" },
                { role: "quit" },
              ],
            },
            // The close role's own Cmd+W would take the key before the page, which closes the focused pane with it (`keys.ts`).
            { label: "File", submenu: [{ role: "close", accelerator: "Shift+CommandOrControl+W" }] },
            { role: "editMenu" },
            view,
            { role: "windowMenu" },
            { role: "help", submenu: [{ label: "Keyboard Shortcuts", accelerator: "CommandOrControl+/", click: (_item, w) => pressed(w, "/") }] },
          ]
        : // Only for its keys: the windows hide the bar (`autoHideMenuBar`).
          [view],
    ),
  );
  // Only Taji's own pages ask, the main window's, the Agent's or a mini-monitor's: the sound page plays, and asks nothing; the capture page asks
  // only its own PNG.
  const from = (w: BrowserWindow | null, e: Electron.IpcMainInvokeEvent) => w !== null && e.sender === w.webContents && !!e.senderFrame?.url.startsWith(APP);
  const main = (e: Electron.IpcMainInvokeEvent) => from(win, e);
  const ours = (e: Electron.IpcMainInvokeEvent) => main(e) || from(agentWin, e);
  /** A mini-monitor's page, which acts on its own pane alone. */
  const monitor = (e: Electron.IpcMainInvokeEvent, pane: unknown) => from(mini.get(pane), e);
  const monitorOf = (e: Electron.IpcMainInvokeEvent) => mini.list().find(({ pane }) => monitor(e, pane));
  // The sheet's own contents on its own path: it says it has drawn, asks its close, the Agent out and the window forward, nothing else.
  const theSheet = (e: Electron.IpcMainInvokeEvent) => !!sheet?.holds(e.sender) && !!e.senderFrame?.url.startsWith(`${APP}sheet/`);
  ipcMain.handle("cue.refused", (e) => void (ours(e) && cue.refused()));
  if (process.platform === "darwin") ipcMain.handle("haptic", (e, kind) => void haptic(ours(e), kind));
  ipcMain.handle("agent.open", (e) => (ours(e) ? openAgent() : undefined));
  ipcMain.handle("agent.ask", async (e, value: unknown) => {
    const next = main(e) ? chatAskOf(value) : null;
    if (!next) return;
    agentAsk = next;
    await openAgent();
    agentWin?.webContents.send("agent.ask");
  });
  ipcMain.handle("agent.asked", (e) => {
    if (!from(agentWin, e)) return null;
    const held = agentAsk;
    agentAsk = null;
    return held;
  });
  ipcMain.handle("agent.docks", (e, at: unknown) => void (main(e) && setDocks(at === "desk" ? at : null)));
  ipcMain.handle("agent.canDock", (e) => (from(agentWin, e) ? docks : null));
  ipcMain.handle("agent.close", (e, dock: unknown) => {
    if (!ours(e) || !agentWin) return;
    docking = dock === true;
    agentWin.close();
  });
  ipcMain.handle("monitor.open", (e, value: unknown) => {
    const ask = main(e) ? monitorAskOf(value) : null;
    return ask ? openMonitor(ask) : null;
  });
  ipcMain.handle("monitor.setOnTop", (e, pane: unknown, onTop: unknown) => void (monitor(e, pane) && mini.setOnTop(pane, onTop)));
  // The page opens and places the sheet; either closes it, the welcome only itself (`sheet.ts`). Nothing the sheet does
  // reaches the page but its close and the Agent's pop-out.
  ipcMain.handle("sheet.open", async (e, value) => {
    const ask = asked(value);
    if (main(e) && ask) await sheet?.open(ask);
  });
  ipcMain.handle("sheet.place", (e, value) => void (main(e) && sheet?.place(rectOf(value))));
  ipcMain.handle("sheet.ready", (e) => void (theSheet(e) && sheet?.ready()));
  ipcMain.handle("sheet.close", (e) => void (theSheet(e) ? sheet?.close() : main(e) && sheet?.close("page")));
  // A page with a place for the Agent decides where the sheet's ask lands; the welcome and the first run have none, so the window opens here.
  ipcMain.handle("sheet.agent", async (e) => {
    if (!theSheet(e)) return;
    if (docks !== null) win?.webContents.send("agent.out");
    else await openAgent();
  });
  ipcMain.handle("front", (e) => void (theSheet(e) && win && front(win)));
  ipcMain.handle("quit", (e, stopExits: unknown) => (main(e) ? quitTaji(stopExits === true) : null));
  ipcMain.handle("recover", (e) => {
    const why = "the page threw while drawing";
    if (main(e)) return void recover(why);
    if (from(agentWin, e)) return void loadAgent(why);
    const one = monitorOf(e);
    if (one) void loadMonitor(one, why);
  });
  // The page's or a mini-monitor's hung plugin: its frames process killed, never the page's own.
  ipcMain.handle("frames.stop", (e, plugin: unknown) =>
    main(e) || monitorOf(e)
      ? stopFrames(
          e.sender.mainFrame.framesInSubtree.filter((f) => !f.detached),
          e.sender.mainFrame.osProcessId,
          plugin,
          (pid) => {
            try {
              process.kill(pid, "SIGKILL");
            } catch {
              // Gone already.
            }
          },
        )
      : [],
  );
  // The page's rect is in its CSS px; `capturePage` takes the window's.
  const capture = (w: BrowserWindow, rect: Electron.Rectangle | null) =>
    rect ? w.webContents.capturePage(scaleRect(rect, w.webContents.getZoomFactor())) : w.webContents.capturePage();
  // A rectangle's PNG, base64, for the page to attach or the kernel to answer a capture with: a null rect is the whole page,
  // and `maxEdge` shrinks a longer image to it, aspect kept.
  ipcMain.handle("snapshot.png", async (e, rect: unknown, opts?: unknown) => {
    const shot = main(e) ? win : from(capturer, e) ? capturer : null;
    const ask = snapshotAsk(rect, opts);
    if (!shot || !ask) return null;
    let image = await capture(shot, ask.rect);
    const { width, height } = image.getSize();
    const scale = ask.maxEdge ? ask.maxEdge / Math.max(width, height) : 1;
    if (scale < 1) image = image.resize({ width: Math.round(width * scale), height: Math.round(height * scale) });
    return image.toPNG().toString("base64");
  });
  // The page answers a capture in frames it paints, which it does not while hidden and throttled.
  ipcMain.handle("snapshot.awake", (e, on: unknown) => void (main(e) && awake?.(on === true)));
  session.defaultSession.setPermissionRequestHandler(async (_wc, permission, cb, details) => {
    const media = "mediaTypes" in details ? details.mediaTypes : undefined;
    if (!granted(permission, details.requestingUrl.startsWith(APP), media)) return cb(false);
    cb(permission !== "media" || process.platform !== "darwin" || (await systemPreferences.askForMediaAccess("microphone")));
  });
  session.defaultSession.setPermissionCheckHandler((_wc, permission, origin, details) => {
    try {
      return granted(permission, new URL(origin).origin === ORIGIN, details.mediaType ? [details.mediaType] : []);
    } catch {
      return false;
    }
  });

  // Linux's is a StatusNotifierItem, else a GtkStatusIcon; GNOME shows neither without its AppIndicator extension.
  const image = { darwin: "tray/TajiTemplate.png", win32: "Taji.ico" }[process.platform as string] ?? "tray/Taji.png";
  tray = new Tray(nativeImage.createFromPath(join(app.getAppPath(), image)));
  tray.setToolTip(`Taji · 127.0.0.1:${port}`);
  tray.setContextMenu(
    Menu.buildFromTemplate([
      { label: "Open Taji", click: () => open() && void attach() },
      { label: "About Taji", click: () => void about() },
      { type: "separator" },
      { label: "Quit Taji", click: () => void confirmQuit() },
    ]),
  );
  // Windows and Linux: activating the item opens the window (on Linux the host picks the gesture); the menu stays.
  if (process.platform !== "darwin") tray.on("click", () => open() && void attach());
  void watchAnswers(() => patient.read("busy"), silent);
  if (flags.background) void background();
  else {
    open();
    void attach(flags.form, flags.target);
  }
  app.on("activate", () => open() && void attach());
});

// Another `taji ui`'s flags, held to the rules this one's own passed.
function again(data: unknown): Flags | undefined {
  const f = (data as { flags?: Partial<Record<keyof Flags, unknown>> } | null)?.flags;
  return f ? parse(uiArgs(f)) : undefined;
}

// `open()` sets `win` before it returns, so this and the first window never both mint.
app.on("second-instance", async (_e, _argv, _cwd, data) => {
  await proxied;
  const asked = again(data);
  if (asked?.background) return;
  if (open()) void attach(asked?.form, asked?.target, asked?.gl);
  else if (asked?.form) ask(asked.form, asked.target);
});
// Cmd+Q and the Dock's Quit ask (quit.ts); logout and shutdown must not wait on a dialog.
app.on("before-quit", (e) => {
  // A quit before the tray is made (before ready) asks nothing.
  if (quitting || kernelGone || tray === null) return;
  e.preventDefault();
  // The computer is going down: the exits stop with it either way.
  if (poweringOff) void quitTaji(true);
  else void confirmQuit();
});
app.on("window-all-closed", () => {
  if (!tray) app.quit();
});

// A connect, not `/ws/live`: it needs no token, and only the listener's close
// answers it refused, where a socket can end on a kernel still up.
if (!handing) setInterval(() => {
  const probe = connect(port, "127.0.0.1", () => {
    seen = true;
    probe.destroy();
  });
  probe.on("error", (e: NodeJS.ErrnoException) => {
    if (e.code !== "ECONNREFUSED" || kernelGone || !seen) return;
    kernelGone = true;
    if (quitting) app.quit();
    else void stopped();
  });
}, 1000);
