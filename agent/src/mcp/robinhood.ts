// The Robinhood web sign-in, in the user's ordinary browser (Chrome, Edge, Chromium or Brave) on a temporary profile that Taji only listens to:
// the one credential nobody types, for `taji link robinhood-web`. It reads market data only; the kernel's client
// is fenced to the token grant and market-data reads. Nothing here prints, persists or returns anything but the pair.
// The debugging port listens on 127.0.0.1 only while the window is open, and the profile is removed with it.
import { type ChildProcess, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, posix, win32 } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { chromium } from "playwright-core";

/** Where the venue's own login lives. */
const LOGIN_URL = "https://robinhood.com/login";

/** How long the window stays useful: the venue's MFA is the slow part. */
const BROWSER_MS = 5 * 60 * 1000;

/** How long the browser has to write `DevToolsActivePort`. */
const OPEN_MS = 15 * 1000;

const NOT_OPENED = "The browser did not open. Nothing was linked.";

/** What the user is told as Chrome opens; the caller says it, since this module never prints. */
export const BROWSER_NOTICE =
  "Sign in to Robinhood in the browser window that just opened (within 5 minutes). It is your ordinary browser on a\n" +
  "temporary profile that Taji only listens to: it reads the session token for market data only, and your password\n" +
  "and MFA stay between you and Robinhood.";

/** The browsers Taji can sign in with, in the order it looks. All are Chromium: the debugging port is theirs. */
export const BROWSERS = "Google Chrome, Microsoft Edge, Chromium or Brave";

/** The installed browser: the first present candidate, Chrome before Edge, Chromium and Brave, else null. */
export function browserPath(
  platform: NodeJS.Platform = process.platform,
  env: Record<string, string | undefined> = process.env,
  exists: (path: string) => boolean = existsSync,
): string | null {
  const candidates =
    platform === "darwin"
      ? ["Google Chrome", "Microsoft Edge", "Chromium", "Brave Browser"].flatMap((name) =>
          ["/Applications", env.HOME && posix.join(env.HOME, "Applications")].map((dir) => dir && posix.join(dir, `${name}.app/Contents/MacOS/${name}`)),
        )
      : platform === "win32"
        ? [
            "Google\\Chrome\\Application\\chrome.exe",
            "Microsoft\\Edge\\Application\\msedge.exe",
            "Chromium\\Application\\chrome.exe",
            "BraveSoftware\\Brave-Browser\\Application\\brave.exe",
          ].flatMap((exe) => [env.ProgramFiles, env["ProgramFiles(x86)"], env.LOCALAPPDATA].map((dir) => dir && win32.join(dir, exe)))
        : ["google-chrome-stable", "google-chrome", "microsoft-edge-stable", "microsoft-edge", "chromium", "chromium-browser", "brave-browser"].flatMap((name) =>
            (env.PATH ?? "").split(":").filter(Boolean).map((dir) => posix.join(dir, name)),
          );
  return candidates.find((candidate): candidate is string => !!candidate && exists(candidate)) ?? null;
}

/** The port in `DevToolsActivePort`, its first line. */
export function devToolsPort(text: string): number | null {
  const port = Number(text.split("\n")[0]);
  return Number.isInteger(port) && port > 0 ? port : null;
}

/**
 * The device token off a token exchange's request body: the page sends JSON,
 * the venue's own clients a form.
 */
export function deviceTokenOf(postData: string | null): string | null {
  if (!postData) return null;
  try {
    const json = JSON.parse(postData) as Record<string, unknown>;
    if (typeof json.device_token === "string" && json.device_token !== "") return json.device_token;
  } catch {
    // Not JSON; the form spelling is next.
  }
  return new URLSearchParams(postData).get("device_token") || null;
}

/**
 * The pair off a token exchange's response: the refresh token, and the device
 * token from the request (`device`, empty if none) or else the response. A
 * challenge step answers 200 with no refresh token: null, rather than half a credential.
 */
export function pairOf(responseBody: unknown, device: string): { key: string; secret: string } | null {
  const answer = (responseBody ?? {}) as Record<string, unknown>;
  const refresh = typeof answer.refresh_token === "string" ? answer.refresh_token : "";
  const token = device || (typeof answer.device_token === "string" ? answer.device_token : "");
  return refresh === "" || token === "" ? null : { key: refresh, secret: token };
}

async function activePort(profile: string): Promise<number | null> {
  const file = join(profile, "DevToolsActivePort");
  for (const end = Date.now() + OPEN_MS; Date.now() < end; await sleep(100)) {
    try {
      const port = devToolsPort(readFileSync(file, "utf8"));
      if (port !== null) return port;
    } catch {
      // Not written yet.
    }
  }
  return null;
}

async function stop(chrome: ChildProcess): Promise<void> {
  if (chrome.pid === undefined || chrome.exitCode !== null || chrome.signalCode !== null) return;
  const exited = new Promise((resolve) => chrome.once("exit", resolve));
  chrome.kill();
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([exited, new Promise((resolve) => (timer = setTimeout(resolve, 5000)))]);
  clearTimeout(timer);
}

/**
 * The pair a Robinhood web login mints, taken off the page's own token
 * exchange: `key` is the refresh token and `secret` the device token, the shape
 * the `robinhood-web` record holds.
 *
 * Chrome is spawned plainly and attached over CDP, never driven: Robinhood's
 * login refuses a Playwright-launched Chrome. The fresh `--user-data-dir` is
 * what lets Chrome 136+ open the debugging port, so it is never the user's
 * real profile. Chrome is closed once the pair is read, so the page never
 * spends the single-use refresh token itself.
 */
export async function robinhoodPair(notice?: (words: string) => void): Promise<{ key: string; secret: string }> {
  const binary = browserPath();
  if (!binary) throw new Error(`No browser found. Install ${BROWSERS} and sign in again. Nothing was linked.`);
  // A kernel that started this names the path, so it removes the profile however this process ends.
  const named = process.env.TAJI_LINK_PROFILE;
  const profile = named ? (mkdirSync(named, { mode: 0o700 }), named) : mkdtempSync(join(tmpdir(), "taji-link-"));
  const chrome = spawn(
    binary,
    [`--user-data-dir=${profile}`, "--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check", LOGIN_URL],
    { stdio: "ignore" },
  );
  chrome.on("error", () => undefined);
  let browser: Awaited<ReturnType<typeof chromium.connectOverCDP>> | undefined;
  try {
    const port = await activePort(profile);
    if (port === null) throw new Error(NOT_OPENED);
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`).catch(() => {
      throw new Error(NOT_OPENED);
    });
    const context = browser.contexts()[0];
    if (!context) throw new Error(NOT_OPENED);
    const attached = browser;
    const captured = new Promise<{ key: string; secret: string }>((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("The sign-in timed out. Nothing was linked.")), BROWSER_MS);
      const closed = () => {
        clearTimeout(timer);
        reject(new Error("The browser window closed before the sign-in finished. Nothing was linked."));
      };
      // Read on the context, not one page, so a sign-in finished in a popup is caught too.
      let device = "";
      context.on("request", (request) => {
        if (!request.url().includes("/oauth2/token")) return;
        device = deviceTokenOf(request.postData()) ?? device;
      });
      context.on("response", (response) => {
        if (!response.url().includes("/oauth2/token") || response.status() !== 200) return;
        response
          .json()
          .then((body: unknown) => {
            const pair = pairOf(body, device);
            if (!pair) return;
            clearTimeout(timer);
            resolve(pair);
          })
          .catch(() => undefined);
      });
      // macOS keeps the browser running with no window open, so the last page closing is the window closing.
      const watch = (page: { once(event: "close", listener: () => void): unknown }) =>
        page.once("close", () => {
          if (context.pages().length === 0) closed();
        });
      context.pages().forEach(watch);
      context.on("page", watch);
      attached.on("disconnected", closed);
    });
    notice?.(BROWSER_NOTICE);
    return await captured;
  } finally {
    await browser?.close().catch(() => undefined);
    await stop(chrome);
    rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
  }
}
