// `main.ts` run for a test, in a process of its own: Electron stood in for, as Bun runs none, and each scenario's facts
// printed as one line of JSON.
import { mock } from "bun:test";
import { EventEmitter } from "node:events";

type Rect = { x: number; y: number; width: number; height: number };
const DISPLAYS: Rect[] = JSON.parse(process.env.DISPLAYS ?? '[{"x":0,"y":25,"width":1600,"height":1000}]');
const near = (r: Rect) => DISPLAYS.findLast((d) => r.x >= d.x) ?? DISPLAYS[0]!;

const windows: FakeWindow[] = [];
class FakeWindow extends EventEmitter {
  bounds: Rect;
  max = false;
  full = false;
  gone = false;
  urls: string[] = [];
  webContents = Object.assign(new EventEmitter(), { setWindowOpenHandler() {}, setZoomMode() {}, setBackgroundThrottling() {}, send() {}, getURL: () => this.urls.at(-1) ?? "" });
  constructor(readonly options: Partial<Rect> & { show?: boolean }) {
    super();
    const { x = 0, y = 0, width = 800, height = 600 } = options;
    this.bounds = { x, y, width, height };
    if (options.show !== false) windows.push(this);
  }
  loadURL = async (url: string) => void this.urls.push(url);
  show() {}
  focus() {}
  isFocused = () => true;
  isDestroyed = () => this.gone;
  isMaximized = () => this.max;
  isFullScreen = () => this.full;
  getNormalBounds = () => this.bounds;
  getBounds = () => this.bounds;
  maximize() {
    this.max = true;
    this.emit("maximize");
  }
  setFullScreen(on: boolean) {
    this.full = on;
    this.emit("enter-full-screen");
  }
  close() {
    this.emit("close", { preventDefault() {} });
    this.destroy();
  }
  destroy() {
    this.gone = true;
    this.emit("closed");
  }
}

const quits: string[] = [];
let userData = "";
const app = Object.assign(new EventEmitter(), {
  isPackaged: false,
  commandLine: { hasSwitch: () => false, appendSwitch() {} },
  dock: { show: async () => {}, hide() {} },
  setPath: (_name: string, path: string) => void (userData = path),
  getPath: () => userData,
  getAppPath: () => "/nowhere",
  requestSingleInstanceLock: () => true,
  releaseSingleInstanceLock() {},
  whenReady: async () => {},
  setAboutPanelOptions() {},
  focus() {},
  getLoginItemSettings: () => ({}),
  setLoginItemSettings() {},
  quit: () => void quits.push("quit"),
  exit: () => void quits.push("exit"),
});
const none = new EventEmitter();
const profile = { setProxy: async () => {}, clearStorageData: async () => {}, clearCache: async () => {}, clearCodeCaches: async () => {}, setPermissionRequestHandler() {}, setPermissionCheckHandler() {} };
mock.module("electron", () => ({
  app,
  BrowserWindow: FakeWindow,
  clipboard: {},
  dialog: {},
  ipcMain: { handle() {} },
  Menu: { setApplicationMenu() {}, buildFromTemplate: () => ({}) },
  nativeImage: { createFromPath: () => ({}) },
  nativeTheme: {},
  Notification: Object.assign(class {}, { isSupported: () => false }),
  powerMonitor: none,
  screen: { getPrimaryDisplay: () => ({ workArea: DISPLAYS[0], workAreaSize: DISPLAYS[0] }), getDisplayMatching: (r: Rect) => ({ workArea: near(r) }), getAllDisplays: () => [{ scaleFactor: 1, bounds: DISPLAYS[0] }] },
  session: { defaultSession: profile, fromPartition: () => profile },
  shell: {},
  systemPreferences: {},
  Tray: class extends EventEmitter {
    setToolTip() {}
    setContextMenu() {}
  },
  WebContentsView: class {},
}));

/** A wait never met is a hang, whatever the machine. */
const HANG_MS = 60_000;
const until = async (what: () => unknown) => {
  for (const deadline = Date.now() + HANG_MS; !what(); await Bun.sleep(20)) if (Date.now() > deadline) throw new Error(`never: ${what}; ${JSON.stringify({ urls: windows.map((w) => w.urls.map((url) => decodeURIComponent(url).slice(0, 400))), quits })}`);
};
/** The last page the newest window was sent to, its words where it is one the window wrote. */
const shown = () => decodeURIComponent(windows.at(-1)?.urls.at(-1) ?? "");
const opened = () => shown().includes("/app/?n=1");

process.defaultApp = true;
process.argv = [process.argv[0]!, "."];
Object.assign(process, { resourcesPath: "/nowhere" });

const scenarios: Record<string, () => Promise<unknown>> = {
  /** Moves the window to `MOVE`, closes it and opens it again. */
  async place() {
    await until(opened);
    const first = windows[0]!;
    const { bounds, max, full }: { bounds: Rect; max: boolean; full: boolean } = JSON.parse(process.env.MOVE!);
    first.bounds = bounds;
    first.max = max;
    first.full = full;
    first.close();
    app.emit("activate");
    await until(() => windows.length === 2);
    const again = windows[1]!;
    return { first: first.options, again: again.bounds, max: again.max, full: again.full };
  },
};

await import("../../src/main");
const said = await scenarios[process.env.SCENARIO!]!();
console.log(JSON.stringify(said));
process.exit(0);
