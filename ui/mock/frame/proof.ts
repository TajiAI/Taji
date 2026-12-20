// The framed proof: builds the host page and the frame
// entries (`vite.config.ts`), serves them from one origin and drives headless Chrome through checks 1-6, 8-13, 15 and 16 over
// the fake kernel's `screener` scene; check 14, hang containment, is measured and printed, never gated. Rows and aria follow
// `eiddump.ts` (`eidrows.ts`) under the scene's clock. Exit code: the FAIL count.
//
//   bun run mock/frame/proof.ts
import { fileURLToPath } from "node:url";
import { chromium, type Browser, type Frame, type Page } from "playwright-core";
import { calmAnimations, pinHost } from "../app/eidrows";
import { serveProd } from "../app/prod";
import { HANG_MS, loaded, settledRows } from "../app/play";
import { NOW, SCENES } from "../app/scenes";
import { ENTRIES } from "./vite.config";

const scene = SCENES.find((one) => one.id === "screener")!;
const ROOT = '[data-eid="screener"]';
let fails = 0;
function check(n: number, ok: boolean, words: string): void {
  console.log(`${ok ? "PASS" : "FAIL"} ${n} ${words}`);
  if (!ok) fails++;
}
/** A wait's outcome: "" when it came true, else Playwright's full message. */
const held = (wait: Promise<unknown>) => wait.then(() => "", why);
const why = (e: unknown) => String(e instanceof Error ? e.message : e).replace(/\x1b\[[0-9;]*m/g, "").trim();

let served: Awaited<ReturnType<typeof serveProd>>;
try {
  served = await serveProd(fileURLToPath(new URL("./vite.config.ts", import.meta.url)), ENTRIES);
  check(1, true, "the host page and the frame entries build, the frame's with @taji/plugin/window and /host unresolvable");
} catch (e) {
  check(1, false, `a build failed: ${String(e instanceof Error ? e.message : e).split("\n")[0]}`);
  process.exit(fails);
}
const browser: Browser = await chromium.launch({ channel: "chrome", headless: true });
const csp: string[] = [];

// Every WebSocket the host page makes, through whichever constructor the fake kernel installs, and whether it closed.
function trackSockets(): void {
  const made: { path: string; closed: boolean }[] = [];
  (window as unknown as { __sockets: typeof made }).__sockets = made;
  let inner = window.WebSocket;
  const wrapped = function (url: string | URL, protocols?: string | string[]) {
    const socket = new inner(url, protocols);
    const row = { path: new URL(url, location.href).pathname, closed: false };
    made.push(row);
    const close = socket.close.bind(socket);
    socket.close = (code?: number, reason?: string) => {
      row.closed = true;
      close(code, reason);
    };
    return socket;
  } as unknown as typeof WebSocket;
  Object.defineProperty(window, "WebSocket", { configurable: true, get: () => wrapped, set: (next: typeof WebSocket) => (inner = next) });
}

async function open(mode: string, clock = true): Promise<Page> {
  const page = await browser.newPage({ viewport: { width: 800, height: 600 }, deviceScaleFactor: 1, reducedMotion: "reduce", timezoneId: "America/Los_Angeles" });
  if (clock) await page.clock.setFixedTime(new Date((scene.now ?? NOW) * 1000));
  await page.addInitScript(pinHost);
  await page.addInitScript(trackSockets);
  page.setDefaultTimeout(HANG_MS);
  page.on("console", (message) => {
    if (/Content Security Policy/i.test(message.text())) csp.push(`${mode}: ${message.text()}`);
  });
  page.on("pageerror", (error) => console.log(`  page error (${mode}): ${error.message}`));
  await page.goto(`${served.base}index.html?mode=${mode}`, { waitUntil: "load" });
  await loaded(page);
  return page;
}

/** The framed contribution's realm, once its body has drawn `selector`. */
async function inside(page: Page, selector: string): Promise<Frame> {
  const frame = (await (await page.waitForSelector("iframe.framed")).contentFrame())!;
  await frame.waitForSelector(selector);
  return frame;
}

async function dump(at: Frame): Promise<{ rows: string[]; aria: string }> {
  await at.waitForSelector('[data-eid="screener.row.TSLA"]');
  await at.evaluate(calmAnimations);
  const rows = await settledRows(at.page(), at, { root: ROOT, tries: 20, gap: 500 });
  return { rows: rows.map((row) => row.join("\t")), aria: await at.locator(ROOT).ariaSnapshot() };
}

const rootTokens = (at: Frame) =>
  at.evaluate(() => {
    const computed = getComputedStyle(document.documentElement);
    const names = Array.from({ length: computed.length }, (_, i) => computed[i]!).filter((name) => name.startsWith("--"));
    return names.sort().map((name) => `${name}:${computed.getPropertyValue(name)}`);
  });

try {
  const inline = await open("inline");
  const page = await open("framed");
  const frame = await inside(page, ROOT);

  // 2, 3: the same DOM and aria, rows drawn from `get/screener`.
  const [mine, theirs] = [await dump(inline.mainFrame()), await dump(frame)];
  const only = (a: string[], b: string[]) => a.filter((row) => !b.includes(row));
  const [inlineOnly, framedOnly] = [only(mine.rows, theirs.rows), only(theirs.rows, mine.rows)];
  for (const row of inlineOnly.slice(0, 20)) console.log(`  - inline ${row}`);
  for (const row of framedOnly.slice(0, 20)) console.log(`  + framed ${row}`);
  check(2, inlineOnly.length + framedOnly.length === 0 && mine.aria === theirs.aria, `framed and inline: ${mine.rows.length} and ${theirs.rows.length} rows, ${inlineOnly.length + framedOnly.length} differing; aria ${mine.aria === theirs.aria ? "equal" : "differs"}`);
  const movers = (scene.tree["get/screener"] as { rows: { symbol: string }[] }).rows.map((row) => row.symbol);
  const drawn = await frame.locator('[data-eid^="screener.row."]').evaluateAll((rows) => rows.map((row) => row.getAttribute("data-eid")!.slice("screener.row.".length)));
  check(3, drawn.length > 0 && drawn.every((symbol) => movers.includes(symbol)), `the frame draws ${drawn.join(", ")} from get/screener`);

  // 10: the theme's tokens compute alike on both sides.
  const [hostTokens, frameTokens] = [await rootTokens(page.mainFrame()), await rootTokens(frame)];
  const tokenDiff = only(hostTokens, frameTokens).length + only(frameTokens, hostTokens).length;
  check(10, hostTokens.length > 0 && tokenDiff === 0, `${hostTokens.length} --* properties on :root, ${tokenDiff} differing between host and frame`);

  // 4, 12: a row click posts set_symbol through the host; the kernel's `changed` crosses back and the pick re-renders.
  const chart = await page.evaluate(() => (window as unknown as { __chart: string }).__chart);
  await frame.locator('[data-eid="screener.row.TSLA"]').click();
  const posted = await held(page.waitForFunction((path) => (window as unknown as { __verbs: string[] }).__verbs.includes(path), `${chart}/set_symbol`));
  check(4, !posted, `a row click posts ${chart}/set_symbol to the fake kernel${posted && `: ${posted}`}`);
  await page.evaluate((view) => {
    const mock = window as unknown as { __tree: Record<string, { symbol: string }>; __push(event: string, data: unknown): void };
    mock.__tree[view] = { ...mock.__tree[view]!, symbol: "equity:NVDA" };
    mock.__push("changed", { path: view });
  }, `${chart}/view`);
  const picked = await held(frame.waitForSelector('[data-eid="screener.row.NVDA"][data-on]'));
  check(12, !picked, `after the click, the kernel's changed for ${chart}/view reaches the frame: NVDA's row is the pick${picked && `: ${picked}`}`);

  // 8: a key the frame leaves unhandled reaches the host's bound keymap, and only where it is about the window.
  await frame.locator(ROOT).focus();
  await page.keyboard.press("ControlOrMeta+KeyZ");
  await page.keyboard.press("ControlOrMeta+Alt+KeyB");
  const keyed = await held(page.waitForFunction(() => (window as unknown as { __keys: string[] }).__keys.includes("dock")));
  // Keys cross in order: an undo that was going to arrive has, by the time the panel does.
  const keys = await page.evaluate(() => (window as unknown as { __keys: string[] }).__keys);
  check(8, !keyed && keys.join() === "dock", `a forwarded ⌘⌥B reaches the host's bound dock handler and a forwarded ⌘Z reaches none (heard: ${keys.join(", ") || "none"})${keyed && `: ${keyed}`}`);

  // 9: the frame's viewport is the column's, as the window moves it.
  const sizes: string[] = [];
  let followed = true;
  const follows = async (words: string) => {
    const want = await page.locator('[data-eid="column"]').evaluate((column) => `${column.clientWidth}x${column.clientHeight}`);
    const size = () => frame.evaluate(() => `${innerWidth}x${innerHeight}`);
    const missed = await held(frame.waitForFunction((one) => `${innerWidth}x${innerHeight}` === one, want));
    const got = await size();
    sizes.push(`${words} ${got}${got === want ? "" : ` (column ${want}${missed && `: ${missed}`})`}`);
    followed &&= got === want;
  };
  await follows("800x600");
  await page.setViewportSize({ width: 400, height: 600 });
  await follows("400x600");
  check(9, followed, `the frame's innerWidth x innerHeight follows the column: ${sizes.join("; ")}`);
  await page.setViewportSize({ width: 800, height: 600 });

  // 6: Esc closes the frame's popover and the Screener stays.
  await frame.getByRole("button", { name: "Add filter" }).click();
  const popover = frame.locator('[data-eid="screener.add.dialog"]');
  await popover.waitFor({ timeout: HANG_MS });
  await page.keyboard.press("Escape");
  await popover.waitFor({ state: "detached" });
  const popClosed = (await popover.count()) === 0 && (await frame.locator(ROOT).count()) === 1;
  check(6, popClosed, `Esc inside the frame closes its popover (${popClosed ? "closed, the Screener stays" : "not as asked"})`);

  // 13: a stream crosses: the quotes pane draws the fake kernel's quote frame, then its next one.
  const quotes = await open("quotes");
  const pane = await inside(quotes, '[data-eid="quotes.equity:SPY"]');
  const shown = async (last: string) => {
    await quotes.evaluate((one) => (window as unknown as { __quote(symbol: string, patch: object): void }).__quote("SPY", { last: one }), last);
    const cell = pane.locator('[data-eid="quotes.equity:SPY"] td').nth(1);
    const missed = await held(pane.waitForFunction((one) => document.querySelectorAll('[data-eid="quotes.equity:SPY"] td')[1]?.textContent === one, last));
    return `${await cell.innerText()}${missed && ` (${missed})`}`;
  };
  const [first, next] = [await shown("700.5"), await shown("701.25")];
  check(13, first === "700.5" && next === "701.25", `the quotes pane draws SPY ${first} from a streamed frame, then ${next} from the next`);

  // 15, 16: the frame reloads itself, then the host removes it; every socket opened for either document closes.
  // The host page's own `/ws/live` (`connect()` before the column renders) is its first socket and stays.
  const reloading = await open("framed");
  // The old document is marked, so the rows are the reloaded document's once the mark is gone.
  await (await inside(reloading, '[data-eid="screener.row.TSLA"]')).evaluate(() => {
    (window as unknown as { __old: boolean }).__old = true;
    location.reload();
  });
  await (await inside(reloading, '[data-eid="screener.row.TSLA"]')).waitForFunction(() => !("__old" in window));
  await reloading.locator('[data-eid="close"]').click();
  const unshut = await held(reloading.waitForSelector('[data-eid="reopen"]'));
  const shut = !unshut;
  check(15, shut, `the host's Close removes the framed Screener (${shut ? "closed" : `still open: ${unshut}`})`);
  // Each socket's close is the page's, after the frame's removal: the wait is on that, not on time.
  await held(reloading.waitForFunction(() => (window as unknown as { __sockets: { closed: boolean }[] }).__sockets.slice(1).every((socket) => socket.closed)));
  const sockets = (await reloading.evaluate(() => (window as unknown as { __sockets: { path: string; closed: boolean }[] }).__sockets)).slice(1);
  const left = sockets.filter((socket) => !socket.closed).map((socket) => socket.path);
  check(16, shut && sockets.length > 0 && left.length === 0, `after a reload and the close, ${left.length} of the ${sockets.length} sockets opened for the frame stay open${left.length ? `: ${left.join(", ")}` : ""}`);

  // 11, 5: nothing the pages did met the CSP; then the frame's own fetch is refused.
  check(11, csp.length === 0, `no CSP violation before check 5${csp.length ? `: ${csp.join(" | ")}` : ""}`);
  const fetched = await (await inside(await open("framed"), ROOT)).evaluate(() =>
    fetch("/read/").then(
      () => "answered",
      (e) => String(e),
    ),
  );
  check(5, fetched !== "answered", `fetch("/read/") in the frame's realm fails: ${fetched}`);

  // 14, measured: each realm's animation frames over 2.5 s, with the frame idle and then looping for 2 s.
  const hang = await open("framed", false);
  const busy = await inside(hang, ROOT);
  const ticks = (at: Frame) =>
    at.evaluate(
      () =>
        new Promise<number>((done) => {
          let n = 0;
          const end = performance.now() + 2500;
          const tick = () => (++n, performance.now() < end ? requestAnimationFrame(tick) : done(n));
          requestAnimationFrame(tick);
        }),
    );
  const [idle, idleFrame] = await Promise.all([ticks(hang.mainFrame()), ticks(busy)]);
  const counting = Promise.all([ticks(hang.mainFrame()), ticks(busy)]);
  await busy.evaluate(() => void setTimeout(() => {
    const end = performance.now() + 2000;
    while (performance.now() < end);
  }, 50));
  const [during, duringFrame] = await counting;
  console.log(
    `MEASURED 14 hang containment: in 2.5 s the host drew ${during} animation frames while the frame looped 2 s (the frame drew ${duringFrame}), ${idle} while it idled (the frame ${idleFrame}): the window ${during < idle / 4 ? "froze" : "kept drawing"}`,
  );
} finally {
  await browser.close();
  await served.close();
}
console.log(`${fails} FAIL`);
process.exit(fails);
