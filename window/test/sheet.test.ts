import { beforeEach, expect, test } from "bun:test";
import { ASKING, asked, IDLE, type Makers, scaleRect, sheets, snapshotAsk } from "../src/sheet";

type Handler = (...args: unknown[]) => unknown;

class Contents {
  url = "";
  closed = false;
  /** What the main process told the view, by channel. */
  told: string[] = [];
  private on_ = new Map<string, Handler>();
  private settle: { done: () => void; fail: (e: Error) => void } | null = null;
  on(event: string, fn: Handler) {
    this.on_.set(event, fn);
  }
  send(channel: string) {
    this.told.push(channel);
  }
  setWindowOpenHandler() {}
  zoomFactor = 1;
  setZoomFactor(to: number) {
    this.zoomFactor = to;
  }
  focused = 0;
  hasFocus = false;
  focus() {
    this.focused++;
    this.emit("focus");
  }
  isFocused() {
    return this.hasFocus && key;
  }
  emit(event: string) {
    if (event === "focus") this.hasFocus = true;
    else if (event === "blur") this.hasFocus = false;
    this.on_.get(event)?.();
  }
  loadURL(url: string) {
    this.url = url;
    return new Promise<void>((done, fail) => void (this.settle = { done, fail }));
  }
  /** The page loads. */
  finish() {
    this.settle?.done();
    this.on_.get("did-finish-load")?.();
  }
  close() {
    this.closed = true;
    // Electron rejects a load cut off by the close, naming the URL it was loading.
    this.settle?.fail(Object.assign(new Error(`ERR_ABORTED (-3) loading '${this.url}'`), { code: "ERR_ABORTED" }));
  }
}

/** Whether the window is the OS's key window: off it, Electron's `isFocused()` reads false for every contents. */
let key: boolean;
const views: View[] = [];
class View {
  webContents = new Contents();
  visible = true;
  bounds: unknown = null;
  constructor(readonly options: { webPreferences: { partition: string } }) {
    views.push(this);
  }
  setBackgroundColor() {}
  setVisible(to: boolean) {
    this.visible = to;
  }
  getVisible() {
    return this.visible;
  }
  setBounds(to: unknown) {
    this.bounds = to;
  }
}

const sessions = new Map<string, { request?: Handler; check?: Handler }>();
const electron = {
  WebContentsView: View,
  session: {
    fromPartition: (name: string) => {
      const one = sessions.get(name) ?? {};
      sessions.set(name, one);
      return {
        setPermissionRequestHandler: (fn: Handler) => void (one.request = fn),
        setPermissionCheckHandler: (fn: Handler) => void (one.check = fn),
      };
    },
  },
} as unknown as Makers;

let sent: [string, unknown][];
let children: Set<unknown>;
let mints: { resolve: (url: string) => void }[];
let minted: number;
let posted: unknown[];
/** How often the main process focused the page's own contents. */
let paged: number;
let title: string;
const win = (zoom: () => number = () => 1) =>
  ({
    webContents: {
      getZoomFactor: zoom,
      send: (channel: string, value: unknown) => sent.push([channel, value]),
      focus: () => {
        paged++;
        for (const v of views) v.webContents.emit("blur");
      },
    },
    contentView: { addChildView: (v: unknown) => children.add(v), removeChildView: (v: unknown) => children.delete(v) },
    isDestroyed: () => false,
    getContentBounds: () => ({ x: 0, y: 0, width: 1000, height: 700 }),
    setTitle: (to: string) => void (title = to),
  }) as unknown as Electron.BrowserWindow;
/** `ui/sheet` answers when the test says, in the order asked; each answer's nonce is its number. */
const wire = {
  verb: (_node: string, _verb: string, body: unknown) => {
    posted.push(body);
    minted++;
    const n = minted;
    return new Promise<{ status: number; body: unknown }>((resolve) =>
      mints.push({ resolve: () => resolve({ status: 200, body: { url: `http://127.0.0.1:1/app/sheet/?n=nonce${n}` } }) }),
    );
  },
};
const answerMints = async () => {
  for (let i = 0; i < 20; i++) {
    const next = mints.shift();
    if (next) next.resolve("");
    await Promise.resolve();
    await new Promise((done) => setTimeout(done, 0));
  }
};

beforeEach(() => {
  sent = [];
  children = new Set();
  mints = [];
  minted = 0;
  posted = [];
  paged = 0;
  title = IDLE;
  views.length = 0;
  key = true;
});

const INSIDE = { x: 600, y: 40, width: 380, height: 600 };

test("a view closed while it loads hands the page no error: the open resolves, naming nothing", async () => {
  for (const form of ["vault", "welcome"]) {
    sent = [];
    views.length = 0;
    const sheet = sheets(electron, win(), wire, () => {}, () => false);
    const opened = sheet.open({ form });
    await answerMints();
    expect(views[0]!.webContents.url).toContain(`form=${form}`);
    sheet.close();
    await expect(opened).resolves.toBeUndefined();
    expect(sent).toEqual([["sheet", false]]);
  }
});

test("a page's welcome ask loads the kernel's nonce and `form=welcome` alone: the page's own nonce, address and password are dropped", async () => {
  const ask = asked({ form: "welcome", n: "page", url: "http://elsewhere.example/", password: "chosen", target: "../x?n=page", again: "1" });
  expect(ask).toEqual({ form: "welcome" });
  expect(asked({ form: "welcome&n=page" })).toBeNull();
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open(ask!);
  await answerMints();
  const loaded = new URL(views[0]!.webContents.url);
  expect(`${loaded.origin}${loaded.pathname}`).toBe("http://127.0.0.1:1/app/sheet/");
  expect([...loaded.searchParams]).toEqual([
    ["n", "nonce1"],
    ["form", "welcome"],
  ]);
});

test("the page hears the welcome's close alone: never its nonce, its address or what it draws, which live in a session of its own", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  const opened = sheet.open({ form: "welcome" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  sheet.ready();
  await opened;
  expect(sent).toEqual([]);
  sheet.close();
  expect(sent).toEqual([["sheet", false]]);
  expect(views[0]!.options.webPreferences).toMatchObject({ partition: "sheet", sandbox: true, contextIsolation: true, nodeIntegration: false });
});

test("a closed view's nonce is replaced in the kernel; a replaced one's by the next open's own mint", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  expect(minted).toBe(1);
  void sheet.open({ form: "other" });
  await answerMints();
  expect(minted).toBe(2);
  sheet.close();
  await answerMints();
  expect(minted).toBe(3);
  // The spoiling mint is never loaded.
  expect(views.map((v) => v.webContents.url.match(/nonce\d/)?.[0])).toEqual(["nonce1", "nonce2"]);
});

test("a close during the open's mint opens nothing, and the mint it got is replaced after it", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  const opened = sheet.open({ form: "vault" });
  sheet.close();
  await answerMints();
  await opened;
  expect(views).toHaveLength(0);
  expect(minted).toBe(2);
});

test("a second form replaces the first without telling the page the sheet closed, at the pane's place", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  sheet.ready();
  expect(views[0]!.visible).toBe(true);
  void sheet.open({ form: "other" });
  await answerMints();
  expect(sent).toEqual([]);
  expect(views[0]!.webContents.closed).toBe(true);
  views[1]!.webContents.finish();
  sheet.ready();
  expect(views[1]!.visible).toBe(true);
  expect(views[1]!.bounds).toEqual(INSIDE);
});

test("the user's close tells the page and forgets the place: the next view waits for the pane's", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  sheet.ready();
  sheet.close();
  expect(sent).toEqual([["sheet", false]]);
  void sheet.open({ form: "other" });
  await answerMints();
  views[1]!.webContents.finish();
  sheet.ready();
  expect(views[1]!.visible).toBe(false);
  sheet.place(INSIDE);
  expect(views[1]!.visible).toBe(true);
});

test("a place not wholly inside the window's content is refused: the view stays hidden", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  views[0]!.webContents.finish();
  sheet.ready();
  for (const outside of [
    { x: -40, y: 40, width: 380, height: 600 },
    { x: 700, y: 40, width: 380, height: 600 },
    { x: 600, y: 200, width: 380, height: 600 },
    { x: 600, y: -1, width: 380, height: 600 },
  ]) {
    sheet.place(outside);
    expect(views[0]!.visible).toBe(false);
  }
  sheet.place(INSIDE);
  expect(views[0]!.visible).toBe(true);
});

test("the sheet's session grants no permission but the copy of a shown password, and only to the view", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  const own = views[0]!.webContents;
  const { request, check } = sessions.get("sheet") ?? {};
  expect(request && check).toBeTruthy();
  const asked = (contents: unknown, permission: string) => {
    let granted: unknown;
    request!(contents, permission, (to: boolean) => void (granted = to), {});
    return [granted, check!(contents, permission, "http://127.0.0.1:1")];
  };
  for (const permission of ["notifications", "media", "geolocation", "clipboard-read", "openExternal", "fullscreen"]) {
    expect(asked(own, permission)).toEqual([false, false]);
  }
  expect(asked(own, "clipboard-sanitized-write")).toEqual([true, true]);
  expect(asked({}, "clipboard-sanitized-write")).toEqual([false, false]);
  expect(asked(null, "clipboard-sanitized-write")).toEqual([false, false]);
});

test("the welcome closes and hides itself alone: the page's close, hide or replacing open leaves it up", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "welcome" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  sheet.ready();
  expect(views[0]!.visible).toBe(true);
  for (const hidden of [null, { x: -40, y: 40, width: 380, height: 600 }, { x: 600, y: 40, width: 0, height: 0 }]) {
    sheet.place(hidden);
    expect(views[0]!.visible).toBe(true);
    expect(views[0]!.bounds).toEqual(INSIDE);
  }
  sheet.close("page");
  void sheet.open({ form: "vault" });
  await answerMints();
  expect(views).toHaveLength(1);
  expect(views[0]!.webContents.closed).toBe(false);
  expect(sent).toEqual([]);
  // Its own close, and the main process's.
  sheet.close();
  expect(views[0]!.webContents.closed).toBe(true);
  expect(sent).toEqual([["sheet", false]]);
});

test("the page still closes and hides every other form", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "forget" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  sheet.ready();
  sheet.place(null);
  expect(views[0]!.visible).toBe(false);
  sheet.close("page");
  expect(views[0]!.webContents.closed).toBe(true);
  expect(sent).toEqual([["sheet", false]]);
});

test("the view is told each move, show and hide, for the clicks that wait on it; never a place that changes nothing", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "forget" });
  await answerMints();
  const told = () => views[0]!.webContents.told.filter((channel) => channel === "sheet.placed").length;
  sheet.place(INSIDE);
  expect(told()).toBe(0);
  views[0]!.webContents.finish();
  sheet.ready();
  expect(told()).toBe(1);
  sheet.place(INSIDE);
  expect(told()).toBe(1);
  sheet.place({ ...INSIDE, y: 41 });
  expect(told()).toBe(2);
  sheet.place(null);
  expect(told()).toBe(3);
  sheet.place({ ...INSIDE, y: 41 });
  expect(told()).toBe(4);
});

test("the view shows and takes focus only once its page says it is ready: its load alone leaves the keys with the page", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  expect(views[0]!.visible).toBe(false);
  expect(views[0]!.webContents.focused).toBe(0);
  sheet.ready();
  expect(views[0]!.visible).toBe(true);
  expect(views[0]!.webContents.focused).toBe(1);
  expect(views[0]!.bounds).toEqual(INSIDE);
});

test("a hidden view hands the focus to the page, and a replaced shown one too: no key reaches a field no one sees", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  sheet.place(INSIDE);
  sheet.ready();
  expect(paged).toBe(0);
  sheet.place(null);
  expect(views[0]!.visible).toBe(false);
  expect(paged).toBe(1);
  sheet.place(INSIDE);
  expect(views[0]!.webContents.focused).toBe(2);
  void sheet.open({ form: "other" });
  await answerMints();
  expect(paged).toBe(2);
});

test("the view draws on the page's backend: `gl=1` beside the form when the page's is WebGL, nothing when it is not", async () => {
  for (const gl of [true, false]) {
    views.length = 0;
    const sheet = sheets(electron, win(), wire, () => {}, () => gl);
    void sheet.open({ form: "welcome" });
    await answerMints();
    expect(new URL(views[0]!.webContents.url).searchParams.get("gl")).toBe(gl ? "1" : null);
  }
});

test("the title asks only while the view shows and holds the keys", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  sheet.ready();
  expect(title).toBe(ASKING);
  views[0]!.webContents.emit("blur");
  expect(title).toBe(IDLE);
  views[0]!.webContents.emit("focus");
  expect(title).toBe(ASKING);
  sheet.place(null);
  expect(title).toBe(IDLE);
  sheet.place(INSIDE);
  expect(title).toBe(ASKING);
  sheet.close();
  expect(title).toBe(IDLE);
});

test("the title follows the focus events when the window is not the key window", async () => {
  key = false;
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  sheet.ready();
  expect(title).toBe(ASKING);
  views[0]!.webContents.emit("blur");
  expect(title).toBe(IDLE);
  views[0]!.webContents.focus();
  expect(title).toBe(ASKING);
});

test("a view not drawn or replaced never lights the title", async () => {
  const sheet = sheets(electron, win(), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  sheet.place(INSIDE);
  views[0]!.webContents.finish();
  views[0]!.webContents.emit("focus");
  expect(title).toBe(IDLE);
  sheet.ready();
  expect(title).toBe(ASKING);
  void sheet.open({ form: "other" });
  await answerMints();
  expect(title).toBe(IDLE);
  views[0]!.webContents.emit("focus");
  expect(title).toBe(IDLE);
  views[1]!.webContents.finish();
  sheet.ready();
  expect(title).toBe(ASKING);
  views[0]!.webContents.emit("blur");
  expect(title).toBe(ASKING);
});

test("a rect scales by the zoom factor edge by edge", () => {
  const rect = { x: 100, y: 40, width: 380, height: 600 };
  expect(scaleRect(rect, 1)).toEqual(rect);
  expect(scaleRect(rect, 1.25)).toEqual({ x: 125, y: 50, width: 475, height: 750 });
  expect(scaleRect(rect, 2)).toEqual({ x: 200, y: 80, width: 760, height: 1200 });
  // The left edge 2.5 rounds to 3 and the right stays 5: the width is the 2 between them, not 2.5 rounded.
  expect(scaleRect({ x: 2, y: 2, width: 2, height: 2 }, 1.25)).toEqual({ x: 3, y: 3, width: 2, height: 2 });
});

test("the view takes the page's zoom where the page places it again", async () => {
  let factor = 1.25;
  const sheet = sheets(electron, win(() => factor), wire, () => {}, () => false);
  void sheet.open({ form: "vault" });
  await answerMints();
  const rect = { x: 300, y: 20, width: 300, height: 400 };
  sheet.place(rect);
  sheet.ready();
  expect(views[0]!.webContents.zoomFactor).toBe(1.25);
  expect(views[0]!.bounds).toEqual({ x: 375, y: 25, width: 375, height: 500 });
  // A menu zoom fires no event here, but resizes the page's viewport, whose `resize` places the same rect again.
  factor = 1.5;
  sheet.place(rect);
  expect(views[0]!.webContents.zoomFactor).toBe(1.5);
  expect(views[0]!.bounds).toEqual({ x: 450, y: 30, width: 450, height: 600 });
});

test("a keyed window sends its key on each ui/sheet mint; an unkeyed one sends an empty object", async () => {
  const keyed = sheets(electron, win(), wire, () => {}, () => false, "win-key");
  void keyed.open({ form: "vault" });
  await answerMints();
  keyed.close();
  await answerMints();
  expect(posted).toEqual([{ key: "win-key" }, { key: "win-key" }]);

  posted = [];
  const plain = sheets(electron, win(), wire, () => {}, () => false);
  void plain.open({ form: "vault" });
  await answerMints();
  plain.close();
  await answerMints();
  expect(posted).toEqual([{}, {}]);
});

test("a snapshot's rect is the whole page (null) or four finite numbers of some area: anything else is refused, not read as the whole page", () => {
  const rect = { x: 1, y: 2, width: 30, height: 40 };
  expect(snapshotAsk(null, undefined)).toEqual({ rect: null });
  expect(snapshotAsk(rect, undefined)).toEqual({ rect });
  for (const bad of [{}, "x", 5, { ...rect, width: 0 }, { ...rect, height: -1 }, { ...rect, x: NaN }, { ...rect, y: Infinity }]) expect(snapshotAsk(bad, undefined)).toBeNull();
});

test("a snapshot's maxEdge is a positive finite number or absent: anything else is refused", () => {
  expect(snapshotAsk(null, { maxEdge: 800 })).toEqual({ rect: null, maxEdge: 800 });
  expect(snapshotAsk(null, {})).toEqual({ rect: null });
  for (const bad of [0, -5, NaN, Infinity, "800", null]) expect(snapshotAsk(null, { maxEdge: bad })).toBeNull();
});
